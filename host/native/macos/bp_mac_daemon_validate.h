#ifndef BLOODPAPER_MAC_DAEMON_VALIDATE_H
#define BLOODPAPER_MAC_DAEMON_VALIDATE_H
#include "bp_mac_internal.h"
#include <math.h>

static inline bool bp_mac_json_number(id value, double *out) {
    if (!value || ![value isKindOfClass:[NSNumber class]]
        || CFGetTypeID((__bridge CFTypeRef)value) == CFBooleanGetTypeID()) return false;
    double number = [(NSNumber *)value doubleValue];
    if (!isfinite(number)) return false;
    if (out) *out = number;
    return true;
}

static inline bool bp_mac_json_bool(id value, BOOL *out) {
    if (!value || CFGetTypeID((__bridge CFTypeRef)value) != CFBooleanGetTypeID()) return false;
    if (out) *out = CFBooleanGetValue((CFBooleanRef)value);
    return true;
}

static inline bool bp_mac_json_i32(id value, int32_t minimum, int32_t maximum, int32_t *out) {
    double number = 0.0;
    if (!bp_mac_json_number(value, &number) || floor(number) != number
        || number < minimum || number > maximum) return false;
    if (out) *out = (int32_t)number;
    return true;
}

static inline bool bp_mac_json_f32(id value, float minimum, float maximum, float *out) {
    double number = 0.0;
    if (!bp_mac_json_number(value, &number) || number < minimum || number > maximum) return false;
    if (out) *out = (float)number;
    return true;
}

static inline bool bp_mac_request_ranges_valid(NSDictionary *req) {
    id value = req[@"fps"];
    if (value && !bp_mac_json_i32(value, 15, 120, NULL)) return false;
    value = req[@"render_scale"];
    if (value && !bp_mac_json_f32(value, 0.5f, 1.0f, NULL)) return false;
    value = req[@"volume"];
    if (value && !bp_mac_json_i32(value, 0, 100, NULL)) return false;
    value = req[@"muted"];
    if (value && !bp_mac_json_bool(value, NULL)) return false;
    value = req[@"pause_fs"];
    if (value && !bp_mac_json_bool(value, NULL)) return false;
    value = req[@"pause_bat"];
    if (value && !bp_mac_json_bool(value, NULL)) return false;
    return true;
}
#endif
