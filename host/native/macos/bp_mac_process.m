#include "bp_mac_internal.h"

#include <crt_externs.h>
#include <fcntl.h>
#include <libproc.h>
#include <limits.h>
#include <mach-o/dyld.h>
#include <signal.h>
#include <spawn.h>
#include <stdlib.h>
#include <string.h>
#include <sys/proc_info.h>
#include <unistd.h>

#ifndef POSIX_SPAWN_SETSID
#define POSIX_SPAWN_SETSID 0x0400
#endif

int64_t bp_mac_proc_start_time_us(pid_t pid) {
    if (pid <= 0) return -1;
    struct proc_bsdinfo bsd;
    memset(&bsd, 0, sizeof(bsd));
    int n = proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &bsd, (int)sizeof(bsd));
    if (n != (int)sizeof(bsd)) return -1;
    return (int64_t)bsd.pbi_start_tvsec * 1000000LL + (int64_t)bsd.pbi_start_tvusec;
}

bool bp_mac_canonical_self_exe(char *out, size_t cap) {
    if (!out || cap < PATH_MAX) return false;
    char raw[PATH_MAX];
    uint32_t sz = (uint32_t)sizeof(raw);
    if (_NSGetExecutablePath(raw, &sz) != 0) return false;
    return realpath(raw, out) != NULL;
}

int32_t bp_host_current_exe_path(uint8_t *out_buf, size_t out_cap) {
    if (!out_buf || out_cap < 2u || out_cap > (size_t)INT_MAX) return BP_ERR_INVALID_ARG;
    char canon[PATH_MAX];
    if (bp_mac_canonical_self_exe(canon, sizeof(canon))) {
        size_t len = strnlen(canon, sizeof(canon));
        if (len + 1u > out_cap) return BP_ERR_TOO_LARGE;
        memcpy(out_buf, canon, len + 1u);
        return (int32_t)len;
    }
    uint32_t sz = (uint32_t)out_cap;
    int rc = _NSGetExecutablePath((char *)out_buf, &sz);
    if (rc != 0) return (sz > (uint32_t)out_cap) ? BP_ERR_TOO_LARGE : BP_ERR_IO;
    return (int32_t)strnlen((const char *)out_buf, out_cap);
}

BpErr bp_host_spawn_detached(const char *exe_path, const char *args_nul_sep, size_t args_len, int64_t *out_pid) {
    if (!exe_path || exe_path[0] == '\0' || !out_pid) return BP_ERR_INVALID_ARG;
    *out_pid = 0;

    // Preserve empty string arguments between NUL delimiters (M9).
    size_t argc = 1;
    size_t pos = 0;
    while (args_nul_sep && pos < args_len) {
        size_t len = strnlen(args_nul_sep + pos, args_len - pos);
        argc++;
        pos += len + 1;
    }

    char **argv = (char **)calloc(argc + 1, sizeof(char *));
    if (!argv) return BP_ERR_INTERNAL;
    size_t idx = 0;
    argv[idx++] = strdup(exe_path);
    pos = 0;
    while (args_nul_sep && pos < args_len && idx < argc) {
        size_t len = strnlen(args_nul_sep + pos, args_len - pos);
        char *copy = (char *)malloc(len + 1);
        if (!copy) {
            for (size_t i = 0; i < idx; i++) free(argv[i]);
            free(argv);
            return BP_ERR_INTERNAL;
        }
        if (len > 0) memcpy(copy, args_nul_sep + pos, len);
        copy[len] = '\0';
        argv[idx++] = copy;
        pos += len + 1;
    }
    argv[idx] = NULL;

    posix_spawnattr_t attr;
    posix_spawnattr_init(&attr);
    posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETSID);

    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_init(&fa);
    posix_spawn_file_actions_addopen(&fa, STDIN_FILENO, "/dev/null", O_RDONLY, 0);
    posix_spawn_file_actions_addopen(&fa, STDOUT_FILENO, "/dev/null", O_WRONLY, 0);
    posix_spawn_file_actions_addopen(&fa, STDERR_FILENO, "/dev/null", O_WRONLY, 0);

    pid_t pid = 0;
    int rc = posix_spawn(&pid, exe_path, &fa, &attr, argv, *_NSGetEnviron());
    posix_spawn_file_actions_destroy(&fa);
    posix_spawnattr_destroy(&attr);
    for (size_t i = 0; i < idx; i++) free(argv[i]);
    free(argv);

    if (rc != 0) return bp_mac_errno_to_err(rc);
    *out_pid = (int64_t)pid;
    return BP_OK;
}

static int64_t bp_mac_lock_start_time_for_pid(pid_t pid) {
    @autoreleasepool {
        NSString *lockPath = bp_mac_default_lock_path();
        NSData *data = lockPath.length ? [NSData dataWithContentsOfFile:lockPath] : nil;
        if (!data.length) return 0;
        id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        if (![obj isKindOfClass:[NSDictionary class]]) return 0;
        NSDictionary *dict = (NSDictionary *)obj;
        if (![dict[@"pid"] isKindOfClass:[NSNumber class]] || [dict[@"pid"] intValue] != (int)pid) return 0;
        if (![dict[@"start_us"] isKindOfClass:[NSNumber class]]) return 0;
        int64_t startUs = [dict[@"start_us"] longLongValue];
        return startUs > 0 ? startUs : 0;
    }
}

