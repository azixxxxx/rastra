#ifndef RASTRA_MAC_HTTP_POLICY_H
#define RASTRA_MAC_HTTP_POLICY_H
#include <stdbool.h>
@class NSString;
@class NSURLComponents;
bool bp_mac_http_utf8(const char *text);
bool bp_mac_http_url_valid(NSString *url_string, NSURLComponents **out_components);
#endif
