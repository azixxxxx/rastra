#include "bp_mac_util.h"

bool bp_mac_fx_has_any_effect(BpMacFxState *fx) {
    return bp_mac_fx_is_active(fx);
}

bool bp_mac_fx_is_static_grain(BpMacFxState *fx) {
    return bp_mac_fx_is_animated(fx);
}
