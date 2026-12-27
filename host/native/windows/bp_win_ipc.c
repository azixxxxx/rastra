#include "bp_win_internal.h"

#include <sddl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define BP_WIN_MUTEX_NAME L"Local\\RastraDaemon"
#define BP_WIN_IO_CHUNK 65536u
#define BP_WIN_REQ_INIT_CAP 65536u
#define BP_WIN_RESPONSE_CAP 65536u
#define BP_WIN_IPC_READ_TIMEOUT_MS 2000u

static PSECURITY_DESCRIPTOR bp_win_user_sd(void) {
    HANDLE token = NULL; TOKEN_USER *user = NULL; DWORD need = 0; LPWSTR sid = NULL;
    wchar_t sddl[320]; PSECURITY_DESCRIPTOR sd = NULL;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return NULL;
    if (!GetTokenInformation(token, TokenUser, NULL, 0, &need) && GetLastError() != ERROR_INSUFFICIENT_BUFFER) goto done;
    user = (TOKEN_USER *)malloc(need); if (!user) { SetLastError(ERROR_NOT_ENOUGH_MEMORY); goto done; }
    if (!GetTokenInformation(token, TokenUser, user, need, &need)) goto done;
    if (!ConvertSidToStringSidW(user->User.Sid, &sid)) goto done;
    if (swprintf(sddl, 320, L"D:P(A;;GA;;;%ls)", sid) < 0) { SetLastError(ERROR_INVALID_PARAMETER); goto done; }
    if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, SDDL_REVISION_1, &sd, NULL)) sd = NULL;
done:
    if (sid) LocalFree(sid); free(user); CloseHandle(token);
    return sd;
}

static HANDLE bp_win_new_pipe(const wchar_t *path, PSECURITY_DESCRIPTOR sd) {
    DWORD flags = FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE;
    SECURITY_ATTRIBUTES sa = { sizeof(sa), sd, FALSE };
    return CreateNamedPipeW(path, PIPE_ACCESS_DUPLEX | flags,
        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
        1u, BP_WIN_IO_CHUNK, BP_WIN_IO_CHUNK, 0u, &sa);
}

void bp_win_ipc_call_release(BpWinIpcCall *call) {
    if (!call) return;
    if (InterlockedDecrement(&call->refs) == 0) {
        if (call->done_event) CloseHandle(call->done_event);
        free(call->line);
        if (call->owns_response) free(call->response);
        free(call);
    }
}

static void bp_win_send_error(HANDLE pipe, BpWinIpcOp *op, HANDLE stop, BpErr err, const char *msg) {
    char line[256];
    int n = snprintf(line, sizeof(line),
        "{\"v\":1,\"id\":0,\"ok\":false,\"error\":{\"code\":\"%s\",\"msg\":\"%s\"}}\n",
        bp_win_err_code(err), msg);
    if (n > 0 && (size_t)n < sizeof(line)) {
        (void)bp_win_write_all(pipe, op, stop, GetTickCount64() + 500u, (const uint8_t *)line, (size_t)n);
    }
}

static void bp_win_wait_client_close(HANDLE pipe, BpWinIpcOp *op, HANDLE stop) {
    uint8_t sink = 0;
    DWORD got = 0;
    bp_win_op_reset(op);
    BOOL ok = ReadFile(pipe, &sink, 1u, NULL, &op->ov);
    if (!ok && GetLastError() == ERROR_IO_PENDING) {
        (void)bp_win_op_wait(pipe, op, stop, 250u, &got);
    }
}

