#include "bp_mac_fx_private.h"

bool bp_mac_fx_has_any_effect(BpMacFxState *fx) {
    return bp_mac_fx_is_active(fx);
}

bool bp_mac_fx_is_static_grain(BpMacFxState *fx) {
    if (!fx) return false;
    os_unfair_lock_lock(&fx->_lock);
    bool grainOnly = fx->_active && fx->_params.v[7] > 0.0001f;
    for (int i = 0; i < 16 && grainOnly; i++) {
        if (i == 1 || i == 2 || i == 3 || (i >= 11 && i <= 14)) continue;
        if (i != 7 && fx->_params.v[i] != 0.0f) grainOnly = NO;
    }
    if (fx->_params.v[1] != 64.0f || fx->_params.v[2] != 0.75f || fx->_params.v[3] != 4.0f) grainOnly = NO;
    for (int i = 11; i <= 14; i++) if (fx->_params.v[i] != 1.0f) grainOnly = NO;
    os_unfair_lock_unlock(&fx->_lock);
    return grainOnly;
}
