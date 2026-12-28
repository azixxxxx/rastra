#ifndef RASTRA_MAC_HTTP_POLICY_H
#define RASTRA_MAC_HTTP_POLICY_H
#include "bp_host.h"
#include <stdbool.h>
@class NSString;
@class NSURLComponents;
bool bp_mac_http_utf8(const char *text);
bool bp_mac_http_url_valid(NSString *url_string, NSURLComponents **out_components);
bool bp_mac_http_ip_forbidden(NSString *ip_string);
BpErr bp_mac_http_dns_safe(NSString *host);
#endif
