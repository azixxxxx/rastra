#include "bp_mac_internal.h"
#include <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <stdio.h>
#include <string.h>

static NSStatusItem *g_bp_status_item;
@class BpTrayTarget;
static BpTrayTarget *g_bp_tray_target;
static NSMutableDictionary<NSString *, UTType *> *g_bp_file_types;
static BOOL g_bp_app_ready;
static int32_t g_bp_staged_tray = -1;
static NSArray<UTType *> *bp_tray_types(NSString *extensions);

@interface BpTrayTarget : NSObject <NSMenuDelegate>
@property (nonatomic, weak) BpDaemonState *state;
@property (nonatomic, copy) NSString *socketPath;
@property (nonatomic, assign) BOOL panelOpen;
@property (nonatomic, weak) NSMenuItem *pauseItem;
@property (nonatomic, weak) NSMenuItem *resumeItem;
- (void)openStudio:(id)sender;
- (void)openWallpaper:(id)sender;
- (void)pause:(id)sender;
- (void)resume:(id)sender;
- (void)quit:(id)sender;
@end

@implementation BpTrayTarget
- (BOOL)request:(NSDictionary *)fields {
    NSMutableDictionary *request = [NSMutableDictionary dictionaryWithDictionary:fields];
    request[@"v"] = @1; request[@"id"] = @1;
    NSError *error = nil;
    NSData *body = [NSJSONSerialization dataWithJSONObject:request options:0 error:&error];
    if (!body) { fprintf(stderr, "rastra: tray request encode failed: %s\n", error.localizedDescription.UTF8String ?: "unknown"); return NO; }
    BpDaemonState *state = self.state;
    NSData *reply = state ? bp_mac_daemon_handle_request(state, body) : nil;
    id result = reply ? [NSJSONSerialization JSONObjectWithData:reply options:0 error:&error] : nil;
    if ([result isKindOfClass:NSDictionary.class] && result[@"ok"] == (__bridge id)kCFBooleanTrue) {
        return YES;
    }
    NSLog(@"Rastra tray %@ failed: %@", fields[@"cmd"], error ?: result ?: @"no response");
    return NO;
}
- (void)openStudio:(id)sender {
    (void)sender;
    if (![NSThread isMainThread]) return;
    char executable[4096];
    if (!bp_mac_canonical_self_exe(executable, sizeof(executable))) {
        fprintf(stderr, "rastra: tray could not resolve canonical executable\n");
        return;
    }
    char args[4096];
    int length = snprintf(args, sizeof(args), "gui%c--socket%c%s", 0, 0, self.socketPath.UTF8String ?: "");
    if (length < 0 || (size_t)length >= sizeof(args)) return;
    int64_t pid = 0;
    BpErr err = bp_host_spawn_detached(executable, args, (size_t)length + 1u, &pid);
    if (err != BP_OK) fprintf(stderr, "rastra: tray Studio launch failed: %s\n", bp_mac_err_code_str(err));
}
- (void)openWallpaper:(id)sender {
    (void)sender;
    if (![NSThread isMainThread] || self.panelOpen || self.state.stopping) return;
    self.panelOpen = YES;
    [NSApp activateIgnoringOtherApps:YES];
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.title = @"Open Rastra Wallpaper";
    panel.canChooseFiles = YES; panel.canChooseDirectories = NO; panel.allowsMultipleSelection = NO;
    panel.allowedContentTypes = bp_tray_types(
        @"png,jpg,jpeg,webp,bmp,tiff,mp4,mov,m4v,webm,bp-scene.json,html,htm");
    __weak BpTrayTarget *weakSelf = self;
    [panel beginWithCompletionHandler:^(NSModalResponse resp) {
        BpTrayTarget *strongSelf = weakSelf;
        if (!strongSelf) return;
        strongSelf.panelOpen = NO;
        if (resp != NSModalResponseOK || !panel.URL || strongSelf.state.stopping) return;
        NSString *picked = panel.URL.path;
        if ([picked.lowercaseString hasSuffix:@".json"] &&
            ![picked.lowercaseString hasSuffix:@".bp-scene.json"]) {
            fprintf(stderr, "rastra: unsupported JSON file (expected .bp-scene.json)\n");
            return;
        }
        [strongSelf request:@{ @"cmd": @"apply", @"target": picked }];
    }];
}
- (void)syncMenuState {
    BOOL paused = self.state ? self.state.manualPaused : NO;
    self.pauseItem.state = paused ? NSControlStateValueOn : NSControlStateValueOff;
    self.pauseItem.enabled = !paused;
    self.resumeItem.state = paused ? NSControlStateValueOff : NSControlStateValueOn;
    self.resumeItem.enabled = paused;
}
- (void)menuWillOpen:(NSMenu *)menu { (void)menu; [self syncMenuState]; }
- (void)pause:(id)sender { (void)sender; [self request:@{ @"cmd": @"pause", @"paused": @YES }]; [self syncMenuState]; }
- (void)resume:(id)sender { (void)sender; [self request:@{ @"cmd": @"pause", @"paused": @NO }]; [self syncMenuState]; }
- (void)quit:(id)sender { (void)sender; if (![self request:@{ @"cmd": @"stop" }]) bp_mac_post_stop_event(); }
@end

