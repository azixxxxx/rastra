#include "bp_mac_internal.h"

#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/ucred.h>
#include <sys/un.h>
#include <unistd.h>

@interface BpIpcClient : NSObject
@property (nonatomic, assign) int fd;
@property (nonatomic, strong) NSMutableData *buf;
@property (nonatomic, strong) dispatch_source_t source;
- (void)closeFD;
@end

@implementation BpIpcClient
- (void)closeFD { @synchronized (self) { if (_fd >= 0) close(_fd); _fd = -1; } }
@end

@interface BpIpcServer : NSObject
@property (nonatomic, assign) int listenFd;
@property (nonatomic, strong) dispatch_source_t acceptSource;
@property (nonatomic, copy) NSString *socketPath;
@property (nonatomic, strong) NSMutableSet<BpIpcClient *> *clients;
- (void)closeListenFD;
@end

@implementation BpIpcServer
- (void)closeListenFD { @synchronized (self) { if (_listenFd >= 0) close(_listenFd); _listenFd = -1; } }
@end

static BpErr bp_mac_ensure_private_dir(const char *dir_path) {
    if (!dir_path || dir_path[0] == '\0') return BP_ERR_INVALID_ARG;
    NSString *nsDir = [NSString stringWithUTF8String:dir_path];
    if (!nsDir) return BP_ERR_INVALID_ARG;

    struct stat st, lst;
    // Allow shared root-owned sticky temp dirs (and root-owned system symlinks like /tmp -> private/tmp).
    if (lstat(dir_path, &lst) == 0 && (!S_ISLNK(lst.st_mode) || lst.st_uid == 0) &&
        stat(dir_path, &st) == 0 && S_ISDIR(st.st_mode) &&
        st.st_uid == 0 && (st.st_mode & S_ISVTX) != 0) return BP_OK;

    NSError *err = nil;
    if (![[NSFileManager defaultManager] createDirectoryAtPath:nsDir
                                   withIntermediateDirectories:YES
                                                    attributes:@{ NSFilePosixPermissions : @(0700) }
                                                         error:&err]) {
        return BP_ERR_IO;
    }
    if (lstat(dir_path, &st) != 0) return bp_mac_errno_to_err(errno);
    if (!S_ISDIR(st.st_mode) || S_ISLNK(st.st_mode) || st.st_uid != geteuid()) return BP_ERR_PERMISSION;
    if (chmod(dir_path, 0700) != 0) return bp_mac_errno_to_err(errno);
    return BP_OK;
}

NSString *bp_mac_default_socket_path(void) {
    uid_t uid = geteuid();
    const char *tmp = getenv("TMPDIR");
    NSString *base = (tmp && tmp[0] != '\0') ? [NSString stringWithUTF8String:tmp] : nil;
    if (!base.length) base = @"/tmp";
    while (base.length > 1 && [base hasSuffix:@"/"]) {
        base = [base substringToIndex:base.length - 1];
    }
    NSString *cand = [NSString stringWithFormat:@"%@/rastra-%u/ctl.sock", base, (unsigned int)uid];
    struct sockaddr_un probe;
    if (strlen(cand.UTF8String) >= sizeof(probe.sun_path)) {
        cand = [NSString stringWithFormat:@"/tmp/rastra-%u/ctl.sock", (unsigned int)uid];
    }
    return cand;
}

NSString *bp_mac_resolve_socket_path(const char *socket_path) {
    if (socket_path && socket_path[0] != '\0') {
        NSString *resolved = [NSString stringWithUTF8String:socket_path];
        return resolved.length ? resolved : nil;
    }
    return bp_mac_default_socket_path();
}

NSString *bp_mac_default_lock_path(void) {
    const char *envHome = getenv("HOME");
    NSString *home = (envHome && envHome[0]) ? [NSString stringWithUTF8String:envHome] : (NSHomeDirectory() ?: @"/tmp");
    return [home stringByAppendingPathComponent:@"Library/Application Support/Rastra/daemon.lock"];
}

