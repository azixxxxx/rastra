#include "bp_win_private.h"
#include "bp_win_http_policy.h"
#include <bcrypt.h>
#include <winhttp.h>
#include <sddl.h>
#include <wchar.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static volatile LONG g_http_tmp_seq = 0;

typedef struct BpHttpCbCtx {
    volatile LONG blocked;
} BpHttpCbCtx;

static void CALLBACK bp_http_status_cb(HINTERNET req, DWORD_PTR ctx_ptr, DWORD status,
    LPVOID info, DWORD info_len) {
    (void)req;
    if (status != WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER &&
        status != WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER) return;
    BpHttpCbCtx *ctx = (BpHttpCbCtx *)ctx_ptr;
    if (!ctx) return;
    wchar_t ip[128] = {0};
    if (info && info_len) {
        const wchar_t *src = (const wchar_t *)info;
        size_t lim = info_len < 127u ? (size_t)info_len : 127u, n = 0;
        while (n < lim && src[n]) { ip[n] = src[n]; n++; }
        ip[n] = 0;
    }
    if (!bp_win_http_safe_ip_str(ip)) InterlockedExchange(&ctx->blocked, 1);
}

static void bp_http_close_req(HINTERNET *req) {
    if (!req || !*req) return;
    HINTERNET h = *req; *req = NULL; WinHttpSetStatusCallback(h, NULL, 0, 0); WinHttpCloseHandle(h);
}

static bool bp_http_query_content_length(HINTERNET request, uint64_t *out_len) {
    wchar_t buf[32] = {0};
    DWORD bytes = sizeof(buf) - sizeof(wchar_t);
    if (!WinHttpQueryHeaders(request, WINHTTP_QUERY_CONTENT_LENGTH, NULL, buf, &bytes,
        WINHTTP_NO_HEADER_INDEX)) return false;
    const wchar_t *p = buf;
    while (*p == L' ' || *p == L'\t') p++;
    if (*p < L'0' || *p > L'9') return false;
    uint64_t v = 0;
    for (; *p >= L'0' && *p <= L'9'; p++) {
        uint64_t d = (uint64_t)(*p - L'0');
        if (v > (UINT64_MAX - d) / 10u) { *out_len = UINT64_MAX; return true; }
        v = v * 10u + d;
    }
    while (*p == L' ' || *p == L'\t') p++;
    if (*p) return false;
    *out_len = v; return true;
}

static BpErr bp_http_map(DWORD err) {
    if (err == ERROR_WINHTTP_TIMEOUT) return BP_ERR_TIMEOUT;
    if (err == ERROR_WINHTTP_SECURE_FAILURE || err == ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED) return BP_ERR_PERMISSION;
    return err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND ? BP_ERR_NOT_FOUND : BP_ERR_IO;
}

static BpErr bp_http_write(HANDLE file, const uint8_t *data, size_t len) {
    while (len) {
        DWORD written = 0, chunk = (DWORD)(len > 65536u ? 65536u : len);
        if (!WriteFile(file, data, chunk, &written, NULL) || !written) {
            fprintf(stderr, "rastra: http write failed: %lu\n", (unsigned long)GetLastError()); return BP_ERR_IO;
        }
        data += written; len -= written;
    }
    return BP_OK;
}

static bool bp_http_host_pinned(const wchar_t *host) {
    char utf8[256];
    if (!WideCharToMultiByte(CP_UTF8, 0, host, -1, utf8, sizeof(utf8), NULL, NULL)) return false;
    return bp_http_api_key_pinned("https", utf8);
}

static bool bp_http_copy_url_parts(const wchar_t *url, wchar_t *host, size_t host_cap,
    wchar_t *path, size_t path_cap, INTERNET_PORT *port) {
    URL_COMPONENTS parts = {0}; parts.dwStructSize = sizeof(parts);
    parts.dwHostNameLength = (DWORD)-1; parts.dwUrlPathLength = (DWORD)-1; parts.dwExtraInfoLength = (DWORD)-1;
    parts.dwUserNameLength = (DWORD)-1; parts.dwPasswordLength = (DWORD)-1;
    if (!WinHttpCrackUrl(url, 0, 0, &parts) || parts.nScheme != INTERNET_SCHEME_HTTPS ||
        parts.dwUserNameLength || parts.dwPasswordLength || !parts.dwHostNameLength ||
        parts.dwHostNameLength >= host_cap || parts.dwUrlPathLength + parts.dwExtraInfoLength >= path_cap || !parts.nPort) return false;
    wmemcpy(host, parts.lpszHostName, parts.dwHostNameLength); host[parts.dwHostNameLength] = 0;
    if (parts.dwUrlPathLength) wmemcpy(path, parts.lpszUrlPath, parts.dwUrlPathLength);
    if (parts.dwExtraInfoLength) wmemcpy(path + parts.dwUrlPathLength, parts.lpszExtraInfo, parts.dwExtraInfoLength);
    path[parts.dwUrlPathLength + parts.dwExtraInfoLength] = 0;
    if (!path[0]) path[0] = L'/';
    *port = parts.nPort; return true;
}

