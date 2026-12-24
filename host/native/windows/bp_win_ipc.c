#include "bp_win_internal.h"

#include <sddl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define BP_WIN_MUTEX_NAME L"Local\\BloodpaperDaemon"
#define BP_WIN_IO_CHUNK 65536u

typedef struct BpWinIpcOp { OVERLAPPED ov; } BpWinIpcOp;

static BpErr bp_win_ipc_err(DWORD err) {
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
    if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl, SDDL_REVISION_1, &sd, NULL)) sd = NULL;
done:
    if (sid) LocalFree(sid); free(user); CloseHandle(token);
    return sd;
}

static wchar_t *bp_win_pipe_wide(const char *path) {
    char local[256];
    if (!path || path[0] == '\0') {
        if (bp_win_default_pipe_path(local, sizeof(local)) != BP_OK) return NULL;
        path = local;
    }
    return bp_win_utf8_to_wide(path);
}

static HANDLE bp_win_new_pipe(const wchar_t *path, PSECURITY_DESCRIPTOR sd, bool first) {
    DWORD flags = FILE_FLAG_OVERLAPPED | (first ? FILE_FLAG_FIRST_PIPE_INSTANCE : 0u);
    SECURITY_ATTRIBUTES sa = { sizeof(sa), sd, FALSE };
    return CreateNamedPipeW(path, PIPE_ACCESS_DUPLEX | flags,
        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
        1u, BP_WIN_IO_CHUNK, BP_WIN_IO_CHUNK, 0u, &sa);
}

static BpWinIpcOp *bp_win_op_new(void) {
    BpWinIpcOp *op = (BpWinIpcOp *)calloc(1, sizeof(*op));
    if (!op) return NULL;
    op->ov.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!op->ov.hEvent) { free(op); return NULL; }
    return op;
}

static void bp_win_op_reset(BpWinIpcOp *op) {
    HANDLE event = op->ov.hEvent;
    ZeroMemory(&op->ov, sizeof(op->ov)); op->ov.hEvent = event; ResetEvent(event);
}

static void bp_win_op_free(BpWinIpcOp *op) {
    if (!op) return;
    CloseHandle(op->ov.hEvent); free(op);
}

static BpErr bp_win_op_wait(HANDLE pipe, BpWinIpcOp *op, HANDLE stop,
    DWORD timeout_ms, DWORD *bytes) {
    HANDLE waits[2]; DWORD count = 1;
    waits[0] = op->ov.hEvent;
    if (stop) waits[count++] = stop;
    DWORD wr = WaitForMultipleObjects(count, waits, FALSE, timeout_ms);
    if (stop && wr == (DWORD)WAIT_OBJECT_0 + 1u) {
        CancelIoEx(pipe, NULL); (void)GetOverlappedResult(pipe, &op->ov, bytes, TRUE);
        return BP_ERR_IPC_DISCONNECT;
    }
    if (wr == WAIT_TIMEOUT) {
        CancelIoEx(pipe, NULL); (void)GetOverlappedResult(pipe, &op->ov, bytes, TRUE);
        return BP_ERR_IPC_BUSY;
    }
    if (wr != WAIT_OBJECT_0) return bp_win_ipc_err(GetLastError());
    if (!GetOverlappedResult(pipe, &op->ov, bytes, FALSE)) return bp_win_ipc_err(GetLastError());
    return BP_OK;
}

