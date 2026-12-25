#include "bp_mac_internal.h"
#include <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <stdio.h>
#include <string.h>

static NSStatusItem *g_bp_status_item;
static NSMutableDictionary<NSString *, UTType *> *g_bp_file_types;
static BOOL g_bp_app_ready;
static int32_t g_bp_staged_tray = -1;

void bp_mac_tray_app_ready(void) {
    g_bp_app_ready = YES;
    if (g_bp_staged_tray >= 0 && bp_host_daemon_set_tray_enabled(g_bp_staged_tray) != BP_OK) {
        fprintf(stderr, "bloodpaper: staged tray configuration failed\n");
    }
}

int32_t bp_mac_tray_should_enable(void) { return g_bp_staged_tray >= 0 ? g_bp_staged_tray : 1; }

static NSData *bp_tray_ipc(NSString *command, NSDictionary *fields) {
    NSMutableDictionary *request = [NSMutableDictionary dictionaryWithDictionary:fields ?: @{}];
    request[@"v"] = @1;
    request[@"id"] = @1;
    request[@"cmd"] = command;
    NSError *error = nil;
    NSData *body = [NSJSONSerialization dataWithJSONObject:request options:0 error:&error];
    if (!body) { fprintf(stderr, "bloodpaper: tray request encode failed: %s\n", error.localizedDescription.UTF8String ?: "unknown"); return nil; }
    uint8_t response[65536];
    size_t length = 0;
    BpErr err = bp_host_ipc_request(bp_mac_default_socket_path().UTF8String, body.bytes, body.length,
        response, sizeof(response), &length);
    if (err != BP_OK) { fprintf(stderr, "bloodpaper: tray IPC %s failed: %s\n", command.UTF8String, bp_mac_err_code_str(err)); return nil; }
    return [NSData dataWithBytes:response length:length];
}

