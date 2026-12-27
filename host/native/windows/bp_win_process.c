#include "bp_win_internal.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static size_t bp_win_quote_size(const char *arg, size_t len) {
    size_t out = 2u, slashes = 0u;
    for (size_t i = 0; i < len; i++) {
        if (arg[i] == '\\') slashes++;
        else {
            if (arg[i] == '"') out += slashes * 2u + 2u;
            else out += slashes + 1u;
            slashes = 0;
        }
    }
    return out + slashes * 2u;
}

static void bp_win_quote_append(char *dst, size_t *off, const char *arg, size_t len) {
    size_t at = *off, slashes = 0;
    dst[at++] = '"';
    for (size_t i = 0; i < len; i++) {
        if (arg[i] == '\\') { slashes++; continue; }
        size_t count = slashes;
        if (arg[i] == '"') count = slashes * 2u + 1u;
        for (size_t k = 0; k < count; k++) dst[at++] = '\\';
        dst[at++] = arg[i];
        slashes = 0;
    }
    for (size_t k = 0; k < slashes * 2u; k++) dst[at++] = '\\';
    dst[at++] = '"';
    *off = at;
}

BpErr bp_host_spawn_detached(const char *exe, const char *args, size_t args_len, int64_t *out_pid) {
    if (!exe || !exe[0] || !out_pid) return BP_ERR_INVALID_ARG;
    *out_pid = 0;
    size_t cap = bp_win_quote_size(exe, strlen(exe)) + 1u;
    size_t pos = 0;
    while (args && pos < args_len) {
        size_t len = strnlen(args + pos, args_len - pos);
        size_t quoted = bp_win_quote_size(args + pos, len);
        if (quoted > SIZE_MAX - cap - 1u) return BP_ERR_INVALID_ARG;
        cap += quoted + 1u;
        pos += len + 1u;
    }
    char *cmd = (char *)calloc(cap + 1u, 1);
    if (!cmd) return BP_ERR_INTERNAL;
    size_t off = 0;
    bp_win_quote_append(cmd, &off, exe, strlen(exe));
    pos = 0;
    while (args && pos < args_len) {
        size_t len = strnlen(args + pos, args_len - pos);
        cmd[off++] = ' ';
        bp_win_quote_append(cmd, &off, args + pos, len);
        pos += len + 1u;
    }
    wchar_t *wide = bp_win_utf8_to_wide(cmd);
    free(cmd);
    if (!wide) return BP_ERR_INTERNAL;
    STARTUPINFOW si = { .cb = sizeof(si) };
    PROCESS_INFORMATION pi = { 0 };
    BOOL ok = CreateProcessW(NULL, wide, NULL, NULL, FALSE,
        DETACHED_PROCESS | CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP, NULL, NULL, &si, &pi);
    DWORD err = ok ? ERROR_SUCCESS : GetLastError();
    free(wide);
    if (!ok) return bp_win_err_to_bp(err);
    *out_pid = (int64_t)pi.dwProcessId;
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return BP_OK;
}

static BpErr bp_win_open_verified(int64_t pid, const char *expected, int64_t start_us, HANDLE *out) {
    if (pid <= 0 || pid > 0xffffffffLL || (DWORD)pid == GetCurrentProcessId()) return BP_ERR_INVALID_ARG;
    HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | SYNCHRONIZE,
        FALSE, (DWORD)pid);
    if (!process) return GetLastError() == ERROR_INVALID_PARAMETER ? BP_ERR_NOT_FOUND : bp_win_err_to_bp(GetLastError());
    wchar_t target[BP_WIN_MAX_PATH], wanted[BP_WIN_MAX_PATH];
    DWORD target_len = BP_WIN_MAX_PATH;
    if (!QueryFullProcessImageNameW(process, 0, target, &target_len)) {
        DWORD err = GetLastError();
        CloseHandle(process);
        return bp_win_err_to_bp(err);
    }
    if (!expected || MultiByteToWideChar(CP_UTF8, 0, expected, -1, wanted, BP_WIN_MAX_PATH) <= 0 ||
        CompareStringOrdinal(wanted, -1, target, (int)target_len, TRUE) != CSTR_EQUAL ||
        bp_win_process_start_us(process) != (uint64_t)start_us) {
        CloseHandle(process);
        return BP_ERR_PERMISSION;
    }
    *out = process;
    return BP_OK;
}

BpErr bp_host_force_stop(int64_t pid, const char *expected_exe, int64_t expected_start_us) {
    if (!expected_exe || !expected_exe[0] || expected_start_us <= 0) return BP_ERR_INVALID_ARG;
    HANDLE process = NULL;
    BpErr open_err = bp_win_open_verified(pid, expected_exe, expected_start_us, &process);
    if (open_err != BP_OK) return open_err;
    BOOL ok = TerminateProcess(process, 0);
    DWORD err = ok ? ERROR_SUCCESS : GetLastError();
    if (ok) {
        if (WaitForSingleObject(process, 2000u) != WAIT_OBJECT_0)
            fprintf(stderr, "rastra: force_stop wait timed out for pid %lld\n", (long long)pid);
    } else if (WaitForSingleObject(process, 0) == WAIT_OBJECT_0) ok = TRUE;
    CloseHandle(process);
    return ok ? BP_OK : bp_win_err_to_bp(err);
}

BpErr bp_host_terminate_pid(int64_t pid) {
    if (pid <= 0 || pid > 0xffffffffLL || (DWORD)pid == GetCurrentProcessId()) return BP_ERR_INVALID_ARG;
    HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | SYNCHRONIZE,
        FALSE, (DWORD)pid);
    if (!process) return GetLastError() == ERROR_INVALID_PARAMETER ? BP_OK : bp_win_err_to_bp(GetLastError());
    wchar_t self[BP_WIN_MAX_PATH], target[BP_WIN_MAX_PATH];
    DWORD self_len = BP_WIN_MAX_PATH, target_len = BP_WIN_MAX_PATH;
    BOOL ok = QueryFullProcessImageNameW(GetCurrentProcess(), 0, self, &self_len) &&
              QueryFullProcessImageNameW(process, 0, target, &target_len) &&
              CompareStringOrdinal(self, (int)self_len, target, (int)target_len, TRUE) == CSTR_EQUAL;
    if (!ok) { CloseHandle(process); return BP_ERR_PERMISSION; }
    ok = TerminateProcess(process, 0);
    DWORD err = ok ? ERROR_SUCCESS : GetLastError();
    if (ok) {
        if (WaitForSingleObject(process, 2000u) != WAIT_OBJECT_0)
            fprintf(stderr, "rastra: terminate_pid wait timed out for pid %lld\n", (long long)pid);
    } else if (WaitForSingleObject(process, 0) == WAIT_OBJECT_0) ok = TRUE;
    CloseHandle(process);
    return ok ? BP_OK : bp_win_err_to_bp(err);
}
