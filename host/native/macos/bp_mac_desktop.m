#include "bp_mac_internal.h"

@implementation BpWallpaperWindow
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

BpWallpaperWindow *bp_mac_create_desktop_window(NSScreen *screen, NSString *display_id) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    BpWallpaperWindow *win = [[BpWallpaperWindow alloc]
        initWithContentRect:screen.frame
                  styleMask:NSWindowStyleMaskBorderless
                    backing:NSBackingStoreRetained
                      defer:NO];
#pragma clang diagnostic pop
    win.releasedWhenClosed = NO;
    win.canHide = NO;
    win.bpDisplayId = display_id ?: @"cg-0";
    win.bpEverVisible = NO;
    win.level = (NSWindowLevel)(CGWindowLevelForKey(kCGDesktopWindowLevelKey) + 1);
    win.collectionBehavior =
        NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorStationary |
        NSWindowCollectionBehaviorIgnoresCycle;
    win.ignoresMouseEvents = YES;
    win.opaque = YES;
    win.hasShadow = NO;
    win.backgroundColor = [NSColor blackColor];
    win.contentView.wantsLayer = YES;
    CALayer *host = [CALayer layer];
    host.frame = win.contentView.bounds;
    host.contentsScale = screen.backingScaleFactor;
    host.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
    win.contentView.layer = host;
    [win setFrame:screen.frame display:YES];
    return win;
}

NSArray<NSScreen *> *bp_mac_target_screens_by_index(int32_t monitor_idx) {
    NSArray<NSScreen *> *all = [NSScreen screens];
    if (monitor_idx == -1) return all;
    if (monitor_idx >= 0 && (NSUInteger)monitor_idx < all.count) return @[ all[(NSUInteger)monitor_idx] ];
    return @[];
}

NSArray<NSScreen *> *bp_mac_target_screens_by_id(NSString *display_id) {
    NSArray<NSScreen *> *all = [NSScreen screens];
    if (!display_id || display_id.length == 0 || [display_id isEqualToString:@"all"]) return all;
    for (NSScreen *scr in all) {
        if ([bp_mac_screen_display_id(scr) isEqualToString:display_id]) return @[ scr ];
    }
    return @[];
}

NSArray<BpWallpaperWindow *> *bp_mac_daemon_sync_windows(
    BpDaemonState *state, NSString *target_display, BOOL *out_topology_changed
) {
    if (out_topology_changed) *out_topology_changed = NO;
    NSArray<NSScreen *> *screens = bp_mac_target_screens_by_id(target_display);
    NSMutableSet<NSString *> *wanted = [NSMutableSet setWithCapacity:screens.count];
    NSMutableArray<BpWallpaperWindow *> *active = [NSMutableArray arrayWithCapacity:screens.count];

    for (NSScreen *scr in screens) {
        NSString *did = bp_mac_screen_display_id(scr);
        [wanted addObject:did];
        BpWallpaperWindow *win = state.windowsByDisplay[did];
        if (!win) {
            win = bp_mac_create_desktop_window(scr, did);
            [win orderFrontRegardless];
            state.windowsByDisplay[did] = win;
            if (out_topology_changed) *out_topology_changed = YES;
        } else {
            if (!NSEqualRects(win.frame, scr.frame)) [win setFrame:scr.frame display:YES];
            win.contentView.layer.contentsScale = scr.backingScaleFactor;
            if (!win.isVisible) [win orderFrontRegardless];
        }
        if ((win.occlusionState & NSWindowOcclusionStateVisible) != 0) win.bpEverVisible = YES;
        [active addObject:win];
    }
    for (NSString *existing in [state.windowsByDisplay.allKeys copy]) {
        if (![wanted containsObject:existing]) {
            BpWallpaperWindow *old = state.windowsByDisplay[existing];
            [state.retiredWindows addObject:old];
            [state.windowsByDisplay removeObjectForKey:existing];
            if (out_topology_changed) *out_topology_changed = YES;
        }
    }
    return active;
}

void bp_mac_daemon_close_retired_windows(BpDaemonState *state) {
    for (BpWallpaperWindow *old in state.retiredWindows) {
        [old orderOut:nil];
        [old close];
    }
    [state.retiredWindows removeAllObjects];
}