void bp_mac_tray_app_ready(BpDaemonState *state, NSString *socket_path) {
    if (![NSThread isMainThread]) return;
    g_bp_app_ready = YES;
    if (!g_bp_tray_target) g_bp_tray_target = [[BpTrayTarget alloc] init];
    g_bp_tray_target.state = state;
    g_bp_tray_target.socketPath = socket_path;
    if (g_bp_staged_tray >= 0 && bp_host_daemon_set_tray_enabled(g_bp_staged_tray) != BP_OK) {
        fprintf(stderr, "rastra: staged tray configuration failed\n");
    }
}

int32_t bp_mac_tray_should_enable(void) { return g_bp_staged_tray >= 0 ? g_bp_staged_tray : 1; }
id bp_mac_tray_target(void) { return g_bp_tray_target; }

void bp_mac_tray_shutdown(void) {
    if (![NSThread isMainThread]) return;
    if (g_bp_status_item) [[NSStatusBar systemStatusBar] removeStatusItem:g_bp_status_item];
    g_bp_status_item = nil;
    g_bp_tray_target.state = nil;
    g_bp_tray_target.socketPath = nil;
    g_bp_tray_target = nil;
    g_bp_app_ready = NO;
    g_bp_staged_tray = -1;
}

BpErr bp_host_daemon_set_tray_enabled(int32_t enabled) {
    if (![NSThread isMainThread]) return BP_ERR_UNSUPPORTED;
    g_bp_staged_tray = enabled ? 1 : 0;
    if (!g_bp_app_ready) return BP_OK;
    if (enabled && !g_bp_status_item) {
        g_bp_status_item = [[NSStatusBar systemStatusBar] statusItemWithLength:NSSquareStatusItemLength];
        g_bp_status_item.button.image = [NSImage imageWithSystemSymbolName:@"rectangle.on.rectangle" accessibilityDescription:@"Rastra"];
        if (g_bp_status_item.button.image) g_bp_status_item.button.image.template = YES;
        NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Rastra"];
        menu.autoenablesItems = NO;
        menu.delegate = g_bp_tray_target;
        [menu addItemWithTitle:@"Open Studio" action:@selector(openStudio:) keyEquivalent:@"s"];
        [menu addItem:[NSMenuItem separatorItem]];
        [menu addItemWithTitle:@"Open Wallpaper..." action:@selector(openWallpaper:) keyEquivalent:@"o"];
        [menu addItem:[NSMenuItem separatorItem]];
        g_bp_tray_target.pauseItem = [menu addItemWithTitle:@"Pause" action:@selector(pause:) keyEquivalent:@"p"];
        g_bp_tray_target.resumeItem = [menu addItemWithTitle:@"Resume" action:@selector(resume:) keyEquivalent:@"r"];
        [menu addItem:[NSMenuItem separatorItem]];
        [menu addItemWithTitle:@"Quit Rastra" action:@selector(quit:) keyEquivalent:@"q"];
        for (NSMenuItem *item in menu.itemArray) item.target = g_bp_tray_target;
        [g_bp_tray_target syncMenuState];
        g_bp_status_item.menu = menu;
    } else if (!enabled && g_bp_status_item) {
        [[NSStatusBar systemStatusBar] removeStatusItem:g_bp_status_item];
        g_bp_status_item = nil;
    }
    return BP_OK;
}

