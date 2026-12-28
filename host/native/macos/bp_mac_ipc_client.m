#include "bp_mac_internal.h"

#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/ucred.h>
#include <sys/un.h>
#include <unistd.h>

bool bp_mac_write_all_bounded(int fd, const uint8_t *buf, size_t len, uint64_t deadline_ns) {
    size_t sent = 0;
    while (sent < len) {
        ssize_t w = send(fd, buf + sent, len - sent, 0);
        if (w > 0) {
            sent += (size_t)w;
            continue;
        }
        if (w < 0 && errno == EINTR) continue;
        if (w < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            uint64_t now = bp_mac_monotonic_ns();
            if (now >= deadline_ns) return false;
            int wait_ms = (int)((deadline_ns - now) / 1000000ULL);
            if (wait_ms < 1) wait_ms = 1;
            struct pollfd pfd = { .fd = fd, .events = POLLOUT, .revents = 0 };
            int pr = poll(&pfd, 1, wait_ms);
            if (pr < 0 && errno == EINTR) continue;
            if (pr <= 0) return false;
            continue;
        }
        return false;
    }
    return true;
}

static BpErr bp_mac_ipc_request_ms(
    const char    *socket_path,
    const uint8_t *req_bytes,
    size_t         req_len,
    uint8_t       *resp_buf,
    size_t         resp_cap,
    size_t        *out_resp_len,
    uint32_t       timeout_ms
) {
    if (out_resp_len) *out_resp_len = 0;
    if (!req_bytes || req_len == 0 || req_len > BP_IPC_MAX_FRAME_BYTES || !resp_buf || resp_cap == 0 || !out_resp_len) {
        return BP_ERR_INVALID_ARG;
    }
    @autoreleasepool {
        NSString *sockStr = bp_mac_resolve_socket_path(socket_path);
        struct sockaddr_un addr;
        memset(&addr, 0, sizeof(addr));
        addr.sun_family = AF_UNIX;
        if (!sockStr || strlen(sockStr.UTF8String) >= sizeof(addr.sun_path)) return BP_ERR_INVALID_ARG;
        bp_mac_copy_cstr(addr.sun_path, sizeof(addr.sun_path), sockStr.UTF8String);

        int fd = socket(AF_UNIX, SOCK_STREAM, 0);
        if (fd < 0) return bp_mac_errno_to_err(errno);
        int one = 1;
        (void)setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof(one));
        (void)fcntl(fd, F_SETFD, FD_CLOEXEC);
        (void)fcntl(fd, F_SETFL, O_NONBLOCK);

        uint64_t tmo = timeout_ms > 0 ? (uint64_t)timeout_ms : (uint64_t)BP_IPC_TIMEOUT_MS;
        uint64_t deadline = bp_mac_monotonic_ns() + tmo * 1000000ULL;
        int crc = connect(fd, (struct sockaddr *)&addr, (socklen_t)sizeof(addr));
        if (crc != 0) {
            if (errno != EINPROGRESS && errno != EAGAIN) {
                int saved = errno;
                close(fd);
                return saved == ENOENT ? BP_ERR_IPC_DISCONNECT : bp_mac_errno_to_err(saved);
            }
            for (;;) {
                uint64_t now = bp_mac_monotonic_ns();
                if (now >= deadline) { close(fd); return BP_ERR_IPC_BUSY; }
                int wait_ms = (int)((deadline - now) / 1000000ULL);
                if (wait_ms < 1) wait_ms = 1;
                struct pollfd pfd = { .fd = fd, .events = POLLOUT, .revents = 0 };
                int pr = poll(&pfd, 1, wait_ms);
                if (pr < 0 && errno == EINTR) continue;
                if (pr <= 0) { close(fd); return BP_ERR_IPC_BUSY; }
                break;
            }
            int so_err = 0;
            socklen_t slen = sizeof(so_err);
            if (getsockopt(fd, SOL_SOCKET, SO_ERROR, &so_err, &slen) != 0 || so_err != 0) {
                close(fd);
                int err = so_err ? so_err : ECONNREFUSED;
                return err == ENOENT ? BP_ERR_IPC_DISCONNECT : bp_mac_errno_to_err(err);
            }
        }
        struct xucred cred;
        socklen_t clen = (socklen_t)sizeof(cred);
        if (getsockopt(fd, SOL_LOCAL, LOCAL_PEERCRED, &cred, &clen) != 0 ||
            cred.cr_version != XUCRED_VERSION || cred.cr_uid != geteuid()) {
            close(fd);
            return BP_ERR_PERMISSION;
        }

        if (!bp_mac_write_all_bounded(fd, req_bytes, req_len, deadline)) {
            close(fd);
            return BP_ERR_IPC_DISCONNECT;
        }
        if (req_bytes[req_len - 1] != '\n') {
            const uint8_t nl = '\n';
            if (!bp_mac_write_all_bounded(fd, &nl, 1, deadline)) {
                close(fd);
                return BP_ERR_IPC_DISCONNECT;
            }
        }

        size_t got = 0;
        bool found_nl = false;
        while (!found_nl) {
            uint64_t now = bp_mac_monotonic_ns();
            if (now >= deadline) {
                close(fd);
                return BP_ERR_IPC_BUSY;
            }
            int wait_ms = (int)((deadline - now) / 1000000ULL);
            if (wait_ms < 1) wait_ms = 1;
            struct pollfd pfd = { .fd = fd, .events = POLLIN, .revents = 0 };
            int pr = poll(&pfd, 1, wait_ms);
            if (pr == 0) {
                close(fd);
                return BP_ERR_IPC_BUSY;
            }
            if (pr < 0) {
                if (errno == EINTR) continue;
                int saved = errno;
                close(fd);
                return bp_mac_errno_to_err(saved);
            }
            uint8_t chunk[4096];
            ssize_t r = read(fd, chunk, sizeof(chunk));
            if (r == 0) break;
            if (r < 0) {
                if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) continue;
                int saved = errno;
                close(fd);
                return bp_mac_errno_to_err(saved);
            }
            const uint8_t *nl = (const uint8_t *)memchr(chunk, '\n', (size_t)r);
            size_t take = nl ? (size_t)(nl - chunk) : (size_t)r;
            if (got + take > resp_cap || got + take > BP_IPC_MAX_FRAME_BYTES) {
                close(fd);
                return BP_ERR_INVALID_ARG;
            }
            memcpy(resp_buf + got, chunk, take);
            got += take;
            if (nl) found_nl = true;
        }
        close(fd);
        if (!found_nl || got == 0) return BP_ERR_IPC_DISCONNECT;
        if (got < resp_cap) resp_buf[got] = '\0';
        *out_resp_len = got;
        return BP_OK;
    }
}