static bool bp_http_redirect_target(const wchar_t *from_host, const wchar_t *location,
    wchar_t *host, wchar_t *path, INTERNET_PORT *port) {
    wchar_t absolute[8456] = {0}; const wchar_t *url = location;
    if (location[0] == L'/') {
        if (swprintf_s(absolute, 8456, L"https://%ls%ls", from_host, location) < 0) return false;
        url = absolute;
    }
    if (!bp_http_copy_url_parts(url, host, 256u, path, 8192u, port)) return false;
    char from_utf8[256] = {0}, to_utf8[256] = {0};
    if (!WideCharToMultiByte(CP_UTF8, 0, from_host, -1, from_utf8, sizeof(from_utf8), NULL, NULL) ||
        !WideCharToMultiByte(CP_UTF8, 0, host, -1, to_utf8, sizeof(to_utf8), NULL, NULL) ||
        !bp_http_hf_redirect_allowed(from_utf8, "https", to_utf8) || !bp_win_http_safe_host(host)) return false;
    return true;
}

static bool bp_http_add_headers(HINTERNET request, const BpHttpHeader *headers, uint32_t count, bool strip_sensitive) {
    for (uint32_t i = 0; i < count; i++) {
        if (strip_sensitive && bp_http_header_strip_on_redirect(headers[i].name)) continue;
        wchar_t *name = bp_win_utf8_to_wide(headers[i].name);
        wchar_t *value = bp_win_utf8_to_wide(headers[i].value);
        if (!name || !value) {
            if (name) SecureZeroMemory(name, (wcslen(name) + 1u) * sizeof(wchar_t));
            if (value) SecureZeroMemory(value, (wcslen(value) + 1u) * sizeof(wchar_t));
            free(name); free(value); return false;
        }
        size_t name_len = wcslen(name), value_len = wcslen(value);
        size_t capacity = name_len + value_len + 5u;
        wchar_t *line = (wchar_t *)malloc(capacity * sizeof(wchar_t));
        if (!line) {
            SecureZeroMemory(name, (name_len + 1u) * sizeof(wchar_t));
            SecureZeroMemory(value, (value_len + 1u) * sizeof(wchar_t));
            free(name); free(value); return false;
        }
        memcpy(line, name, name_len * sizeof(wchar_t));
        line[name_len] = L':'; line[name_len + 1u] = L' ';
        memcpy(line + name_len + 2u, value, value_len * sizeof(wchar_t));
        line[name_len + value_len + 2u] = L'\r'; line[name_len + value_len + 3u] = L'\n';
        line[name_len + value_len + 4u] = 0;
        BOOL ok = WinHttpAddRequestHeaders(request, line, (DWORD)-1,
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE);
        SecureZeroMemory(line, capacity * sizeof(wchar_t));
        SecureZeroMemory(name, (name_len + 1u) * sizeof(wchar_t));
        SecureZeroMemory(value, (value_len + 1u) * sizeof(wchar_t));
        free(line); free(name); free(value);
        if (!ok) return false;
    }
    return true;
}

