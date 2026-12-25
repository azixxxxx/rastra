#include "bp_mac_internal.h"
#include <dlfcn.h>
#include <stdio.h>

bool bp_mac_lazy_load_framework(NSString *name) {
    if (!name.length || name.length > 64u) return false;
    for (NSUInteger i = 0; i < name.length; i++) {
        unichar c = [name characterAtIndex:i];
        if (!((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9'))) return false;
    }
    static NSMutableDictionary<NSString *, NSNumber *> *results;
    static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
    os_unfair_lock_lock(&lock);
    if (!results) results = [NSMutableDictionary dictionary];
    NSNumber *cached = results[name];
    if (cached) { os_unfair_lock_unlock(&lock); return cached.boolValue; }
    NSString *path = [NSString stringWithFormat:@"/System/Library/Frameworks/%@.framework/%@", name, name];
    void *handle = dlopen(path.fileSystemRepresentation, RTLD_LAZY | RTLD_LOCAL);
    if (!handle) fprintf(stderr, "bloodpaper: dlopen %s failed: %s\n", name.UTF8String, dlerror());
    results[name] = @(handle != NULL);
    os_unfair_lock_unlock(&lock);
    return handle != NULL;
}
