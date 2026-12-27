#ifndef RASTRA_WIN_HTTP_POLICY_H
#define RASTRA_WIN_HTTP_POLICY_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <wchar.h>
#include "bp_host.h"

// Portable ABI v3.1 policy shared by the macOS and Windows transport TUs.
#define BP_HTTP_MAX_HEADERS 32u
#define BP_HTTP_MAX_RETRY_AFTER 3600u
#define BP_HTTP_MAX_HF_REDIRECTS 3u

static inline char bp_http_lower(char c) {
    return c >= 'A' && c <= 'Z' ? (char)(c + ('a' - 'A')) : c;
}

static inline bool bp_http_equal_ci(const char *a, const char *b) {
    while (*a && *b) {
        if (bp_http_lower(*a++) != bp_http_lower(*b++)) return false;
    }
    return *a == *b;
}

static inline bool bp_http_equal_ci_span(const char *a, const char *b, size_t len) {
    for (size_t i = 0; i < len; i++) {
        if (bp_http_lower(a[i]) != bp_http_lower(b[i])) return false;
    }
    return true;
}

static inline bool bp_http_host_is_hf_origin(const char *host) {
    if (!host) return false;
    static const char expected[] = "huggingface.co";
    size_t len = strlen(host), expected_len = sizeof(expected) - 1u;
    if (len && host[len - 1u] == '.') len--;
    return len == expected_len && bp_http_equal_ci_span(host, expected, len);
}

static inline bool bp_http_host_is_hf_cdn(const char *host) {
    if (!host) return false;
    static const char suffix[] = ".hf.co";
    size_t len = strlen(host), suffix_len = sizeof(suffix) - 1u;
    if (len && host[len - 1u] == '.') len--;
    if (len <= suffix_len || !bp_http_equal_ci_span(host + len - suffix_len, suffix, suffix_len)) return false;
    for (size_t i = 0; i < len; i++) {
        char c = host[i];
        bool ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '-' || c == '.';
        if (!ok || (c == '.' && (!i || i + 1u == len || host[i - 1u] == '.'))) return false;
    }
    size_t prefix_len = len - suffix_len;
    if (prefix_len >= 7u && bp_http_equal_ci_span(host, "cdn-lfs", 7u)) return true;
    if (prefix_len >= 10u && bp_http_equal_ci_span(host, "cas-bridge", 10u)) return true;
    if (prefix_len > 4u && bp_http_equal_ci_span(host + prefix_len - 4u, ".cdn", 4u)) return true;
    return false;
}

static inline bool bp_http_hf_redirect_allowed(const char *from_host, const char *to_scheme, const char *to_host) {
    if (!to_scheme || !bp_http_equal_ci(to_scheme, "https")) return false;
    bool from_hf = bp_http_host_is_hf_origin(from_host) || bp_http_host_is_hf_cdn(from_host);
    bool to_hf = bp_http_host_is_hf_origin(to_host) || bp_http_host_is_hf_cdn(to_host);
    return from_hf && to_hf;
}

static inline bool bp_http_header_strip_on_redirect(const char *name) {
    return name && (bp_http_equal_ci(name, "Authorization") || bp_http_equal_ci(name, "X-API-Key") ||
        bp_http_equal_ci(name, "Cookie"));
}

static inline bool bp_http_token_char(unsigned char c) {
    return (c >= '0' && c <= '9') || (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
        (c && strchr("!#$%&'*+-.^_`|~", c) != NULL);
}

static inline size_t bp_http_bounded_len(const char *text, size_t cap) {
    size_t length = 0;
    while (length < cap && text[length]) length++;
    return length;
}

// Validates the complete header array before any socket or file operation.
static inline bool bp_http_headers_valid(const BpHttpHeader *headers, uint32_t count) {
    if (count > BP_HTTP_MAX_HEADERS || (count && !headers)) return false;
    for (uint32_t i = 0; i < count; i++) {
        const char *name = headers[i].name;
        const char *value = headers[i].value;
        if (!name || !*name || !value || bp_http_bounded_len(name, 257u) > 256u || bp_http_bounded_len(value, 8193u) > 8192u) return false;
        bool known = bp_http_equal_ci(name, "Accept") || bp_http_equal_ci(name, "User-Agent") ||
            bp_http_equal_ci(name, "AIC-User-Agent") || bp_http_equal_ci(name, "X-API-Key");
        if (!known) return false;
        for (const unsigned char *p = (const unsigned char *)name; *p; p++) {
            if (!bp_http_token_char(*p)) return false;
        }
        for (const unsigned char *p = (const unsigned char *)value; *p; p++) {
            if ((*p < 0x20u && *p != '\t') || *p >= 0x7fu) return false;
        }
        for (uint32_t j = 0; j < i; j++) {
            if (bp_http_equal_ci(name, headers[j].name)) return false;
        }
    }
    return true;
}

static inline bool bp_http_api_key_pinned(const char *scheme, const char *host) {
    if (!scheme || !host || !bp_http_equal_ci(scheme, "https")) return false;
    size_t len = strlen(host);
    if (len && host[len - 1u] == '.') len--;
    if (len != 12u) return false;
    const char *expected = "wallhaven.cc";
    for (size_t i = 0; i < len; i++) {
        if (bp_http_lower(host[i]) != expected[i]) return false;
    }
    return true;
}

static inline bool bp_http_has_api_key(const BpHttpHeader *headers, uint32_t count) {
    for (uint32_t i = 0; i < count; i++) {
        if (bp_http_equal_ci(headers[i].name, "X-API-Key")) return true;
    }
    return false;
}

static inline uint32_t bp_http_parse_retry_after(const char *text) {
    if (!text) return 0;
    while (*text == ' ' || *text == '\t') text++;
    if (*text < '0' || *text > '9') return 0; // HTTP-date is deliberately not guessed.
    uint32_t value = 0;
    bool saturated = false;
    for (; *text >= '0' && *text <= '9'; text++) {
        if (!saturated) {
            if (value > BP_HTTP_MAX_RETRY_AFTER / 10u) { value = BP_HTTP_MAX_RETRY_AFTER; saturated = true; }
            else {
                value = value * 10u + (uint32_t)(*text - '0');
                if (value > BP_HTTP_MAX_RETRY_AFTER) { value = BP_HTTP_MAX_RETRY_AFTER; saturated = true; }
            }
        }
    }
    while (*text == ' ' || *text == '\t') text++;
    return *text ? 0 : value;
}

static inline BpErr bp_http_status_error(uint16_t status) {
    if (status >= 300u && status < 400u) return BP_ERR_UNSUPPORTED;
    if (status == 404u) return BP_ERR_NOT_FOUND;
    if (status == 401u || status == 403u) return BP_ERR_PERMISSION;
    if (status == 200u) return BP_OK;
    return BP_ERR_IO;
}

static inline int bp_http_hex_digit(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

// expected_sha256 is a 64-character hexadecimal digest, never a secret.
static inline bool bp_http_sha256_hex(const char *hex, uint8_t out[32]) {
    if (!hex || strlen(hex) != 64u) return false;
    for (uint32_t i = 0; i < 32u; i++) {
        int hi = bp_http_hex_digit(hex[i * 2u]);
        int lo = bp_http_hex_digit(hex[i * 2u + 1u]);
        if (hi < 0 || lo < 0) return false;
        out[i] = (uint8_t)((hi << 4) | lo);
    }
    return true;
}


bool bp_win_http_safe_host(const wchar_t *host);
bool bp_win_http_safe_ip_str(const wchar_t *ip_str);
#endif
