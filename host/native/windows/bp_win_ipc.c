#include "bp_win_internal.h"

#include <sddl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define BP_WIN_MUTEX_NAME L"Local\\BloodpaperDaemon"
#define BP_WIN_IO_CHUNK 65536u

BpErr bp_win_ipc_err(DWORD err) {
    switch (err) {
    case ERROR_SUCCESS: return BP_OK;
    case ERROR_ALREADY_EXISTS: case ERROR_PIPE_BUSY:
    case ERROR_TIMEOUT: case ERROR_SEM_TIMEOUT: return BP_ERR_IPC_BUSY;
    case ERROR_BROKEN_PIPE: case ERROR_PIPE_NOT_CONNECTED:
    case ERROR_NO_DATA: case ERROR_OPERATION_ABORTED: return BP_ERR_IPC_DISCONNECT;
    default: return bp_win_err_to_bp(err);
    }
}

static PSECURITY_DESCRIPTOR bp_win_user_sd(void) {
    HANDLE token = NULL; TOKEN_USER *user = NULL; DWORD need = 0; LPWSTR sid = NULL;
    wchar_t sddl[320]; PSECURITY_DESCRIPTOR sd = NULL;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return NULL;
    if (!GetTokenInformation(token, TokenUser, NULL, 0, &need) && GetLastError() != ERROR_INSUFFICIENT_BUFFER) goto done;
    user = (TOKEN_USER *)malloc(need); if (!user) { SetLastError(ERROR_NOT_ENOUGH_MEMORY); goto done; }
    if (!GetTokenInformation(token, TokenUser, user, need, &need)) goto done;
    if (!ConvertSidToStringSidW(user->User.Sid, &sid)) goto done;
    if (swprintf(sddl, 320, L"D:P(A;;GA;;;%s)", sid) < 0) { SetLastError(ERROR_INVALID_PARAMETER); goto done; }
    if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, SDDL_REVISION_1, &sd, NULL)) sd = NULL;
done:
    if (sid) LocalFree(sid); free(user); CloseHandle(token);
    return sd;
}

wchar_t *bp_win_pipe_wide(const char *path) {
    char local[256];
    if (!path || path[0] == '\0') {
        if (bp_win_default_pipe_path(local, sizeof(local)) != BP_OK) return NULL;
        path = local;
    }
    return bp_win_utf8_to_wide(path);
}

static HANDLE bp_win_new_pipe(const wchar_t *path, PSECURITY_DESCRIPTOR sd) {
    DWORD flags = FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE;
    SECURITY_ATTRIBUTES sa = { sizeof(sa), sd, FALSE };
    return CreateNamedPipeW(path, PIPE_ACCESS_DUPLEX | flags,
        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
        1u, BP_WIN_IO_CHUNK, BP_WIN_IO_CHUNK, 0u, &sa);
}

BpWinIpcOp *bp_win_op_new(void) {
    BpWinIpcOp *op = (BpWinIpcOp *)calloc(1, sizeof(*op));
    if (!op) return NULL;
    op->ov.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!op->ov.hEvent) { free(op); return NULL; }
    return op;
}

void bp_win_op_reset(BpWinIpcOp *op) {
    HANDLE event = op->ov.hEvent;
    ZeroMemory(&op->ov, sizeof(op->ov)); op->ov.hEvent = event; ResetEvent(event);
}

void bp_win_op_free(BpWinIpcOp *op) {
    if (!op) return;
    CloseHandle(op->ov.hEvent); free(op);
}

BpErr bp_win_op_wait(HANDLE pipe, BpWinIpcOp *op, HANDLE stop, DWORD timeout_ms, DWORD *bytes) {
    HANDLE waits[2]; DWORD count = 1;
    waits[0] = op->ov.hEvent;
    if (stop) waits[count++] = stop;
    DWORD wr = WaitForMultipleObjects(count, waits, FALSE, timeout_ms);
    if (stop && wr == (DWORD)WAIT_OBJECT_0 + 1u) {
        CancelIoEx(pipe, &op->ov); (void)GetOverlappedResult(pipe, &op->ov, bytes, TRUE);
        return BP_ERR_IPC_DISCONNECT;
    }
    if (wr == WAIT_TIMEOUT) {
        CancelIoEx(pipe, &op->ov); (void)GetOverlappedResult(pipe, &op->ov, bytes, TRUE);
        return BP_ERR_IPC_BUSY;
    }
    if (wr != WAIT_OBJECT_0) return bp_win_ipc_err(GetLastError());
    if (!GetOverlappedResult(pipe, &op->ov, bytes, FALSE)) return bp_win_ipc_err(GetLastError());
    return BP_OK;
}

