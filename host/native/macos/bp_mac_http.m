#include "bp_mac_internal.h"
#include <CommonCrypto/CommonDigest.h>
#include <arpa/inet.h>
#include <netinet/in.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

@interface BpDownloadState : NSObject <NSURLSessionDataDelegate>
@property (nonatomic, copy) NSString *templatePath;
@property (nonatomic, copy) NSString *tempPath;
@property (nonatomic, assign) int fd;
@property (nonatomic, assign) FILE *file;
@property (nonatomic, assign) uint64_t received;
@property (nonatomic, assign) uint64_t cap;
@property (nonatomic, strong) dispatch_semaphore_t done;
@property (nonatomic, assign) CC_SHA256_CTX shaStorage;
@property (nonatomic, assign) BpErr error;
- (void)initChecksum;
- (void)checksum:(uint8_t *)digest;
- (void)finish;
@end

@implementation BpDownloadState
- (instancetype)init {
    if ((self = [super init])) { _fd = -1; _done = dispatch_semaphore_create(0); }
    return self;
}
- (void)initChecksum { CC_SHA256_Init(&_shaStorage); }
- (void)checksum:(uint8_t *)digest {
    CC_SHA256_CTX context = self.shaStorage;
    CC_SHA256_Final(digest, &context);
}
- (void)finish {
    if (self.file) { if (fclose(self.file) != 0) self.error = BP_ERR_IO; self.file = NULL; }
    else if (self.fd >= 0 && close(self.fd) != 0) self.error = BP_ERR_IO;
    self.fd = -1;
    dispatch_semaphore_signal(self.done);
}
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task willPerformHTTPRedirection:(NSHTTPURLResponse *)response
 newRequest:(NSURLRequest *)request completionHandler:(void (^)(NSURLRequest *))completionHandler {
    (void)session; (void)task; (void)response; (void)request;
    completionHandler(nil);
}
- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)dataTask didReceiveResponse:(NSURLResponse *)response
 completionHandler:(void (^)(NSURLSessionResponseDisposition))completionHandler {
    (void)session; (void)dataTask;
    NSHTTPURLResponse *http = [response isKindOfClass:[NSHTTPURLResponse class]] ? (NSHTTPURLResponse *)response : nil;
    if (!http || http.statusCode != 200) { self.error = BP_ERR_IO; completionHandler(NSURLSessionResponseCancel); return; }
    if (response.expectedContentLength > 0 && (uint64_t)response.expectedContentLength > self.cap) {
        self.error = BP_ERR_TOO_LARGE; completionHandler(NSURLSessionResponseCancel); return;
    }
    NSString *template = [self.templatePath stringByAppendingString:@".XXXXXX"];
    char *path = strdup(template.fileSystemRepresentation);
    if (!path) { self.error = BP_ERR_INTERNAL; completionHandler(NSURLSessionResponseCancel); return; }
    self.fd = mkstemp(path);
    if (self.fd < 0) { free(path); self.error = BP_ERR_IO; completionHandler(NSURLSessionResponseCancel); return; }
    self.tempPath = [NSString stringWithUTF8String:path];
    free(path);
    self.file = fdopen(self.fd, "wb");
    if (!self.file) { self.error = BP_ERR_IO; completionHandler(NSURLSessionResponseCancel); return; }
    completionHandler(NSURLSessionResponseAllow);
}
- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task didReceiveData:(NSData *)data {
    (void)session;
    if (self.error != BP_OK) return;
    if (!self.file) { self.error = BP_ERR_IO; [task cancel]; return; }
    if (data.length > self.cap - self.received) { self.error = BP_ERR_TOO_LARGE; [task cancel]; return; }
    if (fwrite(data.bytes, 1u, data.length, self.file) != data.length) { self.error = BP_ERR_IO; [task cancel]; return; }
    self.received += data.length;
    CC_SHA256_CTX context = self.shaStorage;
    CC_SHA256_Update(&context, data.bytes, data.length);
    self.shaStorage = context;
}
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task didCompleteWithError:(NSError *)error {
    (void)session; (void)task;
    if (error && self.error == BP_OK) {
        if ([error.domain isEqualToString:NSURLErrorDomain] && error.code == NSURLErrorCancelled) self.error = BP_ERR_CANCELLED;
        else if ([error.domain isEqualToString:NSURLErrorDomain] && error.code == NSURLErrorTimedOut) self.error = BP_ERR_TIMEOUT;
        else self.error = BP_ERR_IO;
    }
    [self finish];
}
@end

