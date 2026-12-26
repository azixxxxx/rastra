#include "bp_win_internal.h"
#include <winsock2.h>
#include <ws2tcpip.h>
#include <string.h>

static bool bp_http_private4(const uint8_t *ip) {
    return ip[0] == 0 || ip[0] == 10 || ip[0] == 127 || ip[0] >= 224 ||
        (ip[0] == 100 && ip[1] >= 64 && ip[1] <= 127) ||
        (ip[0] == 169 && ip[1] == 254) || (ip[0] == 172 && ip[1] >= 16 && ip[1] <= 31) ||
        (ip[0] == 192 && (ip[1] == 168 || ip[1] == 0)) ||
        (ip[0] == 198 && (ip[1] == 18 || ip[1] == 19));
}

bool bp_win_http_safe_host(const wchar_t *host) {
    if (!_wcsicmp(host, L"localhost") || !_wcsicmp(host, L"localhost.localdomain")) return false;
    WSADATA wsa;
    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0) return false;
    ADDRINFOW hints = {0}, *addresses = NULL;
    hints.ai_family = AF_UNSPEC; hints.ai_socktype = SOCK_STREAM;
    if (GetAddrInfoW(host, NULL, &hints, &addresses)) { WSACleanup(); return false; }
    bool safe = true;
    for (ADDRINFOW *item = addresses; item; item = item->ai_next) {
        if (item->ai_family == AF_INET) {
            const uint8_t *b = (const uint8_t *)&((const struct sockaddr_in *)item->ai_addr)->sin_addr;
            if (bp_http_private4(b)) { safe = false; break; }
        } else if (item->ai_family == AF_INET6) {
            const IN6_ADDR *ip = &((const struct sockaddr_in6 *)item->ai_addr)->sin6_addr;
            static const uint8_t zero[16] = {0}, loop[16] = {0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1};
            const uint8_t *b = ip->s6_addr;
            if (!memcmp(b, zero, 16) || !memcmp(b, loop, 16) || (b[0] & 0xfe) == 0xfc ||
                (b[0] == 0xfe && (b[1] & 0x80) == 0x80) || b[0] == 0xff) { safe = false; break; }
            if (b[0] == 0 && b[1] == 0 && b[2] == 0 && b[3] == 0 && b[4] == 0 && b[5] == 0 && b[6] == 0 && b[7] == 0 &&
                b[8] == 0 && b[9] == 0 && ((b[10] == 0xff && b[11] == 0xff) || (b[10] == 0 && b[11] == 0)) &&
                bp_http_private4(b + 12)) { safe = false; break; }
            if ((b[0] == 0x20 && b[1] == 0x02 && bp_http_private4(b + 2)) ||
                (b[0] == 0x00 && b[1] == 0x64 && b[2] == 0xff && b[3] == 0x9b &&
                 b[4] == 0 && b[5] == 0 && b[6] == 0 && b[7] == 0 && b[8] == 0 && b[9] == 0 && b[10] == 0 && b[11] == 0 &&
                 bp_http_private4(b + 12))) { safe = false; break; }
        }
    }
    FreeAddrInfoW(addresses);
    WSACleanup();
    return safe;
}
