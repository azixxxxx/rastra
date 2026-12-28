#include "bp_mac_internal.h"
#include "bp_mac_http_policy.h"
#include "../windows/bp_win_http_policy.h"
#include <CommonCrypto/CommonDigest.h>
#include <fcntl.h>
#include <errno.h>
#include <math.h>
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
@property (nonatomic, assign) BOOL finished;
@property (nonatomic, assign) uint16_t httpStatus;
@property (nonatomic, assign) uint32_t retryAfter;
@property (nonatomic, assign) uint32_t redirectHops;
@property (nonatomic, copy) NSString *currentHost;
- (void)initChecksum;
- (void)checksum:(uint8_t *)digest;
- (void)finish;
- (void)abort:(BpErr)error;
@end

@implementation BpDownloadState
- (instancetype)init { if ((self = [super init])) { _fd = -1; _done = dispatch_semaphore_create(0); } return self; }
- (void)initChecksum { CC_SHA256_Init(&_shaStorage); }
- (void)checksum:(uint8_t *)digest { CC_SHA256_CTX context = self.shaStorage; CC_SHA256_Final(digest, &context); }
- (void)finish {
    @synchronized (self) {
        if (_finished) return;
        _finished = YES;
        if (_file) { if (fclose(_file) != 0) _error = BP_ERR_IO; _file = NULL; }
        else if (_fd >= 0 && close(_fd) != 0) _error = BP_ERR_IO;
        _fd = -1;
    }
    dispatch_semaphore_signal(self.done);
}
- (void)abort:(BpErr)error { @synchronized (self) { if (!_finished && _error == BP_OK) _error = error; } [self finish]; }
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task willPerformHTTPRedirection:(NSHTTPURLResponse *)response
 newRequest:(NSURLRequest *)request completionHandler:(void (^)(NSURLRequest *))completionHandler {
    (void)session; (void)task;
    uint16_t status = (uint16_t)response.statusCode;
    NSMutableURLRequest *nextReq = nil;
    @synchronized (self) {
        _httpStatus = status;
        NSString *retry = [response valueForHTTPHeaderField:@"Retry-After"];
        _retryAfter = retry ? bp_http_parse_retry_after(retry.UTF8String) : 0u;
        BOOL isRedir = (status == 301 || status == 302 || status == 303 || status == 307 || status == 308);
        NSURL *nextUrl = request.URL;
        NSURLComponents *nextComp = nil;
        if (!_finished && isRedir && _redirectHops < BP_HTTP_MAX_HF_REDIRECTS
            && nextUrl.absoluteString.length > 0 && bp_mac_http_url_valid(nextUrl.absoluteString, &nextComp)) {
            const char *fromHost = response.URL.host.UTF8String ?: _currentHost.UTF8String;
            if (bp_http_hf_redirect_allowed(fromHost, nextComp.scheme.UTF8String, nextComp.host.UTF8String)
                && bp_mac_http_dns_safe(nextComp.host) == BP_OK) {
                _redirectHops += 1u;
                _currentHost = nextComp.host;
                nextReq = [NSMutableURLRequest requestWithURL:nextComp.URL];
                nextReq.HTTPMethod = @"GET";
                nextReq.HTTPShouldHandleCookies = NO;
                NSDictionary<NSString *, NSString *> *hdrs = request.allHTTPHeaderFields;
                for (NSString *k in hdrs) {
                    if (!bp_http_header_strip_on_redirect(k.UTF8String) && !bp_http_equal_ci(k.UTF8String, "Host")) {
                        [nextReq setValue:hdrs[k] forHTTPHeaderField:k];
                    }
                }
            }
        }
    }
    if (nextReq) { completionHandler(nextReq); return; }
    [self abort:bp_http_status_error(status)];
    completionHandler(nil);
}
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
 didReceiveChallenge:(NSURLAuthenticationChallenge *)challenge completionHandler:(void (^)(NSURLSessionAuthChallengeDisposition, NSURLCredential *))handler {
    (void)session; (void)task;
    if ([challenge.protectionSpace.authenticationMethod isEqualToString:NSURLAuthenticationMethodServerTrust]) {
        handler(NSURLSessionAuthChallengePerformDefaultHandling, nil);
    } else handler(NSURLSessionAuthChallengeCancelAuthenticationChallenge, nil);
}
- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task didReceiveResponse:(NSURLResponse *)response
 completionHandler:(void (^)(NSURLSessionResponseDisposition))completionHandler {
    (void)session; (void)task;
    @synchronized (self) {
        if (_finished) { completionHandler(NSURLSessionResponseCancel); return; }
        NSHTTPURLResponse *http = [response isKindOfClass:[NSHTTPURLResponse class]] ? (NSHTTPURLResponse *)response : nil;
        if (!http) { _error = BP_ERR_IO; completionHandler(NSURLSessionResponseCancel); return; }
        _httpStatus = (uint16_t)http.statusCode;
        NSString *retry = [http valueForHTTPHeaderField:@"Retry-After"];
        _retryAfter = retry ? bp_http_parse_retry_after(retry.UTF8String) : 0u;
        _error = bp_http_status_error(_httpStatus);
        if (_error != BP_OK || (response.expectedContentLength > 0 && (uint64_t)response.expectedContentLength > _cap)) {
            if (_error == BP_OK) _error = BP_ERR_TOO_LARGE;
            completionHandler(NSURLSessionResponseCancel); return;
        }
        NSString *template = [self.templatePath stringByAppendingString:@".XXXXXX"];
        char *path = strdup(template.fileSystemRepresentation);
        if (!path) { _error = BP_ERR_INTERNAL; completionHandler(NSURLSessionResponseCancel); return; }
        _fd = mkostemp(path, O_CLOEXEC);
        if (_fd < 0) { free(path); _error = BP_ERR_IO; completionHandler(NSURLSessionResponseCancel); return; }
        self.tempPath = [NSString stringWithUTF8String:path];
        free(path);
        self.file = fdopen(self.fd, "wb");
        if (!self.file) { _error = BP_ERR_IO; completionHandler(NSURLSessionResponseCancel); return; }
        completionHandler(NSURLSessionResponseAllow);
    }
}
- (void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task didReceiveData:(NSData *)data {
    (void)session;
    @synchronized (self) {
        if (_finished || _error != BP_OK) return;
        if (!_file) { _error = BP_ERR_IO; [task cancel]; return; }
        if (data.length > _cap - _received) { _error = BP_ERR_TOO_LARGE; [task cancel]; return; }
        if (fwrite(data.bytes, 1u, data.length, _file) != data.length) { _error = BP_ERR_IO; [task cancel]; return; }
        _received += data.length;
        CC_SHA256_CTX context = _shaStorage;
        const uint8_t *bytes = (const uint8_t *)data.bytes;
        size_t rem = data.length;
        while (rem > 0) {
            CC_LONG chunk = rem > UINT32_MAX ? UINT32_MAX : (CC_LONG)rem;
            CC_SHA256_Update(&context, bytes, chunk);
            bytes += chunk;
            rem -= chunk;
        }
        _shaStorage = context;
    }
}
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
 didFinishCollectingMetrics:(NSURLSessionTaskMetrics *)metrics {
    (void)session;
    for (NSURLSessionTaskTransactionMetrics *tx in metrics.transactionMetrics) {
        NSString *addr = tx.remoteAddress;
        if (addr.length > 0 && bp_mac_http_ip_forbidden(addr)) {
            @synchronized (self) {
                if (!_finished) _error = BP_ERR_INVALID_ARG;
            }
            [task cancel];
            return;
        }
    }
}
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task didCompleteWithError:(NSError *)error {
    (void)session; (void)task;
    @synchronized (self) {
        if (!_finished && error && _error == BP_OK) {
            if ([error.domain isEqualToString:NSURLErrorDomain] && error.code == NSURLErrorCancelled) _error = BP_ERR_CANCELLED;
            else if ([error.domain isEqualToString:NSURLErrorDomain] && error.code == NSURLErrorTimedOut) _error = BP_ERR_TIMEOUT;
            else _error = BP_ERR_IO;
        }
    }
    [self finish];
}
@end

static const char bp_hex[] = "0123456789abcdef";

int32_t bp_host_http_download_ex(const char *url, const char *dest_path, uint64_t max_bytes,
    uint32_t timeout_ms, const char *expected_sha256, const BpHttpHeader *headers,
    uint32_t header_count, BpHttpResult *out_result) {
    if (out_result) memset(out_result, 0, sizeof(*out_result));
    if (!out_result) return BP_ERR_INVALID_ARG;
    out_result->err_code = BP_ERR_INVALID_ARG;
    uint8_t expected[32];
    bool has_expected = expected_sha256 != NULL;
    if (has_expected && !bp_http_sha256_hex(expected_sha256, expected)) return BP_ERR_INVALID_ARG;
    if (!bp_mac_http_utf8(url) || !bp_mac_http_utf8(dest_path) || !dest_path[0]
        || max_bytes == 0 || max_bytes > BP_HOST_MAX_DOWNLOAD_BYTES
        || !bp_http_headers_valid(headers, header_count)) return BP_ERR_INVALID_ARG;
    uint32_t timeout = timeout_ms ? timeout_ms : 120000u;
    @autoreleasepool {
        NSString *urlString = [NSString stringWithUTF8String:url];
        NSURLComponents *components = nil;
        if (!bp_mac_http_url_valid(urlString, &components)) return BP_ERR_INVALID_ARG;
        if (bp_http_has_api_key(headers, header_count) &&
            !bp_http_api_key_pinned(components.scheme.UTF8String, components.host.UTF8String)) return BP_ERR_INVALID_ARG;
        BpErr dnsErr = bp_mac_http_dns_safe(components.host);
        if (dnsErr != BP_OK) {
            out_result->err_code = dnsErr;
            return dnsErr;
        }
        NSURL *remote = components.URL;
        NSURL *destination = [NSURL fileURLWithPath:[NSString stringWithUTF8String:dest_path]];
        NSError *error = nil;
        if (![[NSFileManager defaultManager] createDirectoryAtPath:destination.URLByDeletingLastPathComponent.path
            withIntermediateDirectories:YES attributes:@{ NSFilePosixPermissions: @0700 } error:&error]) {
            out_result->err_code = BP_ERR_IO;
            return BP_ERR_IO;
        }
        BpDownloadState *state = [[BpDownloadState alloc] init];
        state.templatePath = destination.path;
        state.currentHost = components.host;
        state.cap = max_bytes;
        [state initChecksum];
        NSURLSessionConfiguration *config = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        config.TLSMinimumSupportedProtocolVersion = tls_protocol_version_TLSv13;
        config.timeoutIntervalForRequest = (double)timeout / 1000.0;
        config.timeoutIntervalForResource = (double)timeout / 1000.0;
        config.requestCachePolicy = NSURLRequestReloadIgnoringLocalCacheData;
        config.HTTPShouldSetCookies = NO;
        config.HTTPCookieStorage = nil;
        config.URLCache = nil;
        config.URLCredentialStorage = nil;
        config.connectionProxyDictionary = @{};
        NSOperationQueue *queue = [[NSOperationQueue alloc] init];
        queue.maxConcurrentOperationCount = 1;
        queue.qualityOfService = NSQualityOfServiceUtility;
        NSURLSession *session = [NSURLSession sessionWithConfiguration:config delegate:state delegateQueue:queue];
        NSMutableURLRequest *request = [NSMutableURLRequest requestWithURL:remote];
        request.HTTPShouldHandleCookies = NO;
        for (uint32_t i = 0; i < header_count; i++) {
            NSString *val = [NSString stringWithUTF8String:headers[i].value];
            NSString *name = [NSString stringWithUTF8String:headers[i].name];
            [request setValue:val forHTTPHeaderField:name];
        }
        NSURLSessionDataTask *task = [session dataTaskWithRequest:request];
        [task resume];
        BpErr result = BP_OK;
        if (dispatch_semaphore_wait(state.done, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(uint64_t)timeout * NSEC_PER_MSEC)) != 0) {
            [state abort:BP_ERR_TIMEOUT];
            result = BP_ERR_TIMEOUT;
        }
        [session invalidateAndCancel];
        uint16_t http_status = 0;
        uint32_t retry_after = 0;
        uint64_t received = 0;
        NSString *temp_path = nil;
        uint8_t digest[CC_SHA256_DIGEST_LENGTH] = {0};
        @synchronized (state) {
            if (result == BP_OK) result = state.error;
            http_status = state.httpStatus;
            retry_after = state.retryAfter;
            received = state.received;
            temp_path = state.tempPath;
            if (result == BP_OK) [state checksum:digest];
        }
        out_result->http_status = http_status;
        out_result->retry_after_sec = retry_after;
        if (result == BP_OK && !temp_path.length) result = BP_ERR_IO;
        if (result == BP_OK && has_expected && memcmp(expected, digest, sizeof(digest)) != 0) result = BP_ERR_INTEGRITY;
        if (result == BP_OK && rename(temp_path.fileSystemRepresentation, dest_path) != 0) result = BP_ERR_IO;
        if (result != BP_OK) {
            if (temp_path.length && unlink(temp_path.fileSystemRepresentation) != 0 && errno != ENOENT) {
                fprintf(stderr, "rastra: failed to remove partial download\n");
            }
            out_result->err_code = result;
            return result;
        }
        for (uint32_t i = 0; i < 32u; i++) {
            out_result->sha256_hex[i * 2u] = bp_hex[digest[i] >> 4];
            out_result->sha256_hex[i * 2u + 1u] = bp_hex[digest[i] & 15u];
        }
        out_result->bytes_written = received;
        out_result->err_code = BP_OK;
        return BP_OK;
    }
}

