#include "bp_mac_internal.h"
#include <dlfcn.h>
#include <os/lock.h>
#include <stdio.h>

bool bp_mac_lazy_load_framework(NSString *name) {
    if (!name.length || name.length > 64u) return false;
    for (NSUInteger i = 0; i < name.length; i++) {
        unichar c = [name characterAtIndex:i];
        if (!((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9'))) return false;
    }
    static NSMutableSet<NSString *> *loaded;
    static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
    os_unfair_lock_lock(&lock);
    if (!loaded) loaded = [NSMutableSet set];
    bool hit = [loaded containsObject:name];
    os_unfair_lock_unlock(&lock);
    if (hit) return true;
    NSString *path = [NSString stringWithFormat:@"/System/Library/Frameworks/%@.framework/%@", name, name];
    void *handle = dlopen(path.fileSystemRepresentation, RTLD_LAZY | RTLD_LOCAL);
    if (!handle) {
        fprintf(stderr, "rastra: dlopen %s failed: %s\n", name.UTF8String, dlerror());
        return false;
    }
    os_unfair_lock_lock(&lock);
    [loaded addObject:[name copy]];
    os_unfair_lock_unlock(&lock);
    return true;
}