BpErr bp_mac_lock_acquire(NSString *socket_path, int *out_fd) {
    if (!out_fd) return BP_ERR_INVALID_ARG;
    *out_fd = -1;
    NSString *lockPath = bp_mac_default_lock_path();
    BpErr dirErr = bp_mac_ensure_private_dir([lockPath stringByDeletingLastPathComponent].UTF8String);
    if (dirErr != BP_OK) return dirErr;

    int fd = open(lockPath.UTF8String, O_CREAT | O_RDWR | O_CLOEXEC | O_NOFOLLOW, 0600);
    if (fd < 0) return bp_mac_errno_to_err(errno);
    (void)fchmod(fd, 0600);

    if (flock(fd, LOCK_EX | LOCK_NB) != 0) {
        int saved = errno;
        close(fd);
        return (saved == EWOULDBLOCK || saved == EAGAIN) ? BP_ERR_IPC_BUSY : bp_mac_errno_to_err(saved);
    }

    char exePath[PATH_MAX];
    if (!bp_mac_canonical_self_exe(exePath, sizeof(exePath))) bp_mac_copy_cstr(exePath, sizeof(exePath), "");
    pid_t pid = getpid();
    NSDictionary *meta = @{
        @"v": @1,
        @"pid": @(pid),
        @"start_us": @(bp_mac_proc_start_time_us(pid)),
        @"exe": [NSString stringWithUTF8String:exePath] ?: @"",
        @"socket": socket_path ?: @"",
    };
    NSData *json = [NSJSONSerialization dataWithJSONObject:meta options:0 error:NULL];
    NSMutableData *payload = json ? [json mutableCopy] : [NSMutableData dataWithBytes:"{}\n" length:3];
    if (json) [payload appendBytes:"\n" length:1];

    if (ftruncate(fd, 0) == 0 && lseek(fd, 0, SEEK_SET) == 0) {
        const uint8_t *p = (const uint8_t *)payload.bytes;
        size_t rem = payload.length;
        while (rem > 0) {
            ssize_t w = write(fd, p, rem);
            if (w <= 0) break;
            p += (size_t)w;
            rem -= (size_t)w;
        }
        (void)fsync(fd);
    }
    *out_fd = fd;
    return BP_OK;
}

void bp_mac_lock_release(int fd) {
    if (fd < 0) return;
    (void)ftruncate(fd, 0);
    (void)flock(fd, LOCK_UN);
    close(fd);
}