BpErr bp_host_http_download(const char *url, const char *dest_path, uint64_t max_bytes,
    uint32_t timeout_ms, const uint8_t *expected_sha256, uint8_t out_sha256[32], uint64_t *out_downloaded) {
    if (out_downloaded) *out_downloaded = 0;
    if (out_sha256) memset(out_sha256, 0, 32u);
    if (!out_sha256) return BP_ERR_INVALID_ARG;
    char hex[65];
    const char *expected = NULL;
    if (expected_sha256) {
        for (uint32_t i = 0; i < 32u; i++) {
            hex[i * 2u] = bp_hex[expected_sha256[i] >> 4];
            hex[i * 2u + 1u] = bp_hex[expected_sha256[i] & 15u];
        }
        hex[64] = 0;
        expected = hex;
    }
    BpHttpResult result = {0};
    BpErr err = bp_host_http_download_ex(url, dest_path, max_bytes, timeout_ms, expected, NULL, 0, &result);
    if (err == BP_OK) {
        uint8_t digest[32];
        if (!bp_http_sha256_hex(result.sha256_hex, digest)) return BP_ERR_INTERNAL;
        memcpy(out_sha256, digest, 32u);
        if (out_downloaded) *out_downloaded = result.bytes_written;
    } else if (result.http_status && result.http_status != 200u) {
        return BP_ERR_IO; // Preserve the legacy non-200 mapping exactly.
    }
    return err;
}
