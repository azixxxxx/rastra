#include "bp_win_internal.h"
#include <bcrypt.h>
#include <winhttp.h>
#include <winsock2.h>
#include <ws2tcpip.h>
#include <sddl.h>
#include <wchar.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct sockaddr_in sockaddr_in;
typedef struct sockaddr_in6 sockaddr_in6;
typedef IN6_ADDR BpIn6Addr;

static bool bp_http_private4(const uint8_t *ip) {
    return ip[0] == 0 || ip[0] == 10 || ip[0] == 127 || ip[0] >= 224 ||
        (ip[0] == 100 && ip[1] >= 64 && ip[1] <= 127) ||
        (ip[0] == 169 && ip[1] == 254) || (ip[0] == 172 && ip[1] >= 16 && ip[1] <= 31) ||
        (ip[0] == 192 && (ip[1] == 168 || ip[1] == 0)) ||
        (ip[0] == 198 && (ip[1] == 18 || ip[1] == 19));
}

static bool bp_http_safe_host(const wchar_t *host) {
    if (!_wcsicmp(host, L"localhost") || !_wcsicmp(host, L"localhost.localdomain")) return false;
    WSADATA wsa;
    bool wsa_ok = WSAStartup(MAKEWORD(2, 2), &wsa) == 0;
    if (!wsa_ok) return false;
    ADDRINFOW hints = {0}, *addresses = NULL;
    hints.ai_family = AF_UNSPEC; hints.ai_socktype = SOCK_STREAM;
    if (GetAddrInfoW(host, NULL, &hints, &addresses)) { WSACleanup(); return false; }
    bool safe = true;
    for (ADDRINFOW *item = addresses; item; item = item->ai_next) {
        if (item->ai_family == AF_INET) {
            const uint8_t *b = (const uint8_t *)&((const sockaddr_in *)item->ai_addr)->sin_addr;
            if (bp_http_private4(b)) { safe = false; break; }
        } else if (item->ai_family == AF_INET6) {
            const BpIn6Addr *ip = &((const sockaddr_in6 *)item->ai_addr)->sin6_addr;
            static const uint8_t zero[16] = {0}, loop[16] = {0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1};
            const uint8_t *b = ip->s6_bytes;
            if (!memcmp(b, zero, 16) || !memcmp(b, loop, 16) || (b[0] & 0xfe) == 0xfc ||
                (b[0] == 0xfe && (b[1] & 0x80) == 0x80) || b[0] == 0xff) {
                safe = false; break;
            }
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

static BpErr bp_http_map(DWORD err) {
    if (err == ERROR_WINHTTP_TIMEOUT) return BP_ERR_TIMEOUT;
    if (err == ERROR_WINHTTP_SECURE_FAILURE || err == ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED) return BP_ERR_PERMISSION;
    return err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND ? BP_ERR_NOT_FOUND : BP_ERR_IO;
}

static BpErr bp_http_write(HANDLE file, const uint8_t *data, size_t len) {
    while (len) {
        DWORD written = 0;
        DWORD chunk = (DWORD)(len > 65536u ? 65536u : len);
        if (!WriteFile(file, data, chunk, &written, NULL) || !written) return BP_ERR_IO;
        data += written; len -= written;
    }
    return BP_OK;
}

BpErr bp_host_http_download(const char *url, const char *dest_path, uint64_t max_bytes,
    uint32_t timeout_ms, const uint8_t *expected_sha256, uint8_t out_sha256[32], uint64_t *out_downloaded) {
    if (out_downloaded) *out_downloaded = 0;
    if (out_sha256) ZeroMemory(out_sha256, 32);
    if (!url || !dest_path || !*dest_path || !out_sha256 || !max_bytes ||
        max_bytes > BP_HOST_MAX_DOWNLOAD_BYTES || _strnicmp(url, "https://", 8u)) return BP_ERR_INVALID_ARG;
    wchar_t *wide_url = bp_win_utf8_to_wide(url);
    URL_COMPONENTS parts = {0}; parts.dwStructSize = sizeof(parts);
    parts.dwHostNameLength = (DWORD)-1; parts.dwUrlPathLength = (DWORD)-1; parts.dwExtraInfoLength = (DWORD)-1;
    parts.dwUserNameLength = (DWORD)-1; parts.dwPasswordLength = (DWORD)-1;
    if (!wide_url || !WinHttpCrackUrl(wide_url, 0, 0, &parts) || parts.nScheme != INTERNET_SCHEME_HTTPS ||
        parts.dwUserNameLength || parts.dwPasswordLength || !parts.dwHostNameLength ||
        parts.dwHostNameLength >= 256 || parts.dwUrlPathLength + parts.dwExtraInfoLength >= 8192 || !parts.nPort) {
        free(wide_url); return BP_ERR_INVALID_ARG;
    }
    wchar_t host[256] = {0}, path[8192] = {0};
    wmemcpy(host, parts.lpszHostName, parts.dwHostNameLength);
    if (parts.dwUrlPathLength) wmemcpy(path, parts.lpszUrlPath, parts.dwUrlPathLength);
    if (parts.dwExtraInfoLength) wmemcpy(path + parts.dwUrlPathLength, parts.lpszExtraInfo, parts.dwExtraInfoLength);
    if (!path[0]) path[0] = L'/';
    free(wide_url);
    if (!bp_http_safe_host(host)) return BP_ERR_INVALID_ARG;
    wchar_t *dest = bp_win_utf8_to_wide(dest_path);
    if (!dest) return BP_ERR_INVALID_ARG;
    size_t dest_len = wcslen(dest);
    wchar_t *temp = (wchar_t *)malloc((dest_len + 80u) * sizeof(wchar_t));
    if (!temp) { free(dest); return BP_ERR_INTERNAL; }
    swprintf_s(temp, dest_len + 80u, L"%s.%lu.%llu.tmp", dest, GetCurrentProcessId(), (unsigned long long)GetTickCount64());
    HANDLE token = NULL; DWORD token_bytes = 0; TOKEN_USER *user = NULL; LPWSTR sid = NULL;
    wchar_t sddl[320]; PSECURITY_DESCRIPTOR sd = NULL;
    if (OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) {
        GetTokenInformation(token, TokenUser, NULL, 0, &token_bytes);
        user = (TOKEN_USER *)malloc(token_bytes);
        if (user && GetTokenInformation(token, TokenUser, user, token_bytes, &token_bytes) &&
            ConvertSidToStringSidW(user->User.Sid, &sid)) {
            swprintf_s(sddl, 320, L"D:P(A;;FA;;;%s)", sid);
            ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, SDDL_REVISION_1, &sd, NULL);
        }
    }
    if (sid) LocalFree(sid); free(user); if (token) CloseHandle(token);
    SECURITY_ATTRIBUTES sa = { sizeof(sa), sd, FALSE };
    HANDLE file = CreateFileW(temp, GENERIC_WRITE, 0, &sa, CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY, NULL);
    if (sd) LocalFree(sd);
    if (file == INVALID_HANDLE_VALUE) { free(temp); free(dest); return bp_http_map(GetLastError()); }
    BpErr err = BP_ERR_IO;
    HINTERNET session = WinHttpOpen(L"Bloodpaper/1.0", WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    HINTERNET connect = session ? WinHttpConnect(session, host, parts.nPort, 0) : NULL;
    HINTERNET request = connect ? WinHttpOpenRequest(connect, L"GET", path, NULL, WINHTTP_NO_REFERER,
        WINHTTP_DEFAULT_ACCEPT_TYPES, WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH | WINHTTP_DISABLE_COOKIES) : NULL;
    BCRYPT_ALG_HANDLE alg = NULL; BCRYPT_HASH_HANDLE hash = NULL; PUCHAR object = NULL;
    DWORD object_len = 0, written = 0;
    bool crypto = BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, NULL, 0) >= 0;
    if (crypto) crypto = BCryptGetProperty(alg, BCRYPT_OBJECT_LENGTH, (PUCHAR)&object_len, sizeof(object_len), &written, 0) >= 0;
    if (crypto) object = (PUCHAR)malloc(object_len);
    if (crypto) crypto = object && BCryptCreateHash(alg, &hash, object, object_len, NULL, 0, 0) >= 0;
    uint32_t timeout = timeout_ms ? timeout_ms : 120000u;
    bool opts_ok = false;
    if (session && request) {
        DWORD redirect = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        DWORD logon = WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH;
#ifdef WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3
        DWORD protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
#else
        DWORD protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
#endif
        opts_ok = WinHttpSetTimeouts(request, timeout, timeout, timeout, timeout) &&
            WinHttpSetOption(session, WINHTTP_OPTION_REDIRECT_POLICY, &redirect, sizeof(redirect)) &&
            WinHttpSetOption(request, WINHTTP_OPTION_REDIRECT_POLICY, &redirect, sizeof(redirect)) &&
            WinHttpSetOption(request, WINHTTP_OPTION_AUTOLOGON_POLICY, &logon, sizeof(logon));
        (void)WinHttpSetOption(session, WINHTTP_OPTION_SECURE_PROTOCOLS, &protocols, sizeof(protocols));
    }
    DWORD status = 0, status_len = sizeof(status);
    uint8_t digest[32] = {0};
    uint64_t total = 0; uint8_t buffer[65536];
    bool sent = opts_ok && WinHttpSendRequest(request, NULL, 0, NULL, 0, 0, 0);
    bool received = sent && WinHttpReceiveResponse(request, NULL);
    bool queried = received && WinHttpQueryHeaders(request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
        NULL, &status, &status_len, (LPVOID)WINHTTP_NO_HEADER_INDEX);
    if (!queried) err = bp_http_map(GetLastError());
    else if (status >= 300 && status < 400) err = BP_ERR_UNSUPPORTED;
    else if (status == 404) err = BP_ERR_NOT_FOUND;
    else if (status == 401 || status == 403) err = BP_ERR_PERMISSION;
    else if (status != 200) err = BP_ERR_IO;
    else if (!crypto) err = BP_ERR_IO;
    else {
        err = BP_OK;
        DWORD length = 0, length_len = sizeof(length);
        bool has_length = WinHttpQueryHeaders(request, WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            NULL, &length, &length_len, WINHTTP_NO_HEADER_INDEX) != FALSE;
        if (has_length && (uint64_t)length > max_bytes) err = BP_ERR_TOO_LARGE;
        while (err == BP_OK) {
            DWORD got = 0;
            if (!WinHttpReadData(request, buffer, sizeof(buffer), &got)) { err = bp_http_map(GetLastError()); break; }
            if (!got) break;
            if ((uint64_t)got > max_bytes - total) { err = BP_ERR_TOO_LARGE; break; }
            if (BCryptHashData(hash, buffer, got, 0) < 0) { err = BP_ERR_IO; break; }
            err = bp_http_write(file, buffer, got);
            if (err != BP_OK) break;
            total += got;
        }
        if (err == BP_OK && has_length && total != (uint64_t)length) err = BP_ERR_IO;
        if (err == BP_OK && BCryptFinishHash(hash, digest, sizeof(digest), 0) < 0) err = BP_ERR_IO;
        if (err == BP_OK && expected_sha256 && memcmp(expected_sha256, digest, 32) != 0) err = BP_ERR_INTEGRITY;
        if (err == BP_OK && out_downloaded) *out_downloaded = total;
        if (err == BP_OK) memcpy(out_sha256, digest, 32);
    }
    if (hash) BCryptDestroyHash(hash); if (alg) BCryptCloseAlgorithmProvider(alg, 0); free(object);
    if (request) WinHttpCloseHandle(request); if (connect) WinHttpCloseHandle(connect);
    if (session) WinHttpCloseHandle(session);
    if (!CloseHandle(file)) err = BP_ERR_IO;
    if (err == BP_OK && !MoveFileExW(temp, dest, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) err = bp_http_map(GetLastError());
    if (err != BP_OK) DeleteFileW(temp);
    free(temp); free(dest);
    return err;
}