static void bp_mac_attach_client_source(BpIpcServer *server, int cfd, BpDaemonState *state) {
    int one = 1;
    if (setsockopt(cfd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof(one)) ||
        fcntl(cfd, F_SETFD, FD_CLOEXEC) || fcntl(cfd, F_SETFL, O_NONBLOCK)) {
        perror("rastra: IPC client setup");
        close(cfd);
        return;
    }

    BpIpcClient *client = [[BpIpcClient alloc] init];
    client.fd = cfd;
    client.buf = [NSMutableData dataWithCapacity:4096];
    dispatch_queue_t queue = dispatch_get_main_queue();
    dispatch_source_t src = dispatch_source_create(DISPATCH_SOURCE_TYPE_READ, (uintptr_t)cfd, 0, queue);
    dispatch_source_t timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, queue);
    client.source = src;
    [server.clients addObject:client];

    __weak BpIpcServer *weakServer = server;
    __weak BpIpcClient *weakClient = client;
    // Absolute per-frame budget. Partial reads never extend it.
    void (^armDeadline)(void) = ^{
        dispatch_source_set_timer(timer, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC),
                                  DISPATCH_TIME_FOREVER, 0);
    };
    dispatch_source_set_event_handler(timer, ^{
        BpIpcClient *c = weakClient;
        dispatch_source_t source = c ? c.source : nil;
        if (source) {
            const char *err = "{\"v\":1,\"id\":0,\"ok\":false,\"error\":{\"code\":\"BP_ERR_IPC_BUSY\",\"msg\":\"request timeout\"}}\n";
            (void)bp_mac_write_all_bounded(c.fd, (const uint8_t *)err, strlen(err), bp_mac_monotonic_ns() + 500ULL * 1000000ULL);
            dispatch_source_cancel(source);
        }
    });
    armDeadline();
    dispatch_resume(timer);
    dispatch_source_set_cancel_handler(src, ^{
        dispatch_source_cancel(timer);
        BpIpcClient *c = weakClient;
        [c closeFD];
        c.source = nil;
        if (c) [weakServer.clients removeObject:c];
    });
    dispatch_source_set_event_handler(src, ^{
        @autoreleasepool {
        BpIpcClient *c = weakClient;
        if (!c || !c.source || dispatch_source_testcancel(c.source)) return;
        uint8_t tmp[4096];
        for (int batch = 0; batch < 16; batch++) {
            ssize_t r = read(cfd, tmp, sizeof(tmp));
            if (r > 0) {
                if (c.buf.length + (NSUInteger)r > BP_IPC_MAX_FRAME_BYTES + 1u) {
                    const char *errLine = "{\"v\":1,\"id\":0,\"ok\":false,\"error\":{\"code\":\"BP_ERR_INVALID_ARG\",\"msg\":\"frame exceeds 1 MiB limit\"}}\n";
                    uint64_t dl = bp_mac_monotonic_ns() + 500ULL * 1000000ULL;
                    (void)bp_mac_write_all_bounded(cfd, (const uint8_t *)errLine, strlen(errLine), dl);
                    dispatch_source_cancel(c.source); return;
                }
                [c.buf appendBytes:tmp length:(NSUInteger)r];
                if (!memchr(tmp, '\n', (size_t)r)) continue;
                for (;;) {
                    const uint8_t *bytes = (const uint8_t *)c.buf.bytes;
                    const uint8_t *nl = (const uint8_t *)memchr(bytes, '\n', c.buf.length);
                    if (!nl) break;
                    NSUInteger lineLen = (NSUInteger)(nl - bytes);
                    NSData *line = [NSData dataWithBytes:bytes length:lineLen];
                    [c.buf replaceBytesInRange:NSMakeRange(0, lineLen + 1) withBytes:NULL length:0];
                    NSData *resp = bp_mac_daemon_handle_request(state, line);
                    NSMutableData *wire = resp ? [resp mutableCopy] : [NSMutableData data];
                    if (wire.length == 0 || ((const uint8_t *)wire.bytes)[wire.length - 1] != '\n') [wire appendBytes:"\n" length:1];
                    uint64_t dl = bp_mac_monotonic_ns() + 500ULL * 1000000ULL;
                    if (!bp_mac_write_all_bounded(cfd, (const uint8_t *)wire.bytes, wire.length, dl)) {
                        dispatch_source_cancel(c.source); return;
                    }
                    armDeadline();
                }
            } else {
                if (r < 0 && errno == EINTR) continue;
                if (r < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) return;
                dispatch_source_cancel(c.source); return;
            }
        }
        }
    });
    dispatch_resume(src);
}

