#include "bp_win_internal.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BP_WIN_IO_CHUNK 65536u
#define BP_WIN_PROBE_TIMEOUT_MS 2000u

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

wchar_t *bp_win_pipe_wide(const char *path) {
    char local[256];
    if (!path || path[0] == '\0') {
        if (bp_win_default_pipe_path(local, sizeof(local)) != BP_OK) return NULL;
        path = local;
    }
    const char prefix[] = "\\\\.\\pipe\\";
    const char *name = path;
    if (_strnicmp(path, prefix, sizeof(prefix) - 1u) == 0) name = path + sizeof(prefix) - 1u;
    if (!*name || strlen(name) > 200u || strstr(name, "..") || strchr(name, '/') ||
        strchr(name, '\\') || strchr(name, ':')) return NULL;
    wchar_t *wide = bp_win_utf8_to_wide(name);
    if (!wide) return NULL;
    size_t need = wcslen(wide) + 16u;
    wchar_t *out = (wchar_t *)malloc(need * sizeof(wchar_t));
    if (!out) { free(wide); return NULL; }
    swprintf_s(out, need, L"\\\\.\\pipe\\%ls", wide);
    free(wide);
    return out;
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

static TOKEN_USER *bp_win_token_user(HANDLE proc) {
    HANDLE tok = NULL; DWORD need = 0; TOKEN_USER *user = NULL;
    if (!OpenProcessToken(proc, TOKEN_QUERY, &tok)) return NULL;
    GetTokenInformation(tok, TokenUser, NULL, 0, &need);
    if (need > 0) user = (TOKEN_USER *)malloc(need);
    if (user && !GetTokenInformation(tok, TokenUser, user, need, &need)) { free(user); user = NULL; }
    CloseHandle(tok);
    return user;
}

static bool bp_win_pipe_server_same_user(HANDLE pipe) {
    ULONG spid = 0;
    if (!GetNamedPipeServerProcessId(pipe, &spid) || !spid) return false;
    if ((DWORD)spid == GetCurrentProcessId()) return true;
    HANDLE proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, (DWORD)spid);
    if (!proc) return false;
    TOKEN_USER *srv = bp_win_token_user(proc), *me = bp_win_token_user(GetCurrentProcess());
    bool same = srv && me && EqualSid(srv->User.Sid, me->User.Sid);
    free(srv); free(me); CloseHandle(proc);
    return same;
}

static HANDLE bp_win_open_pipe(const wchar_t *path, uint64_t deadline, DWORD *out_err) {
    while (true) {
        HANDLE pipe = CreateFileW(path, GENERIC_READ | GENERIC_WRITE, 0u, NULL, OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS, NULL);
        if (pipe != INVALID_HANDLE_VALUE) {
            if (!bp_win_pipe_server_same_user(pipe)) {
                CloseHandle(pipe); *out_err = ERROR_ACCESS_DENIED; return INVALID_HANDLE_VALUE;
            }
            *out_err = ERROR_SUCCESS; return pipe;
        }
        DWORD err = GetLastError();
        if (err != ERROR_PIPE_BUSY) { *out_err = err; return INVALID_HANDLE_VALUE; }
        uint64_t now = GetTickCount64();
        if (now >= deadline) { *out_err = ERROR_TIMEOUT; return INVALID_HANDLE_VALUE; }
        if (!WaitNamedPipeW(path, (DWORD)(deadline - now))) {
            err = GetLastError();
            if (err != ERROR_SEM_TIMEOUT && err != ERROR_PIPE_BUSY) { *out_err = err; return INVALID_HANDLE_VALUE; }
        }
    }
}

static BpErr bp_win_ipc_request_ms(const char *socket_path, const uint8_t *req_bytes, size_t req_len,
    uint8_t *resp_buf, size_t resp_cap, size_t *out_resp_len, DWORD timeout_ms) {
    if (out_resp_len) *out_resp_len = 0;
    if (!req_bytes || req_len == 0 || req_len > BP_IPC_MAX_FRAME_BYTES ||
        !resp_buf || resp_cap == 0 || !out_resp_len) return BP_ERR_INVALID_ARG;
    wchar_t *path = bp_win_pipe_wide(socket_path);
    if (!path) return BP_ERR_INVALID_ARG;
    uint64_t deadline = GetTickCount64() + timeout_ms;
    DWORD open_err = ERROR_SUCCESS;
    HANDLE pipe = bp_win_open_pipe(path, deadline, &open_err);
    free(path);
    if (pipe == INVALID_HANDLE_VALUE) {
        if (open_err == ERROR_FILE_NOT_FOUND || open_err == ERROR_PATH_NOT_FOUND) return BP_ERR_IPC_DISCONNECT;
        return bp_win_ipc_err(open_err);
    }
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
    bool complete = false;
    while (err == BP_OK) {
        uint64_t now = GetTickCount64();
        if (now >= deadline) { err = BP_ERR_IPC_BUSY; break; }
        uint8_t chunk[4096];
        DWORD read = 0;
        bp_win_op_reset(op);
        BOOL ok = ReadFile(pipe, chunk, sizeof(chunk), NULL, &op->ov);
        if (!ok && GetLastError() != ERROR_IO_PENDING) { err = bp_win_ipc_err(GetLastError()); break; }
        err = bp_win_op_wait(pipe, op, NULL, (DWORD)(deadline - now), &read);
        if (err != BP_OK) break;
        if (read == 0) { err = BP_ERR_IPC_DISCONNECT; break; }
        uint8_t *nl = (uint8_t *)memchr(chunk, '\n', read);
        size_t take = nl ? (size_t)(nl - chunk) : read;
        if (got + take > resp_cap || got + take > BP_IPC_MAX_FRAME_BYTES) {
            err = BP_ERR_INVALID_ARG; break;
        }
        memcpy(resp_buf + got, chunk, take);
        got += take;
        if (nl) { complete = true; break; }
    }
    if (err == BP_OK && (!complete || got == 0)) err = BP_ERR_IPC_DISCONNECT;
    if (got < resp_cap) resp_buf[got] = '\0';
    *out_resp_len = complete ? got : 0;
    bp_win_op_free(op); CloseHandle(pipe);
    return err;
}

BpErr bp_host_ipc_request(const char *socket_path, const uint8_t *req_bytes, size_t req_len,
    uint8_t *resp_buf, size_t resp_cap, size_t *out_resp_len) {
    return bp_win_ipc_request_ms(socket_path, req_bytes, req_len, resp_buf, resp_cap,
        out_resp_len, BP_WIN_IPC_TIMEOUT_MS);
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
    const size_t cap = 65536u;
    uint8_t *reply = (uint8_t *)malloc(cap);
    if (!reply) return BP_ERR_INTERNAL;
    size_t len = 0;
    BpErr err = bp_win_ipc_request_ms(path, (const uint8_t *)probe, sizeof(probe) - 1u,
        reply, cap, &len, BP_WIN_PROBE_TIMEOUT_MS);
    bool ok = err == BP_OK && bp_win_json_ok_true(reply, len);
    free(reply);
    return ok ? BP_OK : BP_ERR_IPC_DISCONNECT;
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
    uint64_t deadline = GetTickCount64() + BP_WIN_PROBE_TIMEOUT_MS;
    do {
        if (bp_win_probe(socket_path) == BP_OK) return BP_OK;
        if (GetTickCount64() >= deadline) break;
        Sleep(25u);
    } while (true);
    return BP_ERR_IPC_DISCONNECT;
}
