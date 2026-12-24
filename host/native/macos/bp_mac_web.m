#include "bp_mac_internal.h"

#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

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
            default: [out appendFormat:@"%C", c]; break;
        }
    }
    return out;
}

static bool bp_web_props_ok(NSString *props) {
    return props && [props lengthOfBytesUsingEncoding:NSUTF8StringEncoding] <= 65536u;
}

static NSString *bp_web_script(NSString *props, bool paused) {
    if (!props.length) props = @"{}";
    NSData *bytes = [props dataUsingEncoding:NSUTF8StringEncoding];
    id obj = bytes ? [NSJSONSerialization JSONObjectWithData:bytes options:0 error:NULL] : nil;
    if (![obj isKindOfClass:[NSDictionary class]] && ![obj isKindOfClass:[NSArray class]]) obj = @{};
    NSData *safeData = [NSJSONSerialization dataWithJSONObject:obj options:0 error:NULL];
    NSString *safe = safeData ? [[NSString alloc] initWithData:safeData encoding:NSUTF8StringEncoding] : @"{}";
    return [NSString stringWithFormat:
        @"window.__bpProps=JSON.parse('%@');"
        "window.wallpaperPropertyListener=window.wallpaperPropertyListener||{};"
        "if(window.wallpaperPropertyListener.applyUserProperties)window.wallpaperPropertyListener.applyUserProperties(window.__bpProps);"
        "if(window.wallpaperPropertyListener.setPaused)window.wallpaperPropertyListener.setPaused(%@);",
        bp_web_escape(safe), paused ? @"true" : @"false"];
}

@interface BpWebNavigation : NSObject <WKNavigationDelegate, WKUIDelegate>
@property (nonatomic, copy) NSString *canonicalRoot;
@property (nonatomic, copy) NSString *initialHost;
@property (nonatomic, assign) BOOL localPage;
@end
@implementation BpWebNavigation
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action
 preferences:(WKWebpagePreferences *)preferences decisionHandler:(void (^)(WKNavigationActionPolicy, WKWebpagePreferences *))handler {
    (void)web; (void)preferences;
    NSURL *url = action.request.URL;
    if (!url) { handler(WKNavigationActionPolicyCancel, preferences); return; }
    if (url.isFileURL) {
        char resolved[PATH_MAX]; const char *raw = url.path.fileSystemRepresentation;
        if (!raw || !realpath(raw, resolved)) { handler(WKNavigationActionPolicyCancel, preferences); return; }
        NSString *path = [NSString stringWithUTF8String:resolved];
        BOOL inside = [path isEqualToString:self.canonicalRoot] || [path hasPrefix:[self.canonicalRoot stringByAppendingString:@"/"]];
        handler(self.localPage && inside ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel, preferences); return;
    }
    if ([url.scheme caseInsensitiveCompare:@"https"] == NSOrderedSame) {
        BOOL same = self.initialHost.length > 0 && [url.host caseInsensitiveCompare:self.initialHost] == NSOrderedSame;
        handler(same ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel, preferences); return;
    }
    if ([url.scheme caseInsensitiveCompare:@"http"] == NSOrderedSame && self.initialHost.length > 0) {
        NSString *host = url.host.lowercaseString;
        BOOL local = [host isEqualToString:@"localhost"] || [host isEqualToString:@"127.0.0.1"];
        handler(local && [host isEqualToString:self.initialHost] ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel, preferences); return;
    }
    handler(WKNavigationActionPolicyCancel, preferences);
}
- (WKWebView *)webView:(WKWebView *)web createWebViewWithConfiguration:(WKWebViewConfiguration *)configuration
 forNavigationAction:(WKNavigationAction *)action windowFeatures:(WKWindowFeatures *)features {
    (void)web; (void)configuration; (void)action; (void)features; return nil;
}
- (void)webView:(WKWebView *)web runJavaScriptAlertPanelWithMessage:(NSString *)message initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(void))handler {
    (void)web; (void)message; (void)frame; handler();
}
- (void)webView:(WKWebView *)web runJavaScriptConfirmPanelWithMessage:(NSString *)message initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(BOOL))handler {
    (void)web; (void)message; (void)frame; handler(NO);
}
- (void)webView:(WKWebView *)web runJavaScriptTextInputPanelWithPrompt:(NSString *)prompt defaultText:(NSString *)text initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(NSString *))handler {
    (void)web; (void)prompt; (void)text; (void)frame; handler(nil);
}
@end

