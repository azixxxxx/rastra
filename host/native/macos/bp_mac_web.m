#include "bp_mac_internal.h"
#import "bp_mac_webkit_private.h"

#include <limits.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static _Atomic uint32_t g_bp_web_active = 0;


static NSString *bp_web_escape(NSString *s) {
    NSMutableString *out = [NSMutableString stringWithCapacity:s.length + 8u];
    for (NSUInteger i = 0; i < s.length; i++) {
        unichar c = [s characterAtIndex:i];
        switch (c) {
            case '\\': [out appendString:@"\\\\"]; break;
            case '\'': [out appendString:@"\\'"]; break;
            case '"': [out appendString:@"\\\""]; break;
            case '\n': [out appendString:@"\\n"]; break;
            case '\r': [out appendString:@"\\r"]; break;
            case '\t': [out appendString:@"\\t"]; break;
            case '<': [out appendString:@"\\u003c"]; break;
            case '>': [out appendString:@"\\u003e"]; break;
            case '&': [out appendString:@"\\u0026"]; break;
            case 0x2028: [out appendString:@"\\u2028"]; break;
            case 0x2029: [out appendString:@"\\u2029"]; break;
            default:
                if (c < 0x20) [out appendFormat:@"\\u%04x", (unsigned)c];
                else [out appendFormat:@"%C", c];
                break;
        }
    }
    return out;
}

static bool bp_web_props_ok(NSString *props) {
    return props && [props lengthOfBytesUsingEncoding:NSUTF8StringEncoding] <= 65536u;
}

static NSString *bp_web_props_script(NSString *props) {
    if (!props.length) props = @"{}";
    NSData *bytes = [props dataUsingEncoding:NSUTF8StringEncoding];
    id obj = bytes ? [NSJSONSerialization JSONObjectWithData:bytes options:0 error:NULL] : nil;
    if (![obj isKindOfClass:[NSDictionary class]]) obj = @{};
    NSData *safeData = [NSJSONSerialization dataWithJSONObject:obj options:0 error:NULL];
    NSString *safe = safeData ? [[NSString alloc] initWithData:safeData encoding:NSUTF8StringEncoding] : @"{}";
    return [NSString stringWithFormat:
        @"(function(){try{var p=JSON.parse('%@');"
        "window.__BP_PROPS__=p;window.__RASTRA_PROPS__=p;window.__BLOODPAPER_PROPS__=p;window.__bpProps=p;"
        "var l=window.wallpaperPropertyListener;"
        "if(l&&typeof l.applyUserProperties==='function')l.applyUserProperties(p);"
        "}catch(_){}})();",
        bp_web_escape(safe)];
}

static NSString *bp_web_pause_script(bool paused) {
    NSString *flag = paused ? @"true" : @"false";
    return [NSString stringWithFormat:
        @"(function(){window.__BP_PAUSED__=%@;window.__RASTRA_PAUSED__=%@;window.__BLOODPAPER_PAUSED__=%@;"
        "var l=window.wallpaperPropertyListener;"
        "if(l&&typeof l.setPaused==='function')l.setPaused(%@);})();",
        flag, flag, flag, flag];
}

static NSInteger bp_web_eff_port(NSURL *url) {
    if (url.port) return url.port.integerValue;
    return [url.scheme caseInsensitiveCompare:@"https"] == NSOrderedSame ? 443 : 80;
}