static bool bp_http_host_is_unspecified(NSString *host) {
    NSString *literal = host.length >= 2 && [host hasPrefix:@"["] && [host hasSuffix:@"]"]
        ? [host substringWithRange:NSMakeRange(1, host.length - 2u)] : host;
    const char *text = literal.UTF8String;
    struct in_addr ipv4;
    struct in6_addr ipv6;
    if (inet_pton(AF_INET, text, &ipv4) == 1) return ipv4.s_addr == htonl(INADDR_ANY);
    if (inet_pton(AF_INET6, text, &ipv6) == 1) {
        return IN6_IS_ADDR_UNSPECIFIED(&ipv6) || IN6_IS_ADDR_V4MAPPED(&ipv6);
    }
    return NO;
}

BpErr bp_host_http_download(
    const char *url, const char *dest_path, uint64_t max_bytes, uint32_t timeout_ms,
    const uint8_t *expected_sha256, uint8_t out_sha256[32], uint64_t *out_downloaded
) {
    if (out_downloaded) *out_downloaded = 0;
    if (out_sha256) memset(out_sha256, 0, 32u);
    if (!url || !dest_path || dest_path[0] == '\0' || !out_sha256 || max_bytes == 0
        || max_bytes > BP_HOST_MAX_DOWNLOAD_BYTES) return BP_ERR_INVALID_ARG;
    uint32_t timeout = timeout_ms ? timeout_ms : 120000u;
    @autoreleasepool {
        NSURL *remote = [NSURL URLWithString:[NSString stringWithUTF8String:url]];
        if (!remote || ![remote.scheme.lowercaseString isEqualToString:@"https"] || !remote.host.length
            || remote.user.length > 0 || remote.password.length > 0
            || bp_http_host_is_unspecified(remote.host)) return BP_ERR_INVALID_ARG;
        NSURL *destination = [NSURL fileURLWithPath:[NSString stringWithUTF8String:dest_path]];
        NSError *error = nil;
        if (![[NSFileManager defaultManager] createDirectoryAtPath:destination.URLByDeletingLastPathComponent.path
            withIntermediateDirectories:YES attributes:@{ NSFilePosixPermissions: @0700 } error:&error]) return BP_ERR_IO;
        BpDownloadState *state = [[BpDownloadState alloc] init];
        state.templatePath = destination.path;
        state.cap = max_bytes;
        [state initChecksum];
        NSURLSessionConfiguration *config = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        config.TLSMinimumSupportedProtocolVersion = tls_protocol_version_TLSv13;
        config.timeoutIntervalForRequest = (double)timeout / 1000.0;
        config.timeoutIntervalForResource = (double)timeout / 1000.0;
        config.requestCachePolicy = NSURLRequestReloadIgnoringLocalCacheData;
        config.HTTPShouldSetCookies = NO;
        config.HTTPCookieStorage = nil;
        config.URLCredentialStorage = nil;
        NSOperationQueue *queue = [[NSOperationQueue alloc] init];
        queue.qualityOfService = NSQualityOfServiceUtility;
        NSURLSession *session = [NSURLSession sessionWithConfiguration:config delegate:state delegateQueue:queue];
        NSURLSessionDataTask *task = [session dataTaskWithURL:remote];
        [task resume];
        BpErr result = BP_OK;
        if (dispatch_semaphore_wait(state.done, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(uint64_t)timeout * NSEC_PER_MSEC)) != 0) {
            [task cancel];
            [session finishTasksAndInvalidate];
            if (dispatch_semaphore_wait(state.done, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) != 0) {
                fprintf(stderr, "bloodpaper: download cancellation did not finish\n");
            }
            result = BP_ERR_TIMEOUT;
        }
        [session finishTasksAndInvalidate];
        if (result == BP_OK) result = state.error;
        if (result == BP_OK && !state.tempPath.length) result = BP_ERR_IO;
        if (result == BP_OK) {
            uint8_t digest[CC_SHA256_DIGEST_LENGTH];
            [state checksum:digest];
            if (expected_sha256 && memcmp(expected_sha256, digest, sizeof(digest)) != 0) result = BP_ERR_INTEGRITY;
        }
        if (result == BP_OK && rename(state.tempPath.fileSystemRepresentation, dest_path) != 0) result = BP_ERR_IO;
        if (result != BP_OK) {
            if (state.tempPath.length && unlink(state.tempPath.fileSystemRepresentation) != 0 && errno != ENOENT) {
                fprintf(stderr, "bloodpaper: failed to remove partial download\n");
            }
            return result;
        }
        uint8_t digest[CC_SHA256_DIGEST_LENGTH];
        [state checksum:digest];
        memcpy(out_sha256, digest, sizeof(digest));
        if (out_downloaded) *out_downloaded = state.received;
        return BP_OK;
    }
}