BpErr bp_host_ipc_request(
    const char    *socket_path,
    const uint8_t *req_bytes,
    size_t         req_len,
    uint8_t       *resp_buf,
    size_t         resp_cap,
    size_t        *out_resp_len
) {
    return bp_mac_ipc_request_ms(socket_path, req_bytes, req_len, resp_buf, resp_cap, out_resp_len, BP_IPC_TIMEOUT_MS);
}

static bool bp_mac_probe_ok(const char *sockC, uint32_t timeout_ms) {
    const char *probe = "{\"v\":1,\"id\":0,\"cmd\":\"status\"}\n";
    const size_t cap = 65536u;
    uint8_t *reply = (uint8_t *)malloc(cap);
    if (!reply) return false;
    size_t replyLen = 0;
    BpErr rc = bp_mac_ipc_request_ms(sockC, (const uint8_t *)probe, strlen(probe), reply, cap, &replyLen, timeout_ms);
    bool ok = false;
    if (rc == BP_OK && replyLen > 0) {
        NSData *data = [NSData dataWithBytesNoCopy:reply length:replyLen freeWhenDone:NO];
        id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        if ([obj isKindOfClass:[NSDictionary class]]) {
            NSDictionary *dict = (NSDictionary *)obj;
            ok = [dict[@"v"] isEqual:@1] && dict[@"ok"] == (__bridge id)kCFBooleanTrue;
        }
    }
    free(reply);
    return ok;
}

BpErr bp_host_ipc_spawn_daemon(const char *exe_path, const char *socket_path) {
    @autoreleasepool {
        char selfExe[PATH_MAX];
        const char *exe = exe_path;
        if (!exe || exe[0] == '\0') {
            if (!bp_mac_canonical_self_exe(selfExe, sizeof(selfExe))) return BP_ERR_IO;
            exe = selfExe;
        }
        NSString *sockStr = bp_mac_resolve_socket_path(socket_path);
        if (!sockStr || sockStr.length == 0) return BP_ERR_INVALID_ARG;

        const char *sockC = sockStr.UTF8String;
        if (bp_mac_probe_ok(sockC, 500u)) return BP_OK;

        const char *a0 = "daemon";
        const char *a1 = "--foreground";
        const char *a2 = "--socket";
        size_t l0 = strlen(a0), l1 = strlen(a1), l2 = strlen(a2), l3 = strlen(sockC);
        char *packed = (char *)malloc(l0 + 1 + l1 + 1 + l2 + 1 + l3 + 1);
        if (!packed) return BP_ERR_INTERNAL;
        size_t off = 0;
        memcpy(packed + off, a0, l0 + 1); off += l0 + 1;
        memcpy(packed + off, a1, l1 + 1); off += l1 + 1;
        memcpy(packed + off, a2, l2 + 1); off += l2 + 1;
        memcpy(packed + off, sockC, l3 + 1); off += l3 + 1;

        int64_t pid = 0;
        BpErr spawnErr = bp_host_spawn_detached(exe, packed, off, &pid);
        free(packed);
        if (spawnErr != BP_OK) return spawnErr;

        uint64_t deadline = bp_mac_monotonic_ns() + (uint64_t)BP_IPC_TIMEOUT_MS * 1000000ULL;
        for (;;) {
            uint64_t now = bp_mac_monotonic_ns();
            if (now >= deadline) break;
            uint32_t rem_ms = (uint32_t)((deadline - now) / 1000000ULL);
            if (rem_ms < 50u) rem_ms = 50u;
            if (rem_ms > 500u) rem_ms = 500u;
            if (bp_mac_probe_ok(sockC, rem_ms)) return BP_OK;
            if (bp_mac_monotonic_ns() >= deadline) break;
            usleep(25000);
        }
        if (pid > 1) {
            BpErr termErr = bp_host_terminate_pid(pid);
            if (termErr != BP_OK) fprintf(stderr, "rastra: failed to reap unready daemon pid %lld: %d\n", (long long)pid, termErr);
        }
        return BP_ERR_IPC_DISCONNECT;
    }
}
