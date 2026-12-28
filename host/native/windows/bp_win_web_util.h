#ifndef RASTRA_WIN_WEB_UTIL_H
#define RASTRA_WIN_WEB_UTIL_H
#include "bp_win_internal.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wctype.h>

static bool bp_web_valid_pv(const wchar_t *s) {
    if (!s || !*s) return false;
    for (; *s; s++) if (!((*s >= L'0' && *s <= L'9') || *s == L'.')) return false;
    return true;
}

static bool bp_web_parse_origin(const wchar_t *uri, wchar_t *scheme, size_t scap,
    wchar_t *host, size_t hcap, int *port) {
    if (!uri) return false;
    const wchar_t *p = NULL;
    if (!_wcsnicmp(uri, L"https://", 8)) { wcscpy_s(scheme, scap, L"https"); *port = 443; p = uri + 8; }
    else if (!_wcsnicmp(uri, L"http://", 7)) { wcscpy_s(scheme, scap, L"http"); *port = 80; p = uri + 7; }
    else return false;
    const wchar_t *end = p;
    while (*end && *end != L'/' && *end != L'?' && *end != L'#') {
        if (*end == L'@' || *end == L'\\' || *end <= 0x20) return false;
        end++;
    }
    const wchar_t *colon = NULL;
    for (const wchar_t *q = p; q < end; q++) if (*q == L':') { if (colon) return false; colon = q; }
    size_t hlen = (size_t)((colon ? colon : end) - p);
    if (!hlen || hlen >= hcap) return false;
    for (size_t i = 0; i < hlen; i++) host[i] = (wchar_t)towlower(p[i]);
    host[hlen] = 0;
    if (colon) {
        if (colon + 1 >= end || end - (colon + 1) > 5) return false;
        int pv = 0;
        for (const wchar_t *q = colon + 1; q < end; q++) {
            if (*q < L'0' || *q > L'9') return false;
            pv = pv * 10 + (*q - L'0');
        }
        if (pv < 1 || pv > 65535) return false;
        *port = pv;
    }
    return true;
}

static wchar_t *bp_web_build_props_js(const char *json) {
    int wlen = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, json, -1, NULL, 0);
    if (wlen <= 0) return NULL;
    wchar_t *wsrc = (wchar_t *)malloc((size_t)wlen * sizeof(wchar_t));
    if (!wsrc) return NULL;
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, json, -1, wsrc, wlen);
    size_t cap = (size_t)wlen * 6u + 300u, n = 0;
    wchar_t *js = (wchar_t *)calloc(cap, sizeof(wchar_t));
    if (!js) { free(wsrc); return NULL; }
    #define BP_PUT(s) do { const wchar_t *z = (s); while (*z && n + 2 < cap) js[n++] = *z++; } while (0)
    BP_PUT(L"(function(){try{var p=JSON.parse('");
    for (int i = 0; wsrc[i] && n + 10 < cap; i++) {
        wchar_t c = wsrc[i];
        if (c == L'\\' || c == L'\'' || c == L'"') { js[n++] = L'\\'; js[n++] = c; }
        else if (c == L'\n') BP_PUT(L"\\n"); else if (c == L'\r') BP_PUT(L"\\r");
        else if (c == L'\t') BP_PUT(L"\\t"); else if (c == L'<') BP_PUT(L"\\u003c");
        else if (c == L'>') BP_PUT(L"\\u003e"); else if (c == L'&') BP_PUT(L"\\u0026");
        else if (c == 0x2028) BP_PUT(L"\\u2028"); else if (c == 0x2029) BP_PUT(L"\\u2029");
        else if (c < 0x20) { wchar_t esc[7]; swprintf(esc, 7, L"\\u%04x", (unsigned)c); BP_PUT(esc); }
        else js[n++] = c;
    }
    BP_PUT(L"');window.__BP_PROPS__=p;window.__RASTRA_PROPS__=p;"
        L"window.__BLOODPAPER_PROPS__=p;window.__bpProps=p;"
        L"var l=window.wallpaperPropertyListener;"
        L"if(l&&typeof l.applyUserProperties==='function'){l.applyUserProperties(p);}}"
        L"catch(_){}})();");
    js[n] = 0; free(wsrc); return js;
    #undef BP_PUT
}

