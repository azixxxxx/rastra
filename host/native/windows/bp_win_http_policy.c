#include "bp_win_private.h"
#include "bp_win_http_policy.h"
#include <winsock2.h>
#include <ws2tcpip.h>
#include <string.h>
#include <wchar.h>

static bool bp_http_private4(const uint8_t *ip) {
    return ip[0] == 0 || ip[0] == 10 || ip[0] == 127 || ip[0] >= 224 ||
        (ip[0] == 100 && ip[1] >= 64 && ip[1] <= 127) ||
        (ip[0] == 169 && ip[1] == 254) || (ip[0] == 172 && ip[1] >= 16 && ip[1] <= 31) ||
        (ip[0] == 192 && (ip[1] == 168 || ip[1] == 0)) ||
        (ip[0] == 198 && (ip[1] == 18 || ip[1] == 19));
}

static bool bp_http_private6(const uint8_t *b) {
    static const uint8_t zero[16] = {0}, loop[16] = {0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1};
    if (!memcmp(b, zero, 16) || !memcmp(b, loop, 16) || (b[0] & 0xfe) == 0xfc ||
        (b[0] == 0xfe && (b[1] & 0x80) == 0x80) || b[0] == 0xff) return true;
    if (b[0] == 0 && b[1] == 0 && b[2] == 0 && b[3] == 0 && b[4] == 0 && b[5] == 0 &&
        b[6] == 0 && b[7] == 0 && b[8] == 0 && b[9] == 0 &&
        ((b[10] == 0xff && b[11] == 0xff) || (b[10] == 0 && b[11] == 0)) &&
        bp_http_private4(b + 12)) return true;
    if (b[0] == 0x20 && b[1] == 0x02 && bp_http_private4(b + 2)) return true;
    if (b[0] == 0x20 && b[1] == 0x01 && b[2] == 0 && b[3] == 0) {
        uint8_t teredo[4] = { (uint8_t)(b[12] ^ 0xffu), (uint8_t)(b[13] ^ 0xffu),
            (uint8_t)(b[14] ^ 0xffu), (uint8_t)(b[15] ^ 0xffu) };
        if (bp_http_private4(teredo)) return true;
    }
    if (b[0] == 0x00 && b[1] == 0x64 && b[2] == 0xff && b[3] == 0x9b &&
        ((b[4] == 0 && b[5] == 0) || (b[4] == 0 && b[5] == 1)) &&
        b[6] == 0 && b[7] == 0 && b[8] == 0 && b[9] == 0 &&
        b[10] == 0 && b[11] == 0 && bp_http_private4(b + 12)) return true;
    return false;
}

bool bp_win_http_safe_ip_str(const wchar_t *ip_str) {
    if (!ip_str || !*ip_str || !bp_win_dll_ready(L"ws2_32.dll")) return false;
    while (*ip_str == L' ' || *ip_str == L'\t') ip_str++;
    wchar_t buf[128];
    size_t len = 0;
    if (*ip_str == L'[') {
        ip_str++;
        while (*ip_str && *ip_str != L']') {
            if (len + 1u >= sizeof(buf) / sizeof(buf[0]) || *ip_str == L'%') return false;
            buf[len++] = *ip_str++;
        }
        if (*ip_str != L']' || !len) return false;
        ip_str++;
        if (*ip_str == L':') {
            ip_str++;
            if (*ip_str < L'0' || *ip_str > L'9') return false;
            while (*ip_str >= L'0' && *ip_str <= L'9') ip_str++;
        }
        while (*ip_str == L' ' || *ip_str == L'\t') ip_str++;
        if (*ip_str) return false;
    } else {
        const wchar_t *p = ip_str;
        size_t colons = 0, dots = 0;
        for (; *p && *p != L' ' && *p != L'\t'; p++) {
            if (*p == L'%') return false;
            if (*p == L':') colons++;
            else if (*p == L'.') dots++;
        }
        const wchar_t *tail = p;
        while (*tail == L' ' || *tail == L'\t') tail++;
        if (*tail) return false;
        const wchar_t *end = p;
        if (colons == 1u && dots > 0u) {
            end = wcschr(ip_str, L':');
            if (!end) return false;
        }
        len = (size_t)(end - ip_str);
        if (!len || len >= sizeof(buf) / sizeof(buf[0])) return false;
        wmemcpy(buf, ip_str, len);
    }
    buf[len] = 0;
    IN_ADDR v4;
    if (InetPtonW(AF_INET, buf, &v4) == 1) return !bp_http_private4((const uint8_t *)&v4);
    IN6_ADDR v6;
    if (InetPtonW(AF_INET6, buf, &v6) == 1) return !bp_http_private6(v6.s6_addr);
    return false;
}

bool bp_win_http_safe_host(const wchar_t *host) {
    if (!host || !*host || !bp_win_dll_ready(L"ws2_32.dll")) return false;
    size_t hlen = wcslen(host);
    if (hlen > 0 && host[hlen - 1u] == L'.') hlen--;
    if (!hlen || (hlen == 9u && !_wcsnicmp(host, L"localhost", 9u)) ||
        (hlen > 10u && !_wcsnicmp(host + hlen - 10u, L".localhost", 10u)) ||
        (hlen == 21u && !_wcsnicmp(host, L"localhost.localdomain", 21u))) return false;
    WSADATA wsa;
    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0) return false;
    ADDRINFOW hints = {0}, *addresses = NULL;
    hints.ai_family = AF_UNSPEC; hints.ai_socktype = SOCK_STREAM;
    if (GetAddrInfoW(host, NULL, &hints, &addresses)) { WSACleanup(); return false; }
    bool safe = true, seen = false;
    for (ADDRINFOW *item = addresses; item; item = item->ai_next) {
        if (item->ai_family == AF_INET) {
            seen = true;
            const uint8_t *b = (const uint8_t *)&((const struct sockaddr_in *)item->ai_addr)->sin_addr;
            if (bp_http_private4(b)) { safe = false; break; }
        } else if (item->ai_family == AF_INET6) {
            seen = true;
            const IN6_ADDR *ip = &((const struct sockaddr_in6 *)item->ai_addr)->sin6_addr;
            if (bp_http_private6(ip->s6_addr)) { safe = false; break; }
        } else {
            safe = false; break;
        }
    }
    FreeAddrInfoW(addresses);
    WSACleanup();
    return safe && seen;
}