int32_t bp_host_http_download_ex(const char *url, const char *dest_path, uint64_t max_bytes,
    uint32_t timeout_ms, const char *expected_sha256, const BpHttpHeader *headers,
    uint32_t header_count, BpHttpResult *out_result) {
    if (out_result) ZeroMemory(out_result, sizeof(*out_result));
    if (!out_result) return BP_ERR_INVALID_ARG;
    out_result->err_code = BP_ERR_INVALID_ARG;
    uint8_t expected[32];
    bool has_expected = expected_sha256 != NULL;
    if (has_expected && !bp_http_sha256_hex(expected_sha256, expected)) return BP_ERR_INVALID_ARG;
    if (!url || !dest_path || !*dest_path || !max_bytes || max_bytes > BP_HOST_MAX_DOWNLOAD_BYTES ||
        _strnicmp(url, "https://", 8u) || !bp_http_headers_valid(headers, header_count)) return BP_ERR_INVALID_ARG;
    if (!bp_win_dll_ready(L"winhttp.dll") || !bp_win_dll_ready(L"ws2_32.dll") || !bp_win_dll_ready(L"bcrypt.dll")) {
        out_result->err_code = BP_ERR_UNSUPPORTED; return BP_ERR_UNSUPPORTED;
    }
    wchar_t *wide_url = bp_win_utf8_to_wide(url);
    wchar_t host[256] = {0}, path[8192] = {0}; INTERNET_PORT port = 0;
    if (!wide_url || !bp_http_copy_url_parts(wide_url, host, sizeof(host) / sizeof(host[0]),
        path, sizeof(path) / sizeof(path[0]), &port)) {
        free(wide_url); return BP_ERR_INVALID_ARG;
    }
    free(wide_url);
    if ((bp_http_has_api_key(headers, header_count) && !bp_http_host_pinned(host)) ||
        !bp_win_http_safe_host(host)) return BP_ERR_INVALID_ARG;
    wchar_t *dest = bp_win_utf8_to_wide(dest_path);
    if (!dest) return BP_ERR_INVALID_ARG;
    size_t dest_len = wcslen(dest);
    wchar_t *temp = (wchar_t *)malloc((dest_len + 80u) * sizeof(wchar_t));
    if (!temp) { free(dest); out_result->err_code = BP_ERR_INTERNAL; return BP_ERR_INTERNAL; }
    if (swprintf_s(temp, dest_len + 80u, L"%ls.%lu.%llu.%lu.tmp", dest, GetCurrentProcessId(),
        (unsigned long long)GetTickCount64(), (unsigned long)InterlockedIncrement(&g_http_tmp_seq)) < 0) {
        free(temp); free(dest); out_result->err_code = BP_ERR_INTERNAL; return BP_ERR_INTERNAL;
    }
    HANDLE token = NULL; DWORD token_bytes = 0; TOKEN_USER *user = NULL; LPWSTR sid = NULL;
    wchar_t sddl[320]; PSECURITY_DESCRIPTOR sd = NULL;
    if (OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) {
        GetTokenInformation(token, TokenUser, NULL, 0, &token_bytes);
        if (token_bytes > 0) user = (TOKEN_USER *)malloc(token_bytes);
        if (user && GetTokenInformation(token, TokenUser, user, token_bytes, &token_bytes) &&
            ConvertSidToStringSidW(user->User.Sid, &sid) &&
            swprintf_s(sddl, 320, L"D:P(A;;FA;;;%ls)", sid) > 0) {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, SDDL_REVISION_1, &sd, NULL);
        }
    }
    if (sid) LocalFree(sid); free(user); if (token) CloseHandle(token);
    if (!sd) {
        fprintf(stderr, "rastra: http temp file SD failed: %lu\n", (unsigned long)GetLastError());
        out_result->err_code = BP_ERR_PERMISSION; free(temp); free(dest); return BP_ERR_PERMISSION;
    }
    SECURITY_ATTRIBUTES sa = { sizeof(sa), sd, FALSE };
    HANDLE file = CreateFileW(temp, GENERIC_WRITE, 0, &sa, CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY, NULL);
    LocalFree(sd);
    if (file == INVALID_HANDLE_VALUE) { BpErr oe = bp_http_map(GetLastError()); out_result->err_code = oe; free(temp); free(dest); return oe; }
    BpErr err = BP_ERR_IO;
    HINTERNET session = WinHttpOpen(L"Rastra/1.1", WINHTTP_ACCESS_TYPE_NO_PROXY,
        WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    DWORD last_err = session ? 0 : GetLastError();
    bool session_ok = session != NULL;
    if (session_ok) {
        DWORD redirect = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
#ifdef WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3
        DWORD protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
#else
        DWORD protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
#endif
        bool tls_ok = WinHttpSetOption(session, WINHTTP_OPTION_SECURE_PROTOCOLS, &protocols, sizeof(protocols)) != FALSE;
#ifdef WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3
        if (!tls_ok && GetLastError() == ERROR_INVALID_PARAMETER) {
            DWORD tls12 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
            tls_ok = WinHttpSetOption(session, WINHTTP_OPTION_SECURE_PROTOCOLS, &tls12, sizeof(tls12)) != FALSE;
        }
#endif
        session_ok = tls_ok &&
            WinHttpSetOption(session, WINHTTP_OPTION_REDIRECT_POLICY, &redirect, sizeof(redirect)) != FALSE;
        if (!session_ok) last_err = GetLastError();
    }
    HINTERNET connect = NULL, request = NULL;
    BpHttpCbCtx cb_ctx = {0};
    BCRYPT_ALG_HANDLE alg = NULL; BCRYPT_HASH_HANDLE hash = NULL; PUCHAR object = NULL;
    DWORD object_len = 0, written = 0;
    bool crypto = BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, NULL, 0) >= 0;
    if (crypto) crypto = BCryptGetProperty(alg, BCRYPT_OBJECT_LENGTH, (PUCHAR)&object_len, sizeof(object_len), &written, 0) >= 0;
    if (crypto) object = (PUCHAR)malloc(object_len);
    if (crypto) crypto = object && BCryptCreateHash(alg, &hash, object, object_len, NULL, 0, 0) >= 0;
    uint32_t timeout = timeout_ms ? timeout_ms : 120000u;
    if (timeout > INT_MAX) timeout = INT_MAX;
    DWORD status = 0; bool queried = false; uint32_t hops = 0;
    if (session_ok) while (true) {
        status = 0; queried = false; bool opts_ok = false;
        cb_ctx.blocked = 0;
        connect = WinHttpConnect(session, host, port, 0);
        if (!connect) { last_err = GetLastError(); break; }
        request = WinHttpOpenRequest(connect, L"GET", path, NULL, WINHTTP_NO_REFERER,
            WINHTTP_DEFAULT_ACCEPT_TYPES, WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH);
        if (!request) { last_err = GetLastError(); break; }
        DWORD redirect = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        DWORD logon = WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH;
        DWORD disable_cookies = WINHTTP_DISABLE_COOKIES;
        DWORD_PTR ctx_val = (DWORD_PTR)&cb_ctx;
        opts_ok = WinHttpSetTimeouts(request, timeout, timeout, timeout, timeout) &&
            WinHttpSetOption(request, WINHTTP_OPTION_DISABLE_FEATURE, &disable_cookies, sizeof(disable_cookies)) &&
            WinHttpSetOption(request, WINHTTP_OPTION_REDIRECT_POLICY, &redirect, sizeof(redirect)) &&
            WinHttpSetOption(request, WINHTTP_OPTION_AUTOLOGON_POLICY, &logon, sizeof(logon)) &&
            WinHttpSetOption(request, WINHTTP_OPTION_CONTEXT_VALUE, &ctx_val, sizeof(ctx_val));
        if (opts_ok) opts_ok = bp_http_add_headers(request, headers, header_count, hops > 0);
        if (opts_ok) opts_ok = WinHttpSetStatusCallback(request, bp_http_status_cb,
            WINHTTP_CALLBACK_FLAG_CONNECT_TO_SERVER, 0) != WINHTTP_INVALID_STATUS_CALLBACK;
        if (!opts_ok) { last_err = GetLastError(); break; }
        bool sent = WinHttpSendRequest(request, NULL, 0, NULL, 0, 0, ctx_val) != FALSE;
        if (InterlockedCompareExchange(&cb_ctx.blocked, 0, 0) != 0) { last_err = ERROR_WINHTTP_SECURE_FAILURE; break; }
        bool received = sent && WinHttpReceiveResponse(request, NULL) != FALSE;
        if (InterlockedCompareExchange(&cb_ctx.blocked, 0, 0) != 0) { last_err = ERROR_WINHTTP_SECURE_FAILURE; break; }
        DWORD status_len = sizeof(status);
        queried = received && WinHttpQueryHeaders(request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            NULL, &status, &status_len, WINHTTP_NO_HEADER_INDEX);
        if (!queried) { last_err = GetLastError(); break; }
        bool is_redirect = status == 301 || status == 302 || status == 303 || status == 307 || status == 308;
        if (!is_redirect || hops >= BP_HTTP_MAX_HF_REDIRECTS) break;
        wchar_t location[8192] = {0}; DWORD location_len = sizeof(location);
        if (!WinHttpQueryHeaders(request, WINHTTP_QUERY_LOCATION, NULL, location, &location_len, WINHTTP_NO_HEADER_INDEX)) break;
        wchar_t next_host[256] = {0}, next_path[8192] = {0}; INTERNET_PORT next_port = 0;
        if (!bp_http_redirect_target(host, location, next_host, next_path, &next_port)) break;
        bp_http_close_req(&request); WinHttpCloseHandle(connect); connect = NULL;
        wmemcpy(host, next_host, wcslen(next_host) + 1u); wmemcpy(path, next_path, wcslen(next_path) + 1u);
        port = next_port; hops++;
    }
    uint8_t digest[32] = {0};
    uint64_t total = 0; uint8_t buffer[65536];
    if (queried) {
        out_result->http_status = (uint16_t)status;
        wchar_t retry[64] = {0}; DWORD retry_len = sizeof(retry);
        if (WinHttpQueryHeaders(request, WINHTTP_QUERY_CUSTOM, L"Retry-After", retry, &retry_len, WINHTTP_NO_HEADER_INDEX)) {
            char utf8[64] = {0};
            if (WideCharToMultiByte(CP_UTF8, 0, retry, -1, utf8, sizeof(utf8), NULL, NULL))
                out_result->retry_after_sec = bp_http_parse_retry_after(utf8);
        }
        err = bp_http_status_error(out_result->http_status);
    } else err = bp_http_map(last_err);
    if (queried && err == BP_OK && !crypto) err = BP_ERR_IO;
    if (queried && err == BP_OK) {
        uint64_t length = 0;
        bool has_length = bp_http_query_content_length(request, &length);
        if (has_length && length > max_bytes) err = BP_ERR_TOO_LARGE;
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
        if (err == BP_OK && has_length && total != length) err = BP_ERR_IO;
        if (err == BP_OK && BCryptFinishHash(hash, digest, sizeof(digest), 0) < 0) err = BP_ERR_IO;
        if (err == BP_OK && has_expected && memcmp(expected, digest, 32) != 0) err = BP_ERR_INTEGRITY;
    }
    if (hash) BCryptDestroyHash(hash); if (alg) BCryptCloseAlgorithmProvider(alg, 0); free(object);
    bp_http_close_req(&request); if (connect) WinHttpCloseHandle(connect);
    if (session) WinHttpCloseHandle(session);
    if (!CloseHandle(file)) { fprintf(stderr, "rastra: http file close failed: %lu\n", (unsigned long)GetLastError()); if (err == BP_OK) err = BP_ERR_IO; }
    if (err == BP_OK && !MoveFileExW(temp, dest, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) err = bp_http_map(GetLastError());
    if (err == BP_OK) {
        static const char hex[] = "0123456789abcdef";
        for (uint32_t i = 0; i < 32u; i++) { out_result->sha256_hex[i * 2u] = hex[digest[i] >> 4]; out_result->sha256_hex[i * 2u + 1u] = hex[digest[i] & 15u]; }
        out_result->bytes_written = total; out_result->err_code = BP_OK;
    } else {
        out_result->err_code = err;
        if (!DeleteFileW(temp) && GetLastError() != ERROR_FILE_NOT_FOUND)
            fprintf(stderr, "rastra: http temp cleanup failed: %lu\n", (unsigned long)GetLastError());
    }
    free(temp); free(dest); return err;
}
BpErr bp_host_http_download(const char *url, const char *dest_path, uint64_t max_bytes,
    uint32_t timeout_ms, const uint8_t *expected_sha256, uint8_t out_sha256[32], uint64_t *out_downloaded) {
    if (out_downloaded) *out_downloaded = 0;
    if (out_sha256) ZeroMemory(out_sha256, 32);
    if (!out_sha256) return BP_ERR_INVALID_ARG;
    static const char hex[] = "0123456789abcdef"; char expected[65];
    if (expected_sha256) {
        for (uint32_t i = 0; i < 32u; i++) { expected[i * 2u] = hex[expected_sha256[i] >> 4]; expected[i * 2u + 1u] = hex[expected_sha256[i] & 15u]; }
        expected[64] = 0;
    }
    BpHttpResult result = {0};
    BpErr err = bp_host_http_download_ex(url, dest_path, max_bytes, timeout_ms,
        expected_sha256 ? expected : NULL, NULL, 0, &result);
    uint8_t digest[32];
    if (err == BP_OK && bp_http_sha256_hex(result.sha256_hex, digest)) {
        memcpy(out_sha256, digest, 32u); if (out_downloaded) *out_downloaded = result.bytes_written;
    } else if (err == BP_OK) err = BP_ERR_INTERNAL;
    return err;
}
