#include "bp_mac_internal.h"
#include "bp_mac_http_policy.h"
#include <arpa/inet.h>
#include <netdb.h>
#include <netinet/in.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>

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

static bool bp_http_ipv4_forbidden(uint32_t value) {
    uint32_t first = value >> 24;
    if (first == 0 || first == 10 || first == 127 || first >= 224) return true;
    if ((value & 0xffc00000u) == 0x64400000u || (value & 0xffff0000u) == 0xa9fe0000u) return true;
    if ((value & 0xfff00000u) == 0xac100000u || (value & 0xffff0000u) == 0xc0a80000u) return true;
    if ((value & 0xffffff00u) == 0xc0000000u || (value & 0xffffff00u) == 0xc0000200u) return true;
    if ((value & 0xffffff00u) == 0xc0586300u || (value & 0xfffe0000u) == 0xc6120000u) return true;
    if ((value & 0xffffff00u) == 0xc6336400u || (value & 0xffffff00u) == 0xcb007100u) return true;
    return false;
}

static uint32_t bp_http_be32(const uint8_t *b) {
    return ((uint32_t)b[0] << 24) | ((uint32_t)b[1] << 16) | ((uint32_t)b[2] << 8) | (uint32_t)b[3];
}

static bool bp_http_ipv6_forbidden(const struct in6_addr *ipv6) {
    const uint8_t *b = ipv6->s6_addr;
    uint16_t firstWord = ((uint16_t)b[0] << 8) | b[1];
    if (IN6_IS_ADDR_UNSPECIFIED(ipv6) || IN6_IS_ADDR_LOOPBACK(ipv6)) return true;
    if (IN6_IS_ADDR_V4MAPPED(ipv6) || IN6_IS_ADDR_V4COMPAT(ipv6)) return true;
    if ((b[0] & 0xfe) == 0xfc || b[0] == 0xff) return true;
    if ((firstWord & 0xffc0u) == 0xfe80u || (firstWord & 0xffc0u) == 0xfec0u) return true;
    if (firstWord == 0x2001u && b[2] == 0x0du && b[3] == 0xb8u) return true;
    if (b[0] == 0x20 && b[1] == 0x02 && bp_http_ipv4_forbidden(bp_http_be32(b + 2))) return true;
    if (b[0] == 0x20 && b[1] == 0x01 && b[2] == 0 && b[3] == 0) {
        uint8_t teredo[4] = { (uint8_t)(b[12] ^ 0xffu), (uint8_t)(b[13] ^ 0xffu),
            (uint8_t)(b[14] ^ 0xffu), (uint8_t)(b[15] ^ 0xffu) };
        if (bp_http_ipv4_forbidden(bp_http_be32(teredo))) return true;
    }
    if (b[0] == 0x00 && b[1] == 0x64 && b[2] == 0xff && b[3] == 0x9b &&
        ((b[4] == 0 && b[5] == 0) || (b[4] == 0 && b[5] == 1)) &&
        b[6] == 0 && b[7] == 0 && b[8] == 0 && b[9] == 0 && b[10] == 0 && b[11] == 0 &&
        bp_http_ipv4_forbidden(bp_http_be32(b + 12))) return true;
    return false;
}

bool bp_mac_http_ip_forbidden(NSString *ipString) {
    if (!ipString.length) return true;
    NSString *s = ipString.lowercaseString;
    if (s.length >= 2 && [s hasPrefix:@"["] && [s hasSuffix:@"]"]) {
        s = [s substringWithRange:NSMakeRange(1, s.length - 2u)];
    }
    NSRange pct = [s rangeOfString:@"%"];
    if (pct.location != NSNotFound) s = [s substringToIndex:pct.location];
    const char *text = s.UTF8String;
    if (!text || !text[0]) return true;
    struct in_addr ipv4;
    if (inet_pton(AF_INET, text, &ipv4) == 1) return bp_http_ipv4_forbidden(ntohl(ipv4.s_addr));
    struct in6_addr ipv6;
    if (inet_pton(AF_INET6, text, &ipv6) == 1) return bp_http_ipv6_forbidden(&ipv6);
    return true;
}

static bool bp_http_host_forbidden(NSString *host) {
    NSString *lower = host.lowercaseString;
    while (lower.length && [lower hasSuffix:@"."]) lower = [lower substringToIndex:lower.length - 1u];
    if (lower.length == 0) return true;
    if ([lower isEqualToString:@"localhost"] || [lower hasSuffix:@".localhost"]
        || [lower isEqualToString:@"localhost.localdomain"]) return true;
    if ([lower containsString:@"%"]) return true;
    NSString *literal = lower.length >= 2 && [lower hasPrefix:@"["] && [lower hasSuffix:@"]"]
        ? [lower substringWithRange:NSMakeRange(1, lower.length - 2u)] : lower;
    const char *text = literal.UTF8String;
    if (bp_http_obvious_alternate(text)) return true;
    struct in_addr ipv4;
    struct in6_addr ipv6;
    if (inet_pton(AF_INET, text, &ipv4) == 1) return bp_http_ipv4_forbidden(ntohl(ipv4.s_addr));
    if (inet_pton(AF_INET6, text, &ipv6) == 1) return bp_http_ipv6_forbidden(&ipv6);
    return bp_http_numeric_alternate(text);
}

BpErr bp_mac_http_dns_safe(NSString *host) {
    if (!host.length || bp_http_host_forbidden(host)) return BP_ERR_INVALID_ARG;
    const char *h = host.UTF8String;
    if (!h || !h[0]) return BP_ERR_INVALID_ARG;
    struct addrinfo hints;
    memset(&hints, 0, sizeof(hints));
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    struct addrinfo *res = NULL;
    if (getaddrinfo(h, NULL, &hints, &res) != 0 || !res) return BP_ERR_IO;
    bool seen = false;
    BpErr err = BP_OK;
    for (struct addrinfo *it = res; it; it = it->ai_next) {
        if (it->ai_family == AF_INET) {
            seen = true;
            const struct sockaddr_in *s4 = (const struct sockaddr_in *)it->ai_addr;
            if (bp_http_ipv4_forbidden(ntohl(s4->sin_addr.s_addr))) { err = BP_ERR_INVALID_ARG; break; }
        } else if (it->ai_family == AF_INET6) {
            seen = true;
            const struct sockaddr_in6 *s6 = (const struct sockaddr_in6 *)it->ai_addr;
            if (bp_http_ipv6_forbidden(&s6->sin6_addr)) { err = BP_ERR_INVALID_ARG; break; }
        } else {
            err = BP_ERR_INVALID_ARG; break;
        }
    }
    freeaddrinfo(res);
    return (err == BP_OK && seen) ? BP_OK : (err != BP_OK ? err : BP_ERR_IO);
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
