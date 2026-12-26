#include "bp_mac_internal.h"
#include <arpa/inet.h>
#include <netinet/in.h>
#include <stdlib.h>
#include <string.h>

bool bp_mac_http_utf8(const char *text) {
    if (!text) return false;
    @autoreleasepool {
        size_t length = strlen(text);
        NSString *value = [[NSString alloc] initWithBytes:text length:length encoding:NSUTF8StringEncoding];
        return value != nil && value.UTF8String != nil;
    }
}

static bool bp_http_host_text_valid(NSString *host) {
    if (host.length == 0) return false;
    for (NSUInteger i = 0; i < host.length; i++) {
        unichar c = [host characterAtIndex:i];
        if (c == 0 || c == '@' || c == ' ' || c == '/' || c == '\\' || c == '?' || c == '#'
            || c < 0x20 || c == 0x7f) return false;
    }
    return true;
}

static bool bp_http_obvious_alternate(const char *text) {
    if (strlen(text) > 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X')) {
        bool hex = true;
        for (const char *p = text + 2; *p; p++) {
            if (!((*p >= '0' && *p <= '9') || (*p >= 'a' && *p <= 'f') || (*p >= 'A' && *p <= 'F'))) { hex = false; break; }
        }
        if (hex) return true;
    }
    bool numeric = true;
    for (const unsigned char *p = (const unsigned char *)text; *p; p++) {
        if ((*p < '0' || *p > '9') && *p != '.') { numeric = false; break; }
    }
    if (!numeric) return false;
    const char *part = text;
    for (;;) {
        const char *dot = strchr(part, '.');
        size_t length = dot ? (size_t)(dot - part) : strlen(part);
        if (length > 1 && part[0] == '0') return true;
        if (!dot) break;
        part = dot + 1;
    }
    return false;
}

static bool bp_http_numeric_alternate(const char *text) {
    struct in_addr address;
    if (inet_aton(text, &address) == 1) return true;
    for (const unsigned char *p = (const unsigned char *)text; *p; p++) {
        if ((*p < '0' || *p > '9') && *p != '.') return false;
    }
    return true;
}

// Literal IP filtering only. DNS resolution and host allowlisting stay in bp-catalog.
static bool bp_http_host_forbidden(NSString *host) {
    NSString *lower = host.lowercaseString;
    while (lower.length && [lower hasSuffix:@"."]) lower = [lower substringToIndex:lower.length - 1u];
    if (lower.length == 0) return true;
    if ([lower isEqualToString:@"localhost"] || [lower hasSuffix:@".localhost"]) return true;
    if ([lower containsString:@"%"]) return true;
    NSString *literal = lower.length >= 2 && [lower hasPrefix:@"["] && [lower hasSuffix:@"]"]
        ? [lower substringWithRange:NSMakeRange(1, lower.length - 2u)] : lower;
    const char *text = literal.UTF8String;
    if (bp_http_obvious_alternate(text)) return true;
    struct in_addr ipv4;
    struct in6_addr ipv6;
    if (inet_pton(AF_INET, text, &ipv4) == 1) {
        uint32_t value = ntohl(ipv4.s_addr);
        uint32_t first = value >> 24;
        if (first == 0 || first == 10 || first == 127 || first >= 224) return true;
        if ((value & 0xffc00000u) == 0x64400000u || (value & 0xffff0000u) == 0xa9fe0000u) return true;
        if ((value & 0xfff00000u) == 0xac100000u || (value & 0xffff0000u) == 0xc0a80000u) return true;
        if ((value & 0xffffff00u) == 0xc0000000u || (value & 0xffffff00u) == 0xc0000200u) return true;
        if ((value & 0xffffff00u) == 0xc0586300u || (value & 0xfffe0000u) == 0xc6120000u) return true;
        if ((value & 0xffffff00u) == 0xc6336400u || (value & 0xffffff00u) == 0xcb007100u) return true;
        return false;
    }
    if (inet_pton(AF_INET6, text, &ipv6) == 1) {
        uint16_t firstWord = ((uint16_t)ipv6.s6_addr[0] << 8) | ipv6.s6_addr[1];
        if (IN6_IS_ADDR_UNSPECIFIED(&ipv6) || IN6_IS_ADDR_LOOPBACK(&ipv6)) return true;
        if (IN6_IS_ADDR_V4MAPPED(&ipv6) || IN6_IS_ADDR_V4COMPAT(&ipv6)) return true;
        if ((ipv6.s6_addr[0] & 0xfe) == 0xfc || ipv6.s6_addr[0] == 0xff) return true;
        if ((firstWord & 0xffc0u) == 0xfe80u || (firstWord & 0xffc0u) == 0xfec0u) return true;
        if (firstWord == 0x2001u && ipv6.s6_addr[2] == 0x0du && ipv6.s6_addr[3] == 0xb8u) return true;
        return false;
    }
    return bp_http_numeric_alternate(text);
}

bool bp_mac_http_url_valid(NSString *urlString, NSURLComponents **out_components) {
    if (!out_components) return false;
    *out_components = NULL;
    NSURLComponents *components = [NSURLComponents componentsWithString:urlString];
    if (!components || ![components.scheme.lowercaseString isEqualToString:@"https"] || !components.host.length
        || !bp_http_host_text_valid(components.host)
        || components.user != nil || components.password != nil
        || components.percentEncodedUser.length || components.percentEncodedPassword.length
        || bp_http_host_forbidden(components.host)) return false;
    NSRange schemeEnd = [urlString rangeOfString:@"://"];
    if (schemeEnd.location != NSNotFound) {
        NSUInteger authorityStart = NSMaxRange(schemeEnd);
        NSCharacterSet *separators = [NSCharacterSet characterSetWithCharactersInString:@"/?#"];
        NSRange searchRange = NSMakeRange(authorityStart, urlString.length - authorityStart);
        NSUInteger authorityEnd = [urlString rangeOfCharacterFromSet:separators options:0 range:searchRange].location;
        if (authorityEnd == NSNotFound) authorityEnd = urlString.length;
        if ([[urlString substringWithRange:NSMakeRange(authorityStart, authorityEnd - authorityStart)] containsString:@"@"]) return false;
    }
    if (!components.URL) return false;
    *out_components = components;
    return true;
}