static bool bp_web_local(NSString *target, NSString **outPath, NSString **outRoot) {
    NSURL *url = [NSURL URLWithString:target];
    if (url.scheme.length > 0) return false;
    NSString *absolute = [target isAbsolutePath] ? target : [[NSFileManager defaultManager].currentDirectoryPath stringByAppendingPathComponent:target];
    char resolved[PATH_MAX]; if (!realpath(absolute.fileSystemRepresentation, resolved)) return false;
    NSString *path = [NSString stringWithUTF8String:resolved];
    NSString *parent = [path stringByDeletingLastPathComponent];
    char root[PATH_MAX]; if (!realpath(parent.fileSystemRepresentation, root)) return false;
    *outPath = path; *outRoot = [NSString stringWithUTF8String:root]; return true;
}

BpMediaRenderer *bp_mac_web_attach(NSArray<BpWallpaperWindow *> *windows, NSString *target, NSString *props, BpErr *out_err) {
    if (out_err) *out_err = BP_OK;
    if (!windows.count || !target.length || !bp_web_props_ok(props)) { if (out_err) *out_err = BP_ERR_INVALID_ARG; return nil; }
    NSString *path = nil, *root = nil; bool local = bp_web_local(target, &path, &root);
    NSURL *url = local ? [NSURL fileURLWithPath:path] : [NSURL URLWithString:target];
    if (!url || (!local && ![url.scheme isEqualToString:@"https"] && !([url.scheme isEqualToString:@"http"] && ([url.host isEqualToString:@"localhost"] || [url.host isEqualToString:@"127.0.0.1"])))) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG; return nil;
    }
    BpMediaRenderer *renderer = [[BpMediaRenderer alloc] init]; renderer.kind = BP_MODE_WEB; renderer.targets = [NSMutableArray array];
    for (BpWallpaperWindow *win in windows) {
        BpWebNavigation *delegate = [[BpWebNavigation alloc] init]; delegate.localPage = local; delegate.canonicalRoot = root; delegate.initialHost = local ? @"" : url.host.lowercaseString;
        WKWebViewConfiguration *cfg = [[WKWebViewConfiguration alloc] init];
        cfg.websiteDataStore = [WKWebsiteDataStore nonPersistentDataStore];
        cfg.preferences.javaScriptCanOpenWindowsAutomatically = NO;
        WKUserScript *script = [[WKUserScript alloc] initWithSource:bp_web_script(props, false) injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES];
        [cfg.userContentController addUserScript:script];
        WKWebView *web = [[WKWebView alloc] initWithFrame:win.contentView.bounds configuration:cfg];
        web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable; web.navigationDelegate = delegate; web.UIDelegate = delegate;
        if (local) {
            @try { [cfg.preferences setValue:@YES forKey:@"allowFileAccessFromFileURLs"]; }
            @catch (NSException *ex) { fprintf(stderr, "bloodpaper: WKWebView file access unavailable: %s\n", ex.reason.UTF8String ?: "unknown"); }
            [web loadFileURL:url allowingReadAccessToURL:[NSURL fileURLWithPath:root isDirectory:YES]];
        } else { [web loadRequest:[NSURLRequest requestWithURL:url]]; }
        [win.contentView addSubview:web];
        BpMediaTarget *t = [[BpMediaTarget alloc] init]; t.displayId = win.bpDisplayId ?: @"cg-0"; t.window = win; t.webView = web;
        [renderer.targets addObject:t];
    }
    return renderer;
}

void bp_mac_web_set_props(BpMediaRenderer *renderer, NSString *props) {
    if (!renderer || renderer.kind != BP_MODE_WEB || !bp_web_props_ok(props)) return;
    NSString *js = bp_web_script(props, false);
    for (BpMediaTarget *t in renderer.targets) if (t.webView) [t.webView evaluateJavaScript:js completionHandler:nil];
}

void bp_mac_web_set_paused(WKWebView *web, bool paused) {
    if (!web) return;
    NSString *js = @"window.wallpaperPropertyListener&&window.wallpaperPropertyListener.setPaused&&window.wallpaperPropertyListener.setPaused(";
    js = [js stringByAppendingString:paused ? @"true);" : @"false);"];
    [web evaluateJavaScript:js completionHandler:nil];
}