static BpErr bp_win_dispatch_main(BpWinIpcServer *server, const uint8_t *line, size_t line_len,
    uint8_t *response_out, size_t response_cap, size_t *response_len) {
    (void)response_len;
    BpWinDaemon *daemon = server->daemon;
    BpWinIpcCall *call = (BpWinIpcCall *)calloc(1, sizeof(*call));
    if (!call) return BP_ERR_INTERNAL;
    call->refs = 2;
    call->done_event = CreateEventW(NULL, TRUE, FALSE, NULL);
    call->line = (uint8_t *)malloc(line_len + 1u);
    call->response = (uint8_t *)malloc(response_cap);
    call->response_cap = response_cap;
    call->owns_response = true;
    if (!call->done_event || !call->line || !call->response) {
        call->refs = 1; bp_win_ipc_call_release(call); return BP_ERR_INTERNAL;
    }
    memcpy(call->line, line, line_len);
    call->line[line_len] = '\0';
    call->line_len = line_len;
    call->response_cap = response_cap;
    call->result = BP_ERR_INTERNAL;
    AcquireSRWLockExclusive(&daemon->lock);
    if (daemon->pending_ipc) {
        ReleaseSRWLockExclusive(&daemon->lock);
        call->refs = 1; bp_win_ipc_call_release(call); return BP_ERR_IPC_BUSY;
    }
    daemon->pending_ipc = call;
    ReleaseSRWLockExclusive(&daemon->lock);
    SetEvent(daemon->wake_event);
    HANDLE waits[2] = { call->done_event, server->stop_event };
    DWORD wr = WaitForMultipleObjects(2, waits, FALSE, BP_WIN_IPC_TIMEOUT_MS);
    if (wr == WAIT_OBJECT_0) {
        BpErr rc = call->result;
        size_t len = call->response_len;
        if (rc == BP_OK && len > 0 && len <= response_cap) {
            memcpy(response_out, call->response, len);
            *response_len = len;
        }
        bp_win_ipc_call_release(call);
        return rc;
    }
    bool claimed = true;
    AcquireSRWLockExclusive(&daemon->lock);
    if (daemon->pending_ipc == call) { daemon->pending_ipc = NULL; claimed = false; }
    ReleaseSRWLockExclusive(&daemon->lock);
    if (!claimed) bp_win_ipc_call_release(call);
    bp_win_ipc_call_release(call);
    return wr == WAIT_TIMEOUT ? BP_ERR_IPC_BUSY : BP_ERR_IPC_DISCONNECT;
}

