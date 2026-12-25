#include "bp_mac_fx_private.h"

bool bp_mac_fx_has_any_effect(BpMacFxState *fx) {
    return bp_mac_fx_is_active(fx);
}

bool bp_mac_fx_is_static_grain(BpMacFxState *fx) {
    if (!fx) return false;
    os_unfair_lock_lock(&fx->_lock);
    bool grain = fx->_active && fx->_params.v[7] > 0.0f;
    os_unfair_lock_unlock(&fx->_lock);
    return grain;
}
