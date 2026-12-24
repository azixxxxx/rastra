#include "bp_win_internal.h"

#include <stdlib.h>
#include <string.h>

static HANDLE bp_win_open_pipe(const wchar_t *path, uint64_t deadline, DWORD *out_err) {
    while (true) {
        HANDLE pipe = CreateFileW(path, GENERIC_READ | GENERIC_WRITE, 0u, NULL, OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS, NULL);
        if (pipe != INVALID_HANDLE_VALUE) { *out_err = ERROR_SUCCESS; return pipe; }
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

BpErr bp_host_ipc_request(const char *socket_path, const uint8_t *req_bytes, size_t req_len,
    uint8_t *resp_buf, size_t resp_cap, size_t *out_resp_len) {
    if (out_resp_len) *out_resp_len = 0;
    if (!req_bytes || req_len == 0 || req_len > BP_IPC_MAX_FRAME_BYTES ||
        !resp_buf || resp_cap == 0 || !out_resp_len) return BP_ERR_INVALID_ARG;
    wchar_t *path = bp_win_pipe_wide(socket_path);
    if (!path) return BP_ERR_INVALID_ARG;
    uint64_t deadline = GetTickCount64() + BP_WIN_IPC_TIMEOUT_MS;
    DWORD open_err = ERROR_SUCCESS;
    HANDLE pipe = bp_win_open_pipe(path, deadline, &open_err);
    free(path);
    if (pipe == INVALID_HANDLE_VALUE) return bp_win_ipc_err(open_err);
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