static void bp_win_serve_client(BpWinIpcServer *server, HANDLE pipe, BpWinIpcOp *op) {
    uint8_t *response = server->response;
    if (!server->request) {
        server->request = (uint8_t *)malloc(BP_WIN_REQ_INIT_CAP);
        if (!server->request) {
            bp_win_send_error(pipe, op, server->stop_event, BP_ERR_INTERNAL, "out of memory");
            bp_win_wait_client_close(pipe, op, server->stop_event);
            return;
        }
        server->request_cap = BP_WIN_REQ_INIT_CAP;
    }
    size_t used = 0;
    uint64_t deadline = GetTickCount64() + BP_WIN_IPC_READ_TIMEOUT_MS;
    while (WaitForSingleObject(server->stop_event, 0) == WAIT_TIMEOUT) {
        if (used == BP_IPC_MAX_FRAME_BYTES + 1u) {
            bp_win_send_error(pipe, op, server->stop_event, BP_ERR_INVALID_ARG, "frame exceeds 1 MiB limit");
            bp_win_wait_client_close(pipe, op, server->stop_event);
            break;
        }
        if (used == server->request_cap) {
            size_t next_cap = server->request_cap * 2u;
            if (next_cap > BP_IPC_MAX_FRAME_BYTES + 1u) next_cap = BP_IPC_MAX_FRAME_BYTES + 1u;
            uint8_t *grown = (uint8_t *)realloc(server->request, next_cap);
            if (!grown) {
                bp_win_send_error(pipe, op, server->stop_event, BP_ERR_INTERNAL, "out of memory");
                bp_win_wait_client_close(pipe, op, server->stop_event);
                break;
            }
            server->request = grown; server->request_cap = next_cap;
        }
        uint64_t now = GetTickCount64();
        if (now >= deadline) {
            bp_win_send_error(pipe, op, server->stop_event, BP_ERR_IPC_BUSY, "request timeout");
            break;
        }
        DWORD got = 0, want = (DWORD)(server->request_cap - used);
        bp_win_op_reset(op);
        BOOL ok = ReadFile(pipe, server->request + used, want, NULL, &op->ov);
        if (!ok && GetLastError() != ERROR_IO_PENDING) break;
        BpErr err = bp_win_op_wait(pipe, op, server->stop_event, (DWORD)(deadline - now), &got);
        if (err == BP_ERR_IPC_BUSY) {
            bp_win_send_error(pipe, op, server->stop_event, BP_ERR_IPC_BUSY, "request timeout");
            break;
        }
        if (err != BP_OK || got == 0) break;
        size_t prev_used = used;
        used += got;
        uint8_t *nl = (uint8_t *)memchr(server->request + prev_used, '\n', got);
        if (!nl) continue;
        size_t line_len = (size_t)(nl - server->request);
        if (line_len > BP_IPC_MAX_FRAME_BYTES) {
            bp_win_send_error(pipe, op, server->stop_event, BP_ERR_INVALID_ARG, "frame exceeds 1 MiB limit");
            bp_win_wait_client_close(pipe, op, server->stop_event);
            break;
        }
        size_t response_len = 0;
        BpErr handled = bp_win_dispatch_main(server, server->request, line_len,
            response, BP_WIN_RESPONSE_CAP, &response_len);
        if (handled != BP_OK || response_len == 0 || response_len > BP_WIN_RESPONSE_CAP) {
            bp_win_send_error(pipe, op, server->stop_event,
                handled == BP_OK ? BP_ERR_INTERNAL : handled, "request failed");
        } else {
            (void)bp_win_write_all(pipe, op, server->stop_event,
                GetTickCount64() + 500u, response, response_len);
        }
        bp_win_wait_client_close(pipe, op, server->stop_event);
        break;
    }
    if (server->request_cap > BP_WIN_REQ_INIT_CAP) {
        free(server->request);
        server->request = NULL;
        server->request_cap = 0;
    }
}

static bool bp_win_client_il_allowed(HANDLE pipe) {
    ULONG pid = 0;
    if (!GetNamedPipeClientProcessId(pipe, &pid) || !pid) return true;
    HANDLE proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!proc) return GetLastError() == ERROR_ACCESS_DENIED;
    HANDLE tok = NULL; bool ok = true;
    if (OpenProcessToken(proc, TOKEN_QUERY, &tok)) {
        DWORD need = 0;
        GetTokenInformation(tok, TokenIntegrityLevel, NULL, 0, &need);
        TOKEN_MANDATORY_LABEL *lbl = need ? (TOKEN_MANDATORY_LABEL *)malloc(need) : NULL;
        if (lbl && GetTokenInformation(tok, TokenIntegrityLevel, lbl, need, &need) && lbl->Label.Sid) {
            UCHAR sub = *GetSidSubAuthorityCount(lbl->Label.Sid);
            if (sub > 0 && *GetSidSubAuthority(lbl->Label.Sid, (DWORD)(sub - 1u)) < SECURITY_MANDATORY_MEDIUM_RID)
                ok = false;
        }
        free(lbl); CloseHandle(tok);
    }
    CloseHandle(proc);
    return ok;
}

static void bp_win_close_pipe_locked(BpWinIpcServer *server, HANDLE *pipe) {
    AcquireSRWLockExclusive(&server->pipe_lock);
    server->pipe = NULL;
    if (*pipe) { CloseHandle(*pipe); *pipe = NULL; }
    ReleaseSRWLockExclusive(&server->pipe_lock);
}

