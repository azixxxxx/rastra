#ifndef RASTRA_MAC_WEBKIT_PRIVATE_H
#define RASTRA_MAC_WEBKIT_PRIVATE_H
#include "bp_mac_internal.h"

typedef NS_ENUM(NSInteger, WKNavigationActionPolicy) {
    WKNavigationActionPolicyCancel = 0,
    WKNavigationActionPolicyAllow = 1,
};
typedef NS_ENUM(NSInteger, WKUserScriptInjectionTime) {
    WKUserScriptInjectionTimeAtDocumentStart = 0,
    WKUserScriptInjectionTimeAtDocumentEnd = 1,
};
@class WKWebView, WKWebViewConfiguration, WKNavigationAction, WKWebpagePreferences;
@class WKFrameInfo, WKWindowFeatures, WKUserScript, WKWebsiteDataStore;
@class WKUserContentController, WKPreferences;

@protocol WKNavigationDelegate <NSObject>
@optional
- (void)webView:(WKWebView *)webView decidePolicyForNavigationAction:(WKNavigationAction *)action
    preferences:(WKWebpagePreferences *)preferences
    decisionHandler:(void (^)(WKNavigationActionPolicy, WKWebpagePreferences *))decisionHandler;
- (WKWebView *)webView:(WKWebView *)webView
    createWebViewWithConfiguration:(WKWebViewConfiguration *)configuration
    forNavigationAction:(WKNavigationAction *)action
    windowFeatures:(WKWindowFeatures *)windowFeatures;
@end
@protocol WKUIDelegate <NSObject>
@optional
- (void)webView:(WKWebView *)webView runJavaScriptAlertPanelWithMessage:(NSString *)message
    initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(void))completionHandler;
- (void)webView:(WKWebView *)webView runJavaScriptConfirmPanelWithMessage:(NSString *)message
    initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(BOOL))completionHandler;
- (void)webView:(WKWebView *)webView runJavaScriptTextInputPanelWithPrompt:(NSString *)prompt
    defaultText:(NSString *)defaultText initiatedByFrame:(WKFrameInfo *)frame
    completionHandler:(void (^)(NSString *))completionHandler;
@end

@interface WKNavigationAction : NSObject
@property (nonatomic, readonly) NSURLRequest *request;
@end
@interface WKPreferences : NSObject
@property (nonatomic) BOOL javaScriptCanOpenWindowsAutomatically;
@end
@interface WKUserContentController : NSObject
- (void)addUserScript:(WKUserScript *)userScript;
- (void)removeAllUserScripts;
@end
@interface WKWebsiteDataStore : NSObject
+ (instancetype)nonPersistentDataStore;
@end
@interface WKUserScript : NSObject
- (instancetype)initWithSource:(NSString *)source
    injectionTime:(WKUserScriptInjectionTime)injectionTime
    forMainFrameOnly:(BOOL)forMainFrameOnly;
@end
@interface WKWebViewConfiguration : NSObject
@property (nonatomic, strong) WKWebsiteDataStore *websiteDataStore;
@property (nonatomic, readonly) WKPreferences *preferences;
@property (nonatomic, readonly) WKUserContentController *userContentController;
@end
@interface WKWebView : NSView
- (instancetype)initWithFrame:(NSRect)frame configuration:(WKWebViewConfiguration *)configuration;
@property (nonatomic, readonly, copy) WKWebViewConfiguration *configuration;
@property (nonatomic, weak) id<WKNavigationDelegate> navigationDelegate;
@property (nonatomic, weak) id<WKUIDelegate> UIDelegate;
- (void)loadFileURL:(NSURL *)URL allowingReadAccessToURL:(NSURL *)readAccessURL;
- (void)loadRequest:(NSURLRequest *)request;
- (void)evaluateJavaScript:(NSString *)javaScriptString
    completionHandler:(void (^)(id, NSError *))completionHandler;
- (void)stopLoading;
@end
#endif