@interface BpWebNavigation : NSObject <WKNavigationDelegate, WKUIDelegate>
@property (nonatomic, copy) NSString *canonicalRoot;
@property (nonatomic, copy) NSString *initialScheme;
@property (nonatomic, copy) NSString *initialHost;
@property (nonatomic, assign) NSInteger initialPort;
@property (nonatomic, assign) BOOL localPage;
@end
@implementation BpWebNavigation
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action
 preferences:(WKWebpagePreferences *)preferences decisionHandler:(void (^)(WKNavigationActionPolicy, WKWebpagePreferences *))handler {
    (void)web; (void)preferences;
    NSURL *url = action.request.URL;
    if (!url) { handler(WKNavigationActionPolicyCancel, preferences); return; }
    if (self.localPage) {
        if (!url.isFileURL || !url.path.length) { handler(WKNavigationActionPolicyCancel, preferences); return; }
        char resolved[PATH_MAX]; const char *raw = url.path.fileSystemRepresentation;
        if (!raw || !realpath(raw, resolved)) { handler(WKNavigationActionPolicyCancel, preferences); return; }
        NSString *path = [NSString stringWithUTF8String:resolved];
        BOOL inside = [path isEqualToString:self.canonicalRoot] || [path hasPrefix:[self.canonicalRoot stringByAppendingString:@"/"]];
        handler(inside ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel, preferences);
        return;
    }
    NSString *scheme = url.scheme.lowercaseString;
    NSString *host = url.host.lowercaseString;
    BOOL same = scheme.length > 0 && host.length > 0 &&
        [scheme isEqualToString:self.initialScheme] &&
        [host isEqualToString:self.initialHost] &&
        bp_web_eff_port(url) == self.initialPort;
    handler(same ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel, preferences);
}
- (WKWebView *)webView:(WKWebView *)web createWebViewWithConfiguration:(WKWebViewConfiguration *)configuration
 forNavigationAction:(WKNavigationAction *)action windowFeatures:(WKWindowFeatures *)features {
    (void)web; (void)configuration; (void)action; (void)features; return nil;
}
- (void)webView:(WKWebView *)web runJavaScriptAlertPanelWithMessage:(NSString *)message
    initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(void))handler {
    (void)web; (void)message; (void)frame; handler();
}
- (void)webView:(WKWebView *)web runJavaScriptConfirmPanelWithMessage:(NSString *)message
    initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(BOOL))handler {
    (void)web; (void)message; (void)frame; handler(NO);
}
- (void)webView:(WKWebView *)web runJavaScriptTextInputPanelWithPrompt:(NSString *)prompt
    defaultText:(NSString *)text initiatedByFrame:(WKFrameInfo *)frame
    completionHandler:(void (^)(NSString *))handler {
    (void)web; (void)prompt; (void)text; (void)frame; handler(nil);
}
@end

static bool bp_web_local(NSString *target, NSString **outPath, NSString **outRoot) {
    NSURL *url = [NSURL URLWithString:target];
    if (url.scheme.length > 0) return false;
    NSString *absolute = [target isAbsolutePath] ? target : [[NSFileManager defaultManager].currentDirectoryPath stringByAppendingPathComponent:target];
    NSString *origParent = [absolute stringByDeletingLastPathComponent];
    char root[PATH_MAX], resolved[PATH_MAX];
    if (!realpath(origParent.fileSystemRepresentation, root)) return false;
    if (!realpath(absolute.fileSystemRepresentation, resolved)) return false;
    NSString *rootStr = [NSString stringWithUTF8String:root];
    NSString *pathStr = [NSString stringWithUTF8String:resolved];
    if (!rootStr.length || [rootStr isEqualToString:@"/"] ||
        ![pathStr hasPrefix:[rootStr stringByAppendingString:@"/"]]) return false;
    *outPath = pathStr; *outRoot = rootStr; return true;
}