BpErr bp_win_write_all(HANDLE pipe, BpWinIpcOp *op, HANDLE stop, uint64_t deadline,
    const uint8_t *data, size_t len) {
    size_t sent = 0;
    while (sent < len) {
        uint64_t now = GetTickCount64();
        if (now >= deadline) return BP_ERR_IPC_BUSY;
        DWORD wait_ms = (DWORD)(deadline - now);
        DWORD part = (DWORD)((len - sent) > BP_WIN_IO_CHUNK ? BP_WIN_IO_CHUNK : (len - sent));
        DWORD wrote = 0;
        bp_win_op_reset(op);
        BOOL ok = WriteFile(pipe, data + sent, part, NULL, &op->ov);
        if (!ok && GetLastError() != ERROR_IO_PENDING) return bp_win_ipc_err(GetLastError());
        BpErr err = bp_win_op_wait(pipe, op, stop, wait_ms, &wrote);
        if (err != BP_OK) return err;
        if (wrote == 0) return BP_ERR_IPC_DISCONNECT;
        sent += wrote;
    }
    return BP_OK;
}

static void bp_win_send_error(BpWinIpcServer *server, HANDLE pipe, BpWinIpcOp *op, BpErr err, const char *msg) {
    char line[256];
    int n = snprintf(line, sizeof(line),
        "{\"v\":1,\"id\":0,\"ok\":false,\"error\":{\"code\":\"%s\",\"msg\":\"%s\"}}\n",
        bp_win_err_code(err), msg);
    if (n > 0 && (size_t)n < sizeof(line)) {
        (void)bp_win_write_all(pipe, op, server->stop_event, GetTickCount64() + BP_WIN_IPC_TIMEOUT_MS, (const uint8_t *)line, (size_t)n);
    }
}

static BpErr bp_win_dispatch_main(BpWinDaemon *daemon, const uint8_t *line, size_t line_len,
    uint8_t *response, size_t response_cap, size_t *response_len) {
    BpWinIpcCall call = { line, line_len, response, response_cap, 0, BP_ERR_INTERNAL };
    DWORD_PTR res = 0;
    if (!daemon->supervisor || !daemon->ipc_wake_msg) return BP_ERR_INTERNAL;
    if (!SendMessageTimeoutW(daemon->supervisor, daemon->ipc_wake_msg, 0, (LPARAM)&call,
            SMTO_ABORTIFHUNG, BP_WIN_IPC_TIMEOUT_MS, &res)) {
        return BP_ERR_IPC_BUSY;
    }
    *response_len = call.response_len;
    return call.result;
}

static void bp_win_serve_client(BpWinIpcServer *server, HANDLE pipe, BpWinIpcOp *op) {
    uint8_t *request = (uint8_t *)malloc(BP_IPC_MAX_FRAME_BYTES + 1u);
    uint8_t *response = (uint8_t *)malloc(BP_IPC_MAX_FRAME_BYTES + 1u);
    size_t used = 0;
    uint64_t deadline = GetTickCount64() + BP_WIN_IPC_TIMEOUT_MS;
    if (!request || !response) { free(request); free(response); return; }
    while (WaitForSingleObject(server->stop_event, 0) == WAIT_TIMEOUT) {
        if (used == BP_IPC_MAX_FRAME_BYTES + 1u) {
            bp_win_send_error(server, pipe, op, BP_ERR_INVALID_ARG, "frame exceeds 1 MiB limit"); break;
        }
        uint64_t now = GetTickCount64();
        if (now >= deadline) break;
        DWORD got = 0;
        DWORD want = (DWORD)(BP_IPC_MAX_FRAME_BYTES + 1u - used);
        bp_win_op_reset(op);
        BOOL ok = ReadFile(pipe, request + used, want, NULL, &op->ov);
        if (!ok && GetLastError() != ERROR_IO_PENDING) break;
        BpErr err = bp_win_op_wait(pipe, op, server->stop_event, (DWORD)(deadline - now), &got);
        if (err != BP_OK || got == 0) break;
        used += got;
        uint8_t *nl = (uint8_t *)memchr(request, '\n', used);
        if (!nl) continue;
        size_t line_len = (size_t)(nl - request);
        if (line_len > BP_IPC_MAX_FRAME_BYTES) {
            bp_win_send_error(server, pipe, op, BP_ERR_INVALID_ARG, "frame exceeds 1 MiB limit"); break;
        }
        size_t response_len = 0;
        BpErr handled = bp_win_dispatch_main(server->daemon, request, line_len,
            response, BP_IPC_MAX_FRAME_BYTES, &response_len);
        if (handled != BP_OK || response_len == 0 || response_len > BP_IPC_MAX_FRAME_BYTES) {
            bp_win_send_error(server, pipe, op, handled == BP_OK ? BP_ERR_INTERNAL : handled, "request failed");
        } else {
            (void)bp_win_write_all(pipe, op, server->stop_event, GetTickCount64() + BP_WIN_IPC_TIMEOUT_MS, response, response_len);
        }
        break;
    }
    free(request); free(response);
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
        if (!signaled && server->ready_event) { SetEvent(server->ready_event); signaled = true; }
        if (!connected && GetLastError() == ERROR_IO_PENDING) {
            DWORD ignored = 0;
            if (bp_win_op_wait(pipe, op, server->stop_event, INFINITE, &ignored) != BP_OK) break;
        } else if (!connected && GetLastError() != ERROR_PIPE_CONNECTED) {
            bp_win_close_pipe_locked(server, &pipe);
            continue;
        }
        bp_win_serve_client(server, pipe, op);
        (void)DisconnectNamedPipe(pipe);
    }
    bp_win_close_pipe_locked(server, &pipe);
    free(path); LocalFree(sd); bp_win_op_free(op);
    return 0u;
}

