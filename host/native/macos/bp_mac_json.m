#include "bp_mac_internal.h"
#include <string.h>

NSData *bp_mac_json_ok(id req_id, NSDictionary *data) {
    NSDictionary *env = @{ @"v": @1, @"id": req_id ?: @0, @"ok": @YES, @"data": data ?: @{} };
    return [NSJSONSerialization dataWithJSONObject:env options:0 error:NULL]
        ?: [NSData dataWithBytes:"{\"v\":1,\"id\":0,\"ok\":true,\"data\":{}}" length:strlen("{\"v\":1,\"id\":0,\"ok\":true,\"data\":{}}")];
}

NSData *bp_mac_json_err(id req_id, BpErr err, NSString *msg) {
    NSString *code = [NSString stringWithUTF8String:bp_mac_err_code_str(err)] ?: @"BP_ERR_INTERNAL";
    NSDictionary *env = @{ @"v": @1, @"id": req_id ?: @0, @"ok": @NO,
        @"error": @{ @"code": code, @"msg": msg ?: code } };
    return [NSJSONSerialization dataWithJSONObject:env options:0 error:NULL]
        ?: [NSData dataWithBytes:"{\"v\":1,\"id\":0,\"ok\":false}" length:strlen("{\"v\":1,\"id\":0,\"ok\":false}")];
}