BpIpcServer *bp_mac_ipc_server_start(const char *socket_path, BpDaemonState *state, BpErr *out_err) {
    if (out_err) *out_err = BP_OK;
    NSString *sockStr = bp_mac_resolve_socket_path(socket_path);
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    if (!state || !sockStr || strlen(sockStr.UTF8String) >= sizeof(addr.sun_path)) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    bp_mac_copy_cstr(addr.sun_path, sizeof(addr.sun_path), sockStr.UTF8String);

    BpErr dirErr = bp_mac_ensure_private_dir([sockStr stringByDeletingLastPathComponent].UTF8String);
    if (dirErr != BP_OK) {
        if (out_err) *out_err = dirErr;
        return nil;
    }
    struct stat st;
    if (lstat(addr.sun_path, &st) == 0) {
        if (!S_ISSOCK(st.st_mode)) {
            if (out_err) *out_err = BP_ERR_PERMISSION;
            return nil;
        }
        if (unlink(addr.sun_path) != 0) {
            if (out_err) *out_err = bp_mac_errno_to_err(errno);
            return nil;
        }
    }

    int lfd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (lfd < 0) {
        if (out_err) *out_err = bp_mac_errno_to_err(errno);
        return nil;
    }
    int one = 1;
    (void)setsockopt(lfd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof(one));
    (void)fcntl(lfd, F_SETFD, FD_CLOEXEC);
    (void)fcntl(lfd, F_SETFL, O_NONBLOCK);

    if (bind(lfd, (struct sockaddr *)&addr, (socklen_t)sizeof(addr)) != 0 ||
        chmod(addr.sun_path, 0600) != 0 ||
        listen(lfd, 16) != 0) {
        int saved = errno;
        close(lfd);
        (void)unlink(addr.sun_path);
        if (out_err) *out_err = bp_mac_errno_to_err(saved);
        return nil;
    }

    BpIpcServer *server = [[BpIpcServer alloc] init];
    server.listenFd = lfd;
    server.socketPath = sockStr;
    server.clients = [NSMutableSet set];

    dispatch_source_t acceptSrc = dispatch_source_create(DISPATCH_SOURCE_TYPE_READ, (uintptr_t)lfd, 0, dispatch_get_main_queue());
    server.acceptSource = acceptSrc;
    __weak BpIpcServer *weakServer = server;
    dispatch_source_set_cancel_handler(acceptSrc, ^{ [weakServer closeListenFD]; });
    dispatch_source_set_event_handler(acceptSrc, ^{
        BpIpcServer *srv = weakServer;
        if (!srv) return;
        for (int batch = 0; batch < 32; batch++) {
            int cfd = accept(lfd, NULL, NULL);
            if (cfd < 0) {
                if (errno == EINTR) continue;
                return;
            }
            struct xucred cred;
            socklen_t clen = (socklen_t)sizeof(cred);
            if (getsockopt(cfd, SOL_LOCAL, LOCAL_PEERCRED, &cred, &clen) != 0 ||
                cred.cr_version != XUCRED_VERSION ||
                cred.cr_uid != geteuid()) {
                close(cfd);
                continue;
            }
            if (srv.clients.count >= 32) {
                close(cfd);
                continue;
            }
            bp_mac_attach_client_source(srv, cfd, state);
        }
    });
    dispatch_resume(acceptSrc);
    return server;
}

void bp_mac_ipc_server_stop(BpIpcServer *server) {
    if (!server) return;
    for (BpIpcClient *c in [server.clients copy]) {
        if (c.source) dispatch_source_cancel(c.source);
    }
    if (server.acceptSource) {
        dispatch_source_cancel(server.acceptSource);
        server.acceptSource = nil;
    }
    // Cancel handlers own fd close. Drain the main run loop so stop is synchronous
    // without closing an fd that GCD may still reference.
    uint64_t deadline = bp_mac_monotonic_ns() + 2ULL * NSEC_PER_SEC;
    while ((server.listenFd >= 0 || server.clients.count != 0) && bp_mac_monotonic_ns() < deadline) {
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
    }
    if (server.listenFd >= 0 || server.clients.count != 0) {
        fprintf(stderr, "rastra: IPC cancellation handlers did not drain\n");
        return;
    }
    if (server.socketPath.length > 0) {
        struct stat st;
        if (lstat(server.socketPath.UTF8String, &st) == 0 && S_ISSOCK(st.st_mode)) {
            (void)unlink(server.socketPath.UTF8String);
        }
    }
}