static DWORD WINAPI bp_win_ipc_thread(void *arg) {
    BpWinIpcServer *server = (BpWinIpcServer *)arg;
    BpWinIpcOp *op = bp_win_op_new(); PSECURITY_DESCRIPTOR sd = bp_win_user_sd();
    wchar_t *path = bp_win_pipe_wide(server->daemon->pipe_path);
    AcquireSRWLockExclusive(&server->pipe_lock);
    HANDLE pipe = server->pipe;
    ReleaseSRWLockExclusive(&server->pipe_lock);
    bool signaled = false;
    if (!op || !sd || !path) {
        bp_win_close_pipe_locked(server, &pipe);
        if (sd) LocalFree(sd); free(path); bp_win_op_free(op); return 1u;
    }
    while (WaitForSingleObject(server->stop_event, 0) == WAIT_TIMEOUT) {
        if (!pipe) {
            HANDLE created = bp_win_new_pipe(path, sd);
            if (created != INVALID_HANDLE_VALUE) {
                AcquireSRWLockExclusive(&server->pipe_lock);
                server->pipe = created; pipe = created;
                ReleaseSRWLockExclusive(&server->pipe_lock);
            }
        }
        if (!pipe) { Sleep(25); continue; }
        bp_win_op_reset(op);
        BOOL connected = ConnectNamedPipe(pipe, &op->ov);
        DWORD conn_err = connected ? ERROR_SUCCESS : GetLastError();
        if (!signaled && server->ready_event) { SetEvent(server->ready_event); signaled = true; }
        if (!connected && conn_err == ERROR_IO_PENDING) {
            DWORD ignored = 0;
            if (bp_win_op_wait(pipe, op, server->stop_event, INFINITE, &ignored) != BP_OK) break;
        } else if (!connected && conn_err != ERROR_PIPE_CONNECTED) {
            bp_win_close_pipe_locked(server, &pipe);
            continue;
        }
        if (bp_win_client_il_allowed(pipe)) bp_win_serve_client(server, pipe, op);
        (void)DisconnectNamedPipe(pipe);
    }
    bp_win_close_pipe_locked(server, &pipe);
    free(path); LocalFree(sd); bp_win_op_free(op);
    return 0u;
}