BpErr bp_win_ipc_start(BpWinIpcServer *server, BpWinDaemon *daemon) {
    if (!server || !daemon) return BP_ERR_INVALID_ARG;
    ZeroMemory(server, sizeof(*server));
    InitializeSRWLock(&server->pipe_lock);
    server->daemon = daemon;
    if (daemon->pipe_path[0] == '\0') {
        BpErr err = bp_win_default_pipe_path(daemon->pipe_path, sizeof(daemon->pipe_path));
        if (err != BP_OK) return err;
    }
    wchar_t *path = bp_win_pipe_wide(daemon->pipe_path);
    if (!path) return BP_ERR_INVALID_ARG;
    PSECURITY_DESCRIPTOR sd = bp_win_user_sd();
    if (!sd) { free(path); return bp_win_ipc_err(GetLastError()); }
    SECURITY_ATTRIBUTES sa = { sizeof(sa), sd, FALSE };
    SetLastError(ERROR_SUCCESS);
    HANDLE mutex = CreateMutexW(&sa, TRUE, BP_WIN_MUTEX_NAME);
    DWORD mutex_err = GetLastError();
    if (!mutex || mutex_err == ERROR_ALREADY_EXISTS) {
        if (mutex) { (void)ReleaseMutex(mutex); CloseHandle(mutex); }
        LocalFree(sd); free(path); return mutex ? BP_ERR_IPC_BUSY : bp_win_ipc_err(mutex_err);
    }
    daemon->mutex = mutex;
    server->stop_event = CreateEventW(NULL, TRUE, FALSE, NULL);
    server->ready_event = CreateEventW(NULL, TRUE, FALSE, NULL);
    HANDLE pipe = (server->stop_event && server->ready_event) ? bp_win_new_pipe(path, sd) : INVALID_HANDLE_VALUE;
    DWORD pipe_err = (server->stop_event && server->ready_event) ? GetLastError() : ERROR_NOT_ENOUGH_MEMORY;
    LocalFree(sd); free(path);
    if (pipe == INVALID_HANDLE_VALUE || !pipe) {
        if (server->stop_event) CloseHandle(server->stop_event);
        if (server->ready_event) CloseHandle(server->ready_event);
        server->stop_event = NULL; server->ready_event = NULL;
        (void)ReleaseMutex(mutex); CloseHandle(mutex); daemon->mutex = NULL;
        return bp_win_ipc_err(pipe_err);
    }
    server->pipe = pipe;
    server->thread = CreateThread(NULL, 0u, bp_win_ipc_thread, server, 0u, NULL);
    if (!server->thread) {
        DWORD err = GetLastError();
        CloseHandle(pipe); CloseHandle(server->stop_event); CloseHandle(server->ready_event);
        server->pipe = NULL; server->stop_event = NULL; server->ready_event = NULL;
        (void)ReleaseMutex(mutex); CloseHandle(mutex); daemon->mutex = NULL;
        return bp_win_ipc_err(err);
    }
    server->running = true;
    if (WaitForSingleObject(server->ready_event, BP_WIN_IPC_TIMEOUT_MS) != WAIT_OBJECT_0) {
        bp_win_ipc_stop(server);
        return BP_ERR_IPC_DISCONNECT;
    }
    return BP_OK;
}

void bp_win_ipc_stop(BpWinIpcServer *server) {
    if (!server) return;
    if (server->stop_event) SetEvent(server->stop_event);
    AcquireSRWLockShared(&server->pipe_lock);
    if (server->pipe) (void)CancelIoEx(server->pipe, NULL);
    ReleaseSRWLockShared(&server->pipe_lock);
    if (server->thread) {
        while (true) {
            DWORD w = MsgWaitForMultipleObjects(1, &server->thread, FALSE, 100, QS_ALLINPUT);
            if (w == WAIT_OBJECT_0 || w == WAIT_FAILED) break;
            MSG msg;
            while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
                TranslateMessage(&msg); DispatchMessageW(&msg);
            }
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
}