static NSArray<UTType *> *bp_tray_types(NSString *extensions) {
    if (!g_bp_file_types) {
        g_bp_file_types = [NSMutableDictionary dictionary];
        NSArray *names = @[@"png", @"jpg", @"jpeg", @"webp", @"bmp", @"tiff", @"mp4", @"mov", @"m4v", @"webm", @"bp-scene.json", @"html", @"htm"];
        for (NSString *name in names) {
            UTType *type = [UTType typeWithFilenameExtension:[name pathExtension]];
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

static void __attribute__((unused)) bp_tray_open_wallpaper(id sender) {
    (void)sender;
    @autoreleasepool {
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.title = @"Open Bloodpaper Wallpaper";
        panel.canChooseFiles = YES;
        panel.canChooseDirectories = NO;
        panel.allowsMultipleSelection = NO;
        panel.allowedContentTypes = bp_tray_types(@"png,jpg,jpeg,webp,bmp,tiff,mp4,mov,m4v,webm,bp-scene.json,html,htm");
        [panel setLevel:NSFloatingWindowLevel];
        if ([panel runModal] != NSModalResponseOK) return;
        NSURL *url = panel.URL;
        if (!url) { fprintf(stderr, "bloodpaper: open panel returned no URL\n"); return; }
        NSData *reply = bp_tray_ipc(@"apply", @{ @"target": url.path });
        if (!reply) [NSApp activateIgnoringOtherApps:YES];
    }
}

static void __attribute__((unused)) bp_tray_set_paused(BOOL paused) {
    NSData *reply = bp_tray_ipc(@"pause", @{ @"paused": @(paused) });
    if (!reply) fprintf(stderr, "bloodpaper: tray pause command was not acknowledged\n");
}

static void __attribute__((unused)) bp_tray_pause(id sender) { (void)sender; bp_tray_set_paused(YES); }
static void __attribute__((unused)) bp_tray_resume(id sender) { (void)sender; bp_tray_set_paused(NO); }

static void __attribute__((unused)) bp_tray_quit(id sender) {
    (void)sender;
    NSData *reply = bp_tray_ipc(@"stop", @{});
    if (!reply) [NSApp terminate:nil];
}

static void __attribute__((unused)) bp_tray_open_studio(id sender) {
    (void)sender;
    char executable[4096];
    int32_t length = bp_host_current_exe_path((uint8_t *)executable, sizeof(executable) - 1u);
    if (length < 0 || (size_t)length >= sizeof(executable) - 1u) {
        fprintf(stderr, "bloodpaper: tray could not resolve canonical executable\n");
        return;
    }
    executable[length] = '\0';
    const char args[] = "gui\0";
    int64_t pid = 0;
    BpErr err = bp_host_spawn_detached(executable, args, sizeof(args), &pid);
    if (err != BP_OK) fprintf(stderr, "bloodpaper: tray Studio launch failed: %s\n", bp_mac_err_code_str(err));
}

BpErr bp_host_daemon_set_tray_enabled(int32_t enabled) {
    g_bp_staged_tray = enabled ? 1 : 0;
    if (!g_bp_app_ready) return BP_OK;
    @autoreleasepool {
        if (enabled && !g_bp_status_item) {
            g_bp_status_item = [[NSStatusBar systemStatusBar] statusItemWithLength:NSSquareStatusItemLength];
            g_bp_status_item.button.image = [NSImage imageWithSystemSymbolName:@"rectangle.on.rectangle" accessibilityDescription:@"Bloodpaper"];
            g_bp_status_item.button.image.template = YES;
            NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Bloodpaper"];
            [menu addItemWithTitle:@"Open Studio" action:@selector(bp_tray_open_studio:) keyEquivalent:@"s"];
            [menu addItem:[NSMenuItem separatorItem]];
            [menu addItemWithTitle:@"Open Wallpaper..." action:@selector(bp_tray_open_wallpaper:) keyEquivalent:@"o"];
            [menu addItem:[NSMenuItem separatorItem]];
            [menu addItemWithTitle:@"Pause" action:@selector(bp_tray_pause:) keyEquivalent:@"p"];
            [menu addItemWithTitle:@"Resume" action:@selector(bp_tray_resume:) keyEquivalent:@"r"];
            [menu addItem:[NSMenuItem separatorItem]];
            [menu addItemWithTitle:@"Quit Bloodpaper" action:@selector(bp_tray_quit:) keyEquivalent:@"q"];
            for (NSMenuItem *item in menu.itemArray) item.target = NSApp;
            g_bp_status_item.menu = menu;
        } else if (!enabled && g_bp_status_item) {
            [[NSStatusBar systemStatusBar] removeStatusItem:g_bp_status_item];
            g_bp_status_item = nil;
        }
        return BP_OK;
    }
}

static bool bp_tray_extensions_valid(const char *csv) {
    if (!csv || csv[0] == '\0') return true;
    bool token = false;
    for (const unsigned char *p = (const unsigned char *)csv; *p; p++) {
        if (*p == ',') { if (!token) return false; token = false; continue; }
        if (!((*p >= 'A' && *p <= 'Z') || (*p >= 'a' && *p <= 'z') || (*p >= '0' && *p <= '9'))) return false;
        token = true;
    }
    return token;
}

BpErr bp_host_open_file_dialog(const char *title, const char *extensions_csv, char *out_path, size_t out_cap) {
    if (out_path && out_cap > 0) out_path[0] = '\0';
    if (!out_path || out_cap == 0 || !bp_tray_extensions_valid(extensions_csv)) return BP_ERR_INVALID_ARG;
    if (![NSThread isMainThread]) return BP_ERR_UNSUPPORTED;
    @autoreleasepool {
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.title = title ? [NSString stringWithUTF8String:title] : @"Open Wallpaper";
        panel.canChooseFiles = YES;
        panel.canChooseDirectories = NO;
        panel.allowsMultipleSelection = NO;
        if (extensions_csv && extensions_csv[0]) {
            panel.allowedContentTypes = bp_tray_types([NSString stringWithUTF8String:extensions_csv]);
            if (panel.allowedContentTypes.count == 0) return BP_ERR_INVALID_ARG;
        }
        if ([panel runModal] != NSModalResponseOK) return BP_ERR_CANCELLED;
        NSURL *url = panel.URL;
        if (!url) return BP_ERR_NOT_FOUND;
        const char *path = url.path.fileSystemRepresentation;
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
        if (@available(macOS 10.11, *)) {
            [[NSHapticFeedbackManager defaultPerformer] performFeedbackPattern:NSHapticFeedbackPatternGeneric
                performanceTime:NSHapticFeedbackPerformanceTimeDefault];
        }
    }
}

int32_t bp_host_prefers_reduced_motion(void) {
    return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion ? 1 : 0;
}