BpMediaRenderer *bp_mac_web_attach(NSArray<BpWallpaperWindow *> *windows, NSString *target, NSString *props, BpErr *out_err) {
    if (out_err) *out_err = BP_OK;
    if (!windows.count || !target.length || !bp_web_props_ok(props)) { if (out_err) *out_err = BP_ERR_INVALID_ARG; return nil; }
    if (!bp_mac_lazy_load_framework(@"WebKit")) { if (out_err) *out_err = BP_ERR_UNSUPPORTED; return nil; }
    NSString *path = nil, *root = nil; bool local = bp_web_local(target, &path, &root);
    NSURL *url = local ? [NSURL fileURLWithPath:path] : [NSURL URLWithString:target];
    NSString *scheme = url.scheme.lowercaseString ?: @"";
    NSString *host = url.host.lowercaseString ?: @"";
    bool netOk = !local && url && host.length > 0 &&
        ([scheme isEqualToString:@"https"] ||
         ([scheme isEqualToString:@"http"] && ([host isEqualToString:@"localhost"] || [host isEqualToString:@"127.0.0.1"])));
    if (!local && !netOk) { if (out_err) *out_err = BP_ERR_INVALID_ARG; return nil; }
    Class configClass = NSClassFromString(@"WKWebViewConfiguration");
    Class dataStoreClass = NSClassFromString(@"WKWebsiteDataStore");
    Class scriptClass = NSClassFromString(@"WKUserScript");
    Class webClass = NSClassFromString(@"WKWebView");
    if (!configClass || !dataStoreClass || !scriptClass || !webClass) {
        if (out_err) *out_err = BP_ERR_UNSUPPORTED; return nil;
    }
    BpMediaRenderer *renderer = [[BpMediaRenderer alloc] init]; renderer.kind = BP_MODE_WEB; renderer.targets = [NSMutableArray array];
    NSString *initJs = bp_web_props_script(props);
    for (BpWallpaperWindow *win in windows) {
        BpWebNavigation *delegate = [[BpWebNavigation alloc] init];
        delegate.localPage = local; delegate.canonicalRoot = root;
        delegate.initialScheme = local ? @"" : scheme;
        delegate.initialHost = local ? @"" : host;
        delegate.initialPort = local ? 0 : bp_web_eff_port(url);
        WKWebViewConfiguration *cfg = [[configClass alloc] init];
        cfg.websiteDataStore = [dataStoreClass nonPersistentDataStore];
        cfg.preferences.javaScriptCanOpenWindowsAutomatically = NO;
        WKUserScript *startScript = [[scriptClass alloc] initWithSource:initJs injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES];
        WKUserScript *endScript = [[scriptClass alloc] initWithSource:initJs injectionTime:WKUserScriptInjectionTimeAtDocumentEnd forMainFrameOnly:YES];
        [cfg.userContentController addUserScript:startScript];
        [cfg.userContentController addUserScript:endScript];
        WKWebView *web = [[webClass alloc] initWithFrame:win.contentView.bounds configuration:cfg];
        web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        [web setNavigationDelegate:delegate]; [web setUIDelegate:delegate];
        if (local) [web loadFileURL:url allowingReadAccessToURL:[NSURL fileURLWithPath:root isDirectory:YES]];
        else [web loadRequest:[NSURLRequest requestWithURL:url]];
        [win.contentView addSubview:web];
        atomic_fetch_add_explicit(&g_bp_web_active, 1u, memory_order_acq_rel);
        BpMediaTarget *t = [[BpMediaTarget alloc] init];
        t.displayId = win.bpDisplayId ?: @"cg-0"; t.window = win; t.webView = web; t.webDelegate = delegate;
        [renderer.targets addObject:t];
    }
    return renderer;
}

void bp_mac_web_set_props(BpMediaRenderer *renderer, NSString *props) {
    if (!renderer || renderer.kind != BP_MODE_WEB || !bp_web_props_ok(props)) return;
    NSString *js = bp_web_props_script(props);
    Class scriptClass = NSClassFromString(@"WKUserScript");
    for (BpMediaTarget *t in renderer.targets) {
        if (!t.webView) continue;
        WKUserContentController *ucc = t.webView.configuration.userContentController;
        if (ucc && scriptClass) {
            [ucc removeAllUserScripts];
            WKUserScript *s0 = [[scriptClass alloc] initWithSource:js
                injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES];
            WKUserScript *s1 = [[scriptClass alloc] initWithSource:js
                injectionTime:WKUserScriptInjectionTimeAtDocumentEnd forMainFrameOnly:YES];
            if (s0) [ucc addUserScript:s0];
            if (s1) [ucc addUserScript:s1];
        }
        [t.webView evaluateJavaScript:js completionHandler:nil];
    }
}

void bp_mac_web_teardown_target(BpMediaTarget *target) {
    if (!target || !target.webView) return;
    [target.webView.configuration.userContentController removeAllUserScripts];
    [target.webView setNavigationDelegate:nil];
    [target.webView setUIDelegate:nil];
    [target.webView stopLoading];
    [target.webView removeFromSuperview];
    target.webView = nil;
    target.webDelegate = nil;
    uint32_t prev = atomic_fetch_sub_explicit(&g_bp_web_active, 1u, memory_order_acq_rel);
    if (prev == 1u && [NSThread isMainThread]) {
        uint64_t deadline = bp_mac_monotonic_ns() + 150ULL * 1000000ULL;
        while (bp_mac_monotonic_ns() < deadline) {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
        }
    }
}

void bp_mac_web_set_paused(WKWebView *web, bool paused) {
    if (!web) return;
    [web evaluateJavaScript:bp_web_pause_script(paused) completionHandler:nil];
}