static const wchar_t *bp_web_pause_js(bool paused) {
    return paused
        ? L"(function(){window.__BP_PAUSED__=true;window.__RASTRA_PAUSED__=true;"
          L"window.__BLOODPAPER_PAUSED__=true;var l=window.wallpaperPropertyListener;"
          L"if(l&&typeof l.setPaused==='function')l.setPaused(true);})();"
        : L"(function(){window.__BP_PAUSED__=false;window.__RASTRA_PAUSED__=false;"
          L"window.__BLOODPAPER_PAUSED__=false;var l=window.wallpaperPropertyListener;"
          L"if(l&&typeof l.setPaused==='function')l.setPaused(false);})();";
}

static bool bp_web_encode_file_uri(const wchar_t *full, char *out, size_t cap) {
    const wchar_t *src = !_wcsnicmp(full, L"\\\\?\\", 4) ? full + 4 : full;
    char utf8[BP_WIN_MAX_PATH];
    if (WideCharToMultiByte(CP_UTF8, 0, src, -1, utf8, (int)sizeof(utf8), NULL, NULL) <= 0) return false;
    static const char hex[] = "0123456789ABCDEF";
    char uri[BP_WIN_MAX_PATH * 3u + 16u]; size_t k = 8u; memcpy(uri, "file:///", 8u);
    int i = utf8[0] == '/' ? 1 : 0;
    for (; utf8[i] && k + 4u < sizeof(uri); i++) {
        unsigned char c = (unsigned char)utf8[i]; if (c == '\\') c = '/';
        bool safe = (c>='a'&&c<='z')||(c>='A'&&c<='Z')||(c>='0'&&c<='9')||c=='/'||c==':'||c=='-'||c=='_'||c=='.'||c=='~';
        if (safe) uri[k++] = (char)c; else { uri[k++] = '%'; uri[k++] = hex[c >> 4]; uri[k++] = hex[c & 15u]; }
    }
    uri[k] = 0;
    if (utf8[i] || k >= cap) return false;
    bp_win_copy_cstr(out, cap, uri);
    return true;
}

static bool bp_web_under_root(const wchar_t *canonical, const wchar_t *root) {
    size_t rn = wcslen(root);
    if (!rn || _wcsnicmp(canonical, root, rn) != 0) return false;
    return root[rn - 1u] == L'\\' || canonical[rn] == L'\\' || canonical[rn] == 0;
}

static HANDLE bp_web_open_browser_proc(UINT32 pid) {
    if (!pid) return NULL;
    HANDLE proc = OpenProcess(SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, (DWORD)pid);
    if (!proc) return NULL;
    wchar_t img[BP_WIN_MAX_PATH];
    DWORD len = BP_WIN_MAX_PATH;
    static const wchar_t suffix[] = L"\\msedgewebview2.exe";
    const size_t slen = (sizeof(suffix) / sizeof(suffix[0])) - 1u;
    if (!QueryFullProcessImageNameW(proc, 0, img, &len) || len < slen ||
        _wcsicmp(img + len - slen, suffix) != 0) {
        CloseHandle(proc);
        return NULL;
    }
    return proc;
}

static void bp_web_wait_browser_exit(HANDLE *proc) {
    if (!proc || !*proc) return;
    DWORD wr = WaitForSingleObject(*proc, 3000u);
    if (wr == WAIT_FAILED) {
        fprintf(stderr, "rastra: WebView2 browser wait failed: %lu\n", (unsigned long)GetLastError());
    } else if (wr == WAIT_TIMEOUT) {
        fprintf(stderr, "rastra: WebView2 browser process lingered after Close; terminating\n");
        if (!TerminateProcess(*proc, 0)) {
            fprintf(stderr, "rastra: WebView2 terminate failed: %lu\n", (unsigned long)GetLastError());
        } else if (WaitForSingleObject(*proc, 1000u) != WAIT_OBJECT_0) {
            fprintf(stderr, "rastra: WebView2 post-terminate wait failed: %lu\n", (unsigned long)GetLastError());
        }
    }
    CloseHandle(*proc);
    *proc = NULL;
}
#endif