BpErr bp_win_ipc_start(BpWinIpcServer *server, BpWinDaemon *daemon) {
    if (!server || !daemon) return BP_ERR_INVALID_ARG;
    ZeroMemory(server, sizeof(*server));
    server->response = (uint8_t *)malloc(BP_WIN_RESPONSE_CAP);
    if (!server->response) return BP_ERR_INTERNAL;
    InitializeSRWLock(&server->pipe_lock);
    server->daemon = daemon;
    if (daemon->pipe_path[0] == '\0') {
        BpErr err = bp_win_default_pipe_path(daemon->pipe_path, sizeof(daemon->pipe_path));
        if (err != BP_OK) { bp_win_ipc_stop(server); return err; }
    }
    wchar_t *path = bp_win_pipe_wide(daemon->pipe_path);
    if (!path) { bp_win_ipc_stop(server); return BP_ERR_INVALID_ARG; }
    PSECURITY_DESCRIPTOR sd = bp_win_user_sd();
    if (!sd) { BpErr err = bp_win_ipc_err(GetLastError()); free(path); bp_win_ipc_stop(server); return err; }
    if (wcsncmp(path, L"\\\\.\\pipe\\", 9u) != 0 || path[9] == L'\0') {
        LocalFree(sd); free(path); bp_win_ipc_stop(server); return BP_ERR_INVALID_ARG;
    }
    wchar_t *def_path = bp_win_pipe_wide(NULL);
    if (!def_path) { LocalFree(sd); free(path); bp_win_ipc_stop(server); return BP_ERR_INTERNAL; }
    bool is_default = (CompareStringOrdinal(path, -1, def_path, -1, TRUE) == CSTR_EQUAL);
    free(def_path);
    wchar_t mutex_name[256] = {0};
    int mn = is_default
        ? swprintf(mutex_name, 256, L"%ls", BP_WIN_MUTEX_NAME)
        : swprintf(mutex_name, 256, L"%ls_%ls", BP_WIN_MUTEX_NAME, path + 9);
    if (mn <= 0 || mn >= 256) { LocalFree(sd); free(path); bp_win_ipc_stop(server); return BP_ERR_INVALID_ARG; }
    SECURITY_ATTRIBUTES sa = { sizeof(sa), sd, FALSE };
    SetLastError(ERROR_SUCCESS);
    HANDLE mutex = CreateMutexW(&sa, TRUE, mutex_name);
    DWORD mutex_err = GetLastError();
    if (!mutex || mutex_err == ERROR_ALREADY_EXISTS) {
        if (mutex) CloseHandle(mutex);
        LocalFree(sd); free(path); bp_win_ipc_stop(server);
        return mutex ? BP_ERR_IPC_BUSY : bp_win_ipc_err(mutex_err);
    }
    daemon->mutex = mutex;
    server->stop_event = CreateEventW(NULL, TRUE, FALSE, NULL);
    server->ready_event = CreateEventW(NULL, TRUE, FALSE, NULL);
    HANDLE pipe = (server->stop_event && server->ready_event) ? bp_win_new_pipe(path, sd) : INVALID_HANDLE_VALUE;
    DWORD pipe_err = (server->stop_event && server->ready_event) ? GetLastError() : ERROR_NOT_ENOUGH_MEMORY;
    LocalFree(sd); free(path);
    if (pipe == INVALID_HANDLE_VALUE || !pipe) { bp_win_ipc_stop(server); return bp_win_ipc_err(pipe_err); }
    server->pipe = pipe;
    server->thread = CreateThread(NULL, 0u, bp_win_ipc_thread, server, 0u, NULL);
    if (!server->thread) {
        DWORD err = GetLastError(); CloseHandle(pipe); server->pipe = NULL;
        bp_win_ipc_stop(server); return bp_win_ipc_err(err);
    }
    server->running = true;
    HANDLE start_waits[2] = { server->ready_event, server->thread };
    if (WaitForMultipleObjects(2, start_waits, FALSE, BP_WIN_IPC_READ_TIMEOUT_MS) != WAIT_OBJECT_0) {
        bp_win_ipc_stop(server); return BP_ERR_IPC_DISCONNECT;
    }
    return BP_OK;
}

void bp_win_ipc_stop(BpWinIpcServer *server) {
    if (!server) return;
    if (server->stop_event) SetEvent(server->stop_event);
    if (server->daemon) {
        AcquireSRWLockExclusive(&server->daemon->lock);
        BpWinIpcCall *call = server->daemon->pending_ipc;
        server->daemon->pending_ipc = NULL;
        ReleaseSRWLockExclusive(&server->daemon->lock);
        if (call) bp_win_ipc_call_release(call);
    }
    if (server->thread) {
        (void)WaitForSingleObject(server->thread, 1500u);
        if (WaitForSingleObject(server->thread, 0) != WAIT_OBJECT_0) {
            AcquireSRWLockShared(&server->pipe_lock);
            if (server->pipe) (void)CancelIoEx(server->pipe, NULL);
            ReleaseSRWLockShared(&server->pipe_lock);
            (void)WaitForSingleObject(server->thread, INFINITE);
        }
        CloseHandle(server->thread);
    }
    if (server->stop_event) CloseHandle(server->stop_event);
    if (server->ready_event) CloseHandle(server->ready_event);
    if (server->daemon && server->daemon->mutex) {
        (void)ReleaseMutex(server->daemon->mutex); CloseHandle(server->daemon->mutex);
        server->daemon->mutex = NULL;
    }
    server->pipe = NULL; server->thread = NULL; server->stop_event = NULL;
    server->ready_event = NULL; server->running = false;
    free(server->request); free(server->response);
    server->request = NULL; server->request_cap = 0; server->response = NULL;
}