static NSArray<UTType *> *bp_tray_types(NSString *extensions) {
    if (!g_bp_file_types) {
        g_bp_file_types = [NSMutableDictionary dictionary];
        NSArray *names = @[@"png", @"jpg", @"jpeg", @"webp", @"bmp", @"tiff", @"mp4", @"mov", @"m4v", @"webm", @"bp-scene.json", @"html", @"htm"];
        for (NSString *name in names) {
            UTType *type = [name isEqualToString:@"bp-scene.json"] ? UTTypeJSON : [UTType typeWithFilenameExtension:name];
            if (type) g_bp_file_types[name] = type;
        }
    }
    NSMutableArray<UTType *> *types = [NSMutableArray array];
    for (NSString *part in [extensions componentsSeparatedByString:@","]) {
        NSString *key = [part stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceCharacterSet]];
        UTType *type = g_bp_file_types[key] ?: [UTType typeWithFilenameExtension:key];
        if (type && ![types containsObject:type]) [types addObject:type];
    }
    return types;
}

static bool bp_tray_extensions_valid(const char *csv) {
    if (!csv || csv[0] == '\0') return true;
    const char *token = csv;
    for (;;) {
        const char *end = strchr(token, ',');
        size_t length = end ? (size_t)(end - token) : strlen(token);
        if (length == 0) return false;
        if (length == 13 && memcmp(token, "bp-scene.json", 13) == 0) {
            // Validated multi-extension filename token used by the tray itself.
        } else {
            for (size_t i = 0; i < length; i++) {
                unsigned char c = (unsigned char)token[i];
                if (!((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9'))) return false;
            }
        }
        if (!end) return true;
        token = end + 1;
    }
}

BpErr bp_host_open_file_dialog(const char *title, const char *extensions_csv, char *out_path, size_t out_cap) {
    if (out_path && out_cap > 0) out_path[0] = '\0';
    if (!out_path || out_cap == 0 || !bp_tray_extensions_valid(extensions_csv)) return BP_ERR_INVALID_ARG;
    NSString *decodedTitle = @"Open Wallpaper";
    if (title) {
        @autoreleasepool { decodedTitle = [NSString stringWithUTF8String:title]; }
        if (!decodedTitle) return BP_ERR_INVALID_ARG;
    }
    if (![NSThread isMainThread]) return BP_ERR_UNSUPPORTED;
    @autoreleasepool {
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.title = decodedTitle;
        panel.canChooseFiles = YES; panel.canChooseDirectories = NO; panel.allowsMultipleSelection = NO;
        if (extensions_csv && extensions_csv[0]) {
            panel.allowedContentTypes = bp_tray_types([NSString stringWithUTF8String:extensions_csv]);
            if (panel.allowedContentTypes.count == 0) return BP_ERR_INVALID_ARG;
        }
        if ([panel runModal] != NSModalResponseOK) return BP_ERR_CANCELLED;
        if (!panel.URL) return BP_ERR_NOT_FOUND;
        const char *path = panel.URL.path.fileSystemRepresentation;
        if (!path) return BP_ERR_IO;
        size_t length = strlen(path);
        if (length >= out_cap) return BP_ERR_TOO_LARGE;
        memcpy(out_path, path, length + 1u);
        return BP_OK;
    }
}

void bp_host_haptic_tick(void) {
    if (![NSThread isMainThread]) return;
    @autoreleasepool {
        [[NSHapticFeedbackManager defaultPerformer] performFeedbackPattern:NSHapticFeedbackPatternGeneric
            performanceTime:NSHapticFeedbackPerformanceTimeDefault];
    }
}

int32_t bp_host_prefers_reduced_motion(void) {
    @autoreleasepool {
        CFTypeRef value = CFPreferencesCopyValue(CFSTR("ReduceMotionEnabled"), CFSTR("com.apple.Accessibility"),
            kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
        BOOL reduced = NO;
        if (value && CFGetTypeID(value) == CFBooleanGetTypeID()) reduced = CFBooleanGetValue(value);
        else if (value && CFGetTypeID(value) == CFNumberGetTypeID()) {
            int flag = 0;
            if (CFNumberGetValue((CFNumberRef)value, kCFNumberIntType, &flag)) reduced = flag != 0;
        }
        if (value) CFRelease(value);
        return reduced ? 1 : 0;
    }
}