static void bp_mac_wait_pid_exit(pid_t pid, int max_polls) {
    for (int i = 0; i < max_polls; i++) {
        usleep(25000);
        if (kill(pid, 0) != 0 && errno == ESRCH) return;
    }
}

BpErr bp_host_terminate_pid(int64_t pid) {
    if (pid <= 1 || pid > INT32_MAX || (pid_t)pid == getpid()) return BP_ERR_INVALID_ARG;
    char current_path[PATH_MAX];
    if (!bp_mac_canonical_self_exe(current_path, sizeof(current_path))) return BP_ERR_IO;

    char target_raw[PROC_PIDPATHINFO_MAXSIZE];
    errno = 0;
    int target_len = proc_pidpath((pid_t)pid, target_raw, sizeof(target_raw));
    if (target_len <= 0) {
        if (errno == ESRCH) return BP_OK;
        return bp_mac_errno_to_err(errno);
    }
    if ((size_t)target_len >= sizeof(target_raw)) return BP_ERR_IO;
    target_raw[target_len] = '\0';
    char target_path[PATH_MAX];
    if (!realpath(target_raw, target_path)) {
        int saved = errno;
        if (kill((pid_t)pid, 0) != 0 && errno == ESRCH) return BP_OK;
        return bp_mac_errno_to_err(saved);
    }
    if (strcmp(current_path, target_path) != 0) return BP_ERR_PERMISSION;

    int64_t lock_start = bp_mac_lock_start_time_for_pid((pid_t)pid);
    if (lock_start > 0) {
        int64_t actual = bp_mac_proc_start_time_us((pid_t)pid);
        if (actual <= 0) {
            if (kill((pid_t)pid, 0) != 0 && errno == ESRCH) return BP_OK;
            return BP_ERR_PERMISSION;
        }
        if (actual != lock_start) return BP_ERR_PERMISSION;
    }

    if (kill((pid_t)pid, SIGTERM) != 0) {
        return (errno == ESRCH) ? BP_OK : bp_mac_errno_to_err(errno);
    }
    bp_mac_wait_pid_exit((pid_t)pid, 12);
    return BP_OK;
}

BpErr bp_host_force_stop(int64_t pid, const char *expected_exe, int64_t expected_start_us) {
    if (pid <= 1 || pid > INT32_MAX || (pid_t)pid == getpid()) return BP_ERR_INVALID_ARG;
    if (!expected_exe || expected_exe[0] == '\0' || expected_start_us <= 0) return BP_ERR_INVALID_ARG;

    char expected_canon[PATH_MAX];
    if (!realpath(expected_exe, expected_canon)) return bp_mac_errno_to_err(errno);

    char target_raw[PROC_PIDPATHINFO_MAXSIZE];
    errno = 0;
    int target_len = proc_pidpath((pid_t)pid, target_raw, sizeof(target_raw));
    if (target_len <= 0) {
        return (errno == ESRCH) ? BP_ERR_NOT_FOUND : bp_mac_errno_to_err(errno);
    }
    if ((size_t)target_len >= sizeof(target_raw)) return BP_ERR_IO;
    target_raw[target_len] = '\0';

    char target_canon[PATH_MAX];
    if (!realpath(target_raw, target_canon)) {
        int saved = errno;
        if (kill((pid_t)pid, 0) != 0 && errno == ESRCH) return BP_ERR_NOT_FOUND;
        return bp_mac_errno_to_err(saved);
    }
    if (strcmp(expected_canon, target_canon) != 0) return BP_ERR_PERMISSION;

    int64_t actual_start_us = bp_mac_proc_start_time_us((pid_t)pid);
    if (actual_start_us <= 0) {
        if (kill((pid_t)pid, 0) != 0 && errno == ESRCH) return BP_ERR_NOT_FOUND;
        return BP_ERR_PERMISSION;
    }
    if (actual_start_us != expected_start_us) return BP_ERR_PERMISSION;

    if (kill((pid_t)pid, SIGTERM) != 0) {
        return (errno == ESRCH) ? BP_OK : bp_mac_errno_to_err(errno);
    }
    for (int i = 0; i < 12; i++) {
        usleep(25000);
        if (kill((pid_t)pid, 0) != 0 && errno == ESRCH) return BP_OK;
    }
    // Re-verify kernel start time before escalating to SIGKILL (prevents PID-reuse races).
    if (bp_mac_proc_start_time_us((pid_t)pid) != expected_start_us) return BP_OK;
    if (kill((pid_t)pid, SIGKILL) != 0 && errno != ESRCH) return bp_mac_errno_to_err(errno);
    bp_mac_wait_pid_exit((pid_t)pid, 12);
    return BP_OK;
}