static BpErr bp_win_write_all(HANDLE pipe, BpWinIpcOp *op, HANDLE stop, uint64_t deadline,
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

static void bp_win_send_error(BpWinIpcServer *server, HANDLE pipe, BpWinIpcOp *op,
    BpErr err, const char *msg) {
    char line[256];
    int n = snprintf(line, sizeof(line),
        "{\"v\":1,\"id\":0,\"ok\":false,\"error\":{\"code\":\"%s\",\"msg\":\"%s\"}}\n",
        bp_win_err_code(err), msg);
    if (n > 0 && (size_t)n < sizeof(line)) {
        (void)bp_win_write_all(pipe, op, server->stop_event, GetTickCount64() + BP_WIN_IPC_TIMEOUT_MS, (const uint8_t *)line, (size_t)n);
        (void)FlushFileBuffers(pipe);
    }
}

static void bp_win_serve_client(BpWinIpcServer *server, HANDLE pipe, BpWinIpcOp *op) {
    uint8_t *request = (uint8_t *)malloc(BP_IPC_MAX_FRAME_BYTES + 1u);
    uint8_t *response = (uint8_t *)malloc(BP_IPC_MAX_FRAME_BYTES + 1u); size_t used = 0;
    if (!request || !response) { free(request); free(response); return; }
    while (WaitForSingleObject(server->stop_event, 0) == WAIT_TIMEOUT) {
        if (used == BP_IPC_MAX_FRAME_BYTES + 1u) {
            bp_win_send_error(server, pipe, op, BP_ERR_INVALID_ARG, "frame exceeds 1 MiB limit"); break;
        }
        DWORD got = 0;
        DWORD want = (DWORD)(BP_IPC_MAX_FRAME_BYTES + 1u - used);
        bp_win_op_reset(op);
        BOOL ok = ReadFile(pipe, request + used, want, NULL, &op->ov);
        if (!ok && GetLastError() != ERROR_IO_PENDING) break;
        BpErr err = bp_win_op_wait(pipe, op, server->stop_event, BP_WIN_IPC_TIMEOUT_MS, &got);
        if (err != BP_OK || got == 0) break;
        used += got;
        uint8_t *nl = (uint8_t *)memchr(request, '\n', used);
        if (!nl) continue;
        size_t line_len = (size_t)(nl - request);
        if (line_len > BP_IPC_MAX_FRAME_BYTES) {
            bp_win_send_error(server, pipe, op, BP_ERR_INVALID_ARG, "frame exceeds 1 MiB limit"); break;
        }
        size_t response_len = 0;
        BpErr handled = bp_win_daemon_handle_request(server->daemon, request, line_len,
            response, BP_IPC_MAX_FRAME_BYTES, &response_len);
        if (handled != BP_OK || response_len == 0 || response_len > BP_IPC_MAX_FRAME_BYTES) {
            bp_win_send_error(server, pipe, op, handled == BP_OK ? BP_ERR_INTERNAL : handled, "request failed");
        } else {
            (void)bp_win_write_all(pipe, op, server->stop_event, GetTickCount64() + BP_WIN_IPC_TIMEOUT_MS, response, response_len);
            (void)FlushFileBuffers(pipe);
        }
        break;
    }
    free(request);
    free(response);
}

static DWORD WINAPI bp_win_ipc_thread(void *arg) {
    BpWinIpcServer *server = (BpWinIpcServer *)arg;
    BpWinIpcOp *op = bp_win_op_new(); PSECURITY_DESCRIPTOR sd = bp_win_user_sd();
    wchar_t *path = bp_win_pipe_wide(server->daemon->pipe_path);
    HANDLE pipe = InterlockedExchangePointer((PVOID volatile *)&server->pipe, NULL);
    if (!op || !sd || !path) {
        if (pipe) CloseHandle(pipe);
        if (sd) LocalFree(sd);
        free(path); bp_win_op_free(op); return 1u;
    }
    while (WaitForSingleObject(server->stop_event, 0) == WAIT_TIMEOUT) {
        if (!pipe) {
            pipe = bp_win_new_pipe(path, sd, false);
            if (pipe == INVALID_HANDLE_VALUE) pipe = NULL; else (void)InterlockedExchangePointer((PVOID volatile *)&server->pipe, pipe);
        }
        if (!pipe) { Sleep(25); continue; }
        bp_win_op_reset(op);
        BOOL connected = ConnectNamedPipe(pipe, &op->ov);
        if (server->ready_event) SetEvent(server->ready_event);
        if (!connected && GetLastError() == ERROR_IO_PENDING) {
            DWORD ignored = 0;
            if (bp_win_op_wait(pipe, op, server->stop_event, INFINITE, &ignored) != BP_OK) break;
        } else if (!connected && GetLastError() != ERROR_PIPE_CONNECTED) {
            (void)InterlockedExchangePointer((PVOID volatile *)&server->pipe, NULL); CloseHandle(pipe); pipe = NULL; continue;
        }
        bp_win_serve_client(server, pipe, op);
        (void)DisconnectNamedPipe(pipe);
    }
    if (pipe) CloseHandle(pipe);
    free(path);
    LocalFree(sd);
    bp_win_op_free(op);
    return 0u;
}

BpErr bp_win_ipc_start(BpWinIpcServer *server, BpWinDaemon *daemon) {
    if (!server || !daemon) return BP_ERR_INVALID_ARG;
    ZeroMemory(server, sizeof(*server));
    server->daemon = daemon;
    if (daemon->pipe_path[0] == '\0') {
        BpErr err = bp_win_default_pipe_path(daemon->pipe_path, sizeof(daemon->pipe_path));
        if (err != BP_OK) return err;
    }
    wchar_t *path = bp_win_pipe_wide(daemon->pipe_path);
    if (!path) return BP_ERR_INVALID_ARG;
    PSECURITY_DESCRIPTOR sd = bp_win_user_sd();
    if (!sd) { free(path); return bp_win_ipc_err(GetLastError()); }
    SECURITY_ATTRIBUTES sa = { sizeof(sa), sd, FALSE }; SetLastError(ERROR_SUCCESS); HANDLE mutex = CreateMutexW(&sa, TRUE, BP_WIN_MUTEX_NAME);
    DWORD mutex_err = GetLastError();
    if (!mutex || mutex_err == ERROR_ALREADY_EXISTS) {
        if (mutex) { (void)ReleaseMutex(mutex); CloseHandle(mutex); }
        LocalFree(sd); free(path); return mutex ? BP_ERR_IPC_BUSY : bp_win_ipc_err(mutex_err);
    }
    daemon->mutex = mutex;
    server->stop_event = CreateEventW(NULL, TRUE, FALSE, NULL); server->ready_event = CreateEventW(NULL, TRUE, FALSE, NULL);
    HANDLE pipe = server->stop_event ? bp_win_new_pipe(path, sd, true) : NULL; DWORD pipe_err = GetLastError();
    LocalFree(sd); free(path);
    if (pipe == INVALID_HANDLE_VALUE || !pipe) {
        if (server->stop_event) CloseHandle(server->stop_event); if (server->ready_event) CloseHandle(server->ready_event); server->ready_event = NULL;
        (void)ReleaseMutex(mutex); CloseHandle(mutex); daemon->mutex = NULL;
        return bp_win_ipc_err(pipe_err);
    }
    server->pipe = pipe;
    server->thread = CreateThread(NULL, 0u, bp_win_ipc_thread, server, 0u, NULL);
    if (!server->thread) {
        DWORD err = GetLastError();
        CloseHandle(pipe); CloseHandle(server->stop_event); if (server->ready_event) CloseHandle(server->ready_event); server->ready_event = NULL;
        (void)ReleaseMutex(mutex); CloseHandle(mutex); daemon->mutex = NULL;
        return bp_win_ipc_err(err);
    }
    server->running = true;
    if (server->ready_event) {
        DWORD ready = WaitForSingleObject(server->ready_event, BP_WIN_IPC_TIMEOUT_MS);
        CloseHandle(server->ready_event);
        server->ready_event = NULL;
        if (ready != WAIT_OBJECT_0) return BP_ERR_IPC_DISCONNECT;
    }
    return BP_OK;
}

void bp_win_ipc_stop(BpWinIpcServer *server) {
    if (!server) return;
    if (server->stop_event) SetEvent(server->stop_event);
    HANDLE pipe = InterlockedExchangePointer((PVOID volatile *)&server->pipe, NULL);
    if (pipe) (void)CancelIoEx(pipe, NULL);
    if (server->thread) {
        (void)WaitForSingleObject(server->thread, INFINITE);
        CloseHandle(server->thread);
    }
    if (server->stop_event) CloseHandle(server->stop_event); if (server->ready_event) CloseHandle(server->ready_event);
    if (server->daemon && server->daemon->mutex) {
        (void)ReleaseMutex(server->daemon->mutex); CloseHandle(server->daemon->mutex); server->daemon->mutex = NULL;
    }
    server->pipe = NULL; server->thread = NULL; server->stop_event = NULL; server->ready_event = NULL; server->running = false;
}

BpErr bp_host_ipc_request(const char *socket_path, const uint8_t *req_bytes, size_t req_len,
    uint8_t *resp_buf, size_t resp_cap, size_t *out_resp_len) {
    if (out_resp_len) *out_resp_len = 0;
    if (!req_bytes || req_len == 0 || req_len > BP_IPC_MAX_FRAME_BYTES ||
        !resp_buf || resp_cap == 0 || !out_resp_len) return BP_ERR_INVALID_ARG;
    wchar_t *path = bp_win_pipe_wide(socket_path);
    if (!path) return BP_ERR_INVALID_ARG;
    uint64_t deadline = GetTickCount64() + BP_WIN_IPC_TIMEOUT_MS;
    if (!WaitNamedPipeW(path, BP_WIN_IPC_TIMEOUT_MS)) {
        DWORD err = GetLastError(); free(path); return bp_win_ipc_err(err);
    }
    HANDLE pipe = CreateFileW(path, GENERIC_READ | GENERIC_WRITE, 0u, NULL, OPEN_EXISTING,
        FILE_FLAG_OVERLAPPED, NULL);
    free(path);
    if (pipe == INVALID_HANDLE_VALUE) return bp_win_ipc_err(GetLastError());
    BpWinIpcOp *op = bp_win_op_new();
    uint8_t *wire = (uint8_t *)malloc(req_len + 1u);
    if (!op || !wire) {
        if (op) bp_win_op_free(op); free(wire); CloseHandle(pipe); return BP_ERR_INTERNAL;
    }
    memcpy(wire, req_bytes, req_len);
    if (wire[req_len - 1u] != '\n') wire[req_len++] = '\n';
    BpErr err = bp_win_write_all(pipe, op, NULL, deadline, wire, req_len);
    free(wire);
    size_t got = 0;
    while (err == BP_OK) {
        uint64_t now = GetTickCount64();
        if (now >= deadline) { err = BP_ERR_IPC_BUSY; break; }
        uint8_t chunk[4096];
        DWORD read = 0;
        bp_win_op_reset(op);
        BOOL ok = ReadFile(pipe, chunk, sizeof(chunk), NULL, &op->ov);
        if (!ok && GetLastError() != ERROR_IO_PENDING) { err = bp_win_ipc_err(GetLastError()); break; }
        err = bp_win_op_wait(pipe, op, NULL, (DWORD)(deadline - now), &read);
        if (err != BP_OK || read == 0) break;
        uint8_t *nl = (uint8_t *)memchr(chunk, '\n', read);
        size_t take = nl ? (size_t)(nl - chunk) : read;
        if (got + take > resp_cap || got + take > BP_IPC_MAX_FRAME_BYTES) {
            err = BP_ERR_INVALID_ARG; break;
        }
        memcpy(resp_buf + got, chunk, take);
        got += take;
        if (nl) { err = BP_OK; goto done; }
    }
    if (err == BP_OK && got == 0) err = BP_ERR_IPC_DISCONNECT;
done:
    if (got < resp_cap) resp_buf[got] = '\0';
    *out_resp_len = got; bp_win_op_free(op); CloseHandle(pipe);
    return err;
}

static bool bp_win_json_ok_true(const uint8_t *buf, size_t len) {
    for (size_t i = 0; i + 4u <= len; i++) {
        if (memcmp(buf + i, "\"ok\"", 4u) != 0) continue;
        size_t p = i + 4u;
        while (p < len && (buf[p] == ' ' || buf[p] == '\t' || buf[p] == '\r' || buf[p] == '\n')) p++;
        if (p >= len || buf[p++] != ':') continue;
        while (p < len && (buf[p] == ' ' || buf[p] == '\t' || buf[p] == '\r' || buf[p] == '\n')) p++;
        if (p + 4u > len || memcmp(buf + p, "true", 4u) != 0) continue;
        p += 4u;
        if (p == len || buf[p] == ',' || buf[p] == '}' || buf[p] == ' ' ||
            buf[p] == '\t' || buf[p] == '\r' || buf[p] == '\n') return true;
    }
    return false;
}

static BpErr bp_win_probe(const char *path) {
    static const char probe[] = "{\"v\":1,\"id\":0,\"cmd\":\"status\"}\n";
    uint8_t reply[4096]; size_t len = 0;
    BpErr err = bp_host_ipc_request(path, (const uint8_t *)probe, sizeof(probe) - 1u,
        reply, sizeof(reply), &len);
    return err == BP_OK && bp_win_json_ok_true(reply, len) ? BP_OK : BP_ERR_IPC_DISCONNECT;
}

BpErr bp_host_ipc_spawn_daemon(const char *exe_path, const char *socket_path) {
    char self[BP_WIN_MAX_PATH];
    if (!exe_path || exe_path[0] == '\0') {
        int32_t n = bp_host_current_exe_path((uint8_t *)self, sizeof(self));
        if (n <= 0) return BP_ERR_IO;
        exe_path = self;
    }
    char pipe_path[256];
    if (!socket_path || socket_path[0] == '\0') {
        BpErr err = bp_win_default_pipe_path(pipe_path, sizeof(pipe_path));
        if (err != BP_OK) return err;
        socket_path = pipe_path;
    }
    if (bp_win_probe(socket_path) == BP_OK) return BP_OK;
    static const char a0[] = "daemon";
    static const char a1[] = "--foreground";
    static const char a2[] = "--socket";
    size_t path_len = strlen(socket_path);
    size_t packed_len = sizeof(a0) + sizeof(a1) + sizeof(a2) + path_len + 1u;
    char *packed = (char *)malloc(packed_len);
    if (!packed) return BP_ERR_INTERNAL;
    size_t off = 0;
    memcpy(packed + off, a0, sizeof(a0)); off += sizeof(a0);
    memcpy(packed + off, a1, sizeof(a1)); off += sizeof(a1);
    memcpy(packed + off, a2, sizeof(a2)); off += sizeof(a2);
    memcpy(packed + off, socket_path, path_len + 1u); off += path_len + 1u;
    int64_t pid = 0;
    BpErr err = bp_host_spawn_detached(exe_path, packed, off, &pid);
    free(packed);
    if (err != BP_OK) return err;
    uint64_t deadline = GetTickCount64() + BP_WIN_IPC_TIMEOUT_MS;
    do {
        if (bp_win_probe(socket_path) == BP_OK) return BP_OK;
        if (GetTickCount64() >= deadline) break;
        Sleep(25u);
    } while (true);
    return BP_ERR_IPC_DISCONNECT;
}
