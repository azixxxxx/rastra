#include "bp_mac_internal.h"
#include <CommonCrypto/CommonDigest.h>
#include <arpa/inet.h>
#include <fcntl.h>
#include <netinet/in.h>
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
- (void)abort:(BpErr)error { @synchronized (self) { if (_error == BP_OK) _error = error; } [self finish]; }
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task willPerformHTTPRedirection:(NSHTTPURLResponse *)response
 newRequest:(NSURLRequest *)request completionHandler:(void (^)(NSURLRequest *))completionHandler {
    (void)session; (void)task; (void)response; (void)request;
    [self abort:BP_ERR_IO];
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
        if (!http || http.statusCode != 200) { _error = BP_ERR_IO; completionHandler(NSURLSessionResponseCancel); return; }
        if (response.expectedContentLength > 0 && (uint64_t)response.expectedContentLength > _cap) {
            _error = BP_ERR_TOO_LARGE; completionHandler(NSURLSessionResponseCancel); return;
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
        CC_SHA256_Update(&context, data.bytes, (CC_LONG)data.length);
        _shaStorage = context;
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

static bool bp_http_utf8(const char *text) {
    if (!text) return false;
    @autoreleasepool {
        size_t length = strlen(text);
        NSString *value = [[NSString alloc] initWithBytes:text length:length encoding:NSUTF8StringEncoding];
        return value != nil && value.UTF8String != nil;
    }
}

static bool bp_http_host_text_valid(NSString *host) {
    if (host.length == 0) return false;
    for (NSUInteger i = 0; i < host.length; i++) {
        unichar c = [host characterAtIndex:i];
        if (c == 0 || c == '@' || c == ' ' || c == '/' || c == '\\' || c == '?' || c == '#'
            || c < 0x20 || c == 0x7f) return false;
    }
    return true;
}

static bool bp_http_obvious_alternate(const char *text) {
    if (strlen(text) > 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X')) {
        bool hex = true;
        for (const char *p = text + 2; *p; p++) {
            if (!((*p >= '0' && *p <= '9') || (*p >= 'a' && *p <= 'f') || (*p >= 'A' && *p <= 'F'))) { hex = false; break; }
        }
        if (hex) return true;
    }
    bool numeric = true;
    for (const unsigned char *p = (const unsigned char *)text; *p; p++) {
        if ((*p < '0' || *p > '9') && *p != '.') { numeric = false; break; }
    }
    if (!numeric) return false;
    const char *part = text;
    for (;;) {
        const char *dot = strchr(part, '.');
        size_t length = dot ? (size_t)(dot - part) : strlen(part);
        if (length > 1 && part[0] == '0') return true;
        if (!dot) break;
        part = dot + 1;
    }
    return false;
}

static bool bp_http_numeric_alternate(const char *text) {
    struct in_addr address;
    if (inet_aton(text, &address) == 1) return true;
    for (const unsigned char *p = (const unsigned char *)text; *p; p++) {
        if ((*p < '0' || *p > '9') && *p != '.') return false;
    }
    return true;
}

// Literal IP filtering only. DNS resolution and host allowlisting stay in bp-catalog.
static bool bp_http_host_forbidden(NSString *host) {
    NSString *lower = host.lowercaseString;
    while (lower.length && [lower hasSuffix:@"."]) lower = [lower substringToIndex:lower.length - 1u];
    if (lower.length == 0) return true;
    if ([lower isEqualToString:@"localhost"] || [lower hasSuffix:@".localhost"]) return true;
    if ([lower containsString:@"%"]) return true;
    NSString *literal = lower.length >= 2 && [lower hasPrefix:@"["] && [lower hasSuffix:@"]"]
        ? [lower substringWithRange:NSMakeRange(1, lower.length - 2u)] : lower;
    const char *text = literal.UTF8String;
    if (bp_http_obvious_alternate(text)) return true;
    struct in_addr ipv4;
    struct in6_addr ipv6;
    if (inet_pton(AF_INET, text, &ipv4) == 1) {
        uint32_t value = ntohl(ipv4.s_addr);
        uint32_t first = value >> 24;
        if (first == 0 || first == 10 || first == 127 || first >= 224) return true;
        if ((value & 0xffc00000u) == 0x64400000u || (value & 0xffff0000u) == 0xa9fe0000u) return true;
        if ((value & 0xfff00000u) == 0xac100000u || (value & 0xffff0000u) == 0xc0a80000u) return true;
        if ((value & 0xffffff00u) == 0xc0000000u || (value & 0xffffff00u) == 0xc0000200u) return true;
        if ((value & 0xffffff00u) == 0xc0586300u || (value & 0xfffe0000u) == 0xc6120000u) return true;
        if ((value & 0xffffff00u) == 0xc6336400u || (value & 0xffffff00u) == 0xcb007100u) return true;
        return false;
    }
    if (inet_pton(AF_INET6, text, &ipv6) == 1) {
        uint16_t firstWord = ((uint16_t)ipv6.s6_addr[0] << 8) | ipv6.s6_addr[1];
        if (IN6_IS_ADDR_UNSPECIFIED(&ipv6) || IN6_IS_ADDR_LOOPBACK(&ipv6)) return true;
        if (IN6_IS_ADDR_V4MAPPED(&ipv6) || IN6_IS_ADDR_V4COMPAT(&ipv6)) return true;
        if ((ipv6.s6_addr[0] & 0xfe) == 0xfc || ipv6.s6_addr[0] == 0xff) return true;
        if ((firstWord & 0xffc0u) == 0xfe80u || (firstWord & 0xffc0u) == 0xfec0u) return true;
        if (firstWord == 0x2001u && ipv6.s6_addr[2] == 0x0du && ipv6.s6_addr[3] == 0xb8u) return true;
        return false;
    }
    return bp_http_numeric_alternate(text);
}

BpErr bp_host_http_download(
    const char *url, const char *dest_path, uint64_t max_bytes, uint32_t timeout_ms,
    const uint8_t *expected_sha256, uint8_t out_sha256[32], uint64_t *out_downloaded
) {
    if (out_downloaded) *out_downloaded = 0;
    if (out_sha256) memset(out_sha256, 0, 32u);
    if (!bp_http_utf8(url) || !bp_http_utf8(dest_path) || !dest_path[0] || !out_sha256
        || max_bytes == 0 || max_bytes > BP_HOST_MAX_DOWNLOAD_BYTES) return BP_ERR_INVALID_ARG;
    uint32_t timeout = timeout_ms ? timeout_ms : 120000u;
    @autoreleasepool {
        NSString *urlString = [NSString stringWithUTF8String:url];
        NSURLComponents *components = [NSURLComponents componentsWithString:urlString];
        if (!components || ![components.scheme.lowercaseString isEqualToString:@"https"] || !components.host.length
            || !bp_http_host_text_valid(components.host)
            || components.user != nil || components.password != nil
            || components.percentEncodedUser.length || components.percentEncodedPassword.length
            || bp_http_host_forbidden(components.host)) return BP_ERR_INVALID_ARG;
        NSRange schemeEnd = [urlString rangeOfString:@"://"];
        if (schemeEnd.location != NSNotFound) {
            NSUInteger authorityStart = NSMaxRange(schemeEnd);
            NSCharacterSet *separators = [NSCharacterSet characterSetWithCharactersInString:@"/?#"];
            NSUInteger authorityEnd = [urlString rangeOfCharacterFromSet:separators options:0 range:NSMakeRange(authorityStart, urlString.length - authorityStart)].location;
            if (authorityEnd == NSNotFound) authorityEnd = urlString.length;
            if ([[urlString substringWithRange:NSMakeRange(authorityStart, authorityEnd - authorityStart)] containsString:@"@"]) return BP_ERR_INVALID_ARG;
        }
        NSURL *remote = components.URL;
        if (!remote) return BP_ERR_INVALID_ARG;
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
        config.URLCache = nil;
        config.URLCredentialStorage = nil;
        NSOperationQueue *queue = [[NSOperationQueue alloc] init];
        queue.maxConcurrentOperationCount = 1;
        queue.qualityOfService = NSQualityOfServiceUtility;
        NSURLSession *session = [NSURLSession sessionWithConfiguration:config delegate:state delegateQueue:queue];
        NSURLSessionDataTask *task = [session dataTaskWithURL:remote];
        [task resume];
        BpErr result = BP_OK;
        if (dispatch_semaphore_wait(state.done, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(uint64_t)timeout * NSEC_PER_MSEC)) != 0) {
            [state abort:BP_ERR_TIMEOUT];
            result = BP_ERR_TIMEOUT;
        }
        // Invalidation releases the session/delegate cycle on both success and failure.
        [session invalidateAndCancel];
        if (result == BP_OK) result = state.error;
        if (result == BP_OK && !state.tempPath.length) result = BP_ERR_IO;
        if (result == BP_OK) {
            uint8_t digest[CC_SHA256_DIGEST_LENGTH];
            [state checksum:digest];
            if (expected_sha256 && memcmp(expected_sha256, digest, sizeof(digest)) != 0) result = BP_ERR_INTEGRITY;
        }
        if (result == BP_OK && rename(state.tempPath.fileSystemRepresentation, dest_path) != 0) result = BP_ERR_IO;
        if (result != BP_OK) {
            @synchronized (state) {
                if (state.tempPath.length && unlink(state.tempPath.fileSystemRepresentation) != 0 && errno != ENOENT) {
                    fprintf(stderr, "bloodpaper: failed to remove partial download\n");
                }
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
