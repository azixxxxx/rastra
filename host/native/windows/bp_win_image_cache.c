#include "bp_win_private.h"
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define BP_IMG_CACHE_SLOTS 2u
#define BP_IMG_CACHE_MAX_BYTES (64ULL * 1024ULL * 1024ULL)

typedef struct BpWinImageSlot {
    wchar_t *path;
    uint64_t file_size, mtime, used_seq;
    uint32_t target_w, target_h;
    int32_t scale_mode, width, height;
    size_t bytes;
    uint8_t *pixels;
} BpWinImageSlot;

static SRWLOCK g_img_cache_lock = SRWLOCK_INIT;
static BpWinImageSlot g_img_cache[BP_IMG_CACHE_SLOTS];
static uint64_t g_img_cache_bytes, g_img_cache_seq;

static wchar_t *bp_img_cache_norm_stat(const char *path, uint64_t *out_size, uint64_t *out_mtime) {
    if (!path || !*path) return NULL;
    wchar_t *wide = bp_win_utf8_to_wide(path);
    if (!wide) return NULL;
    DWORD need = GetFullPathNameW(wide, 0, NULL, NULL);
    wchar_t *full = need ? (wchar_t *)malloc((size_t)need * sizeof(wchar_t)) : NULL;
    DWORD got = full ? GetFullPathNameW(wide, need, full, NULL) : 0u;
    free(wide);
    if (!full || !got || got >= need) { free(full); return NULL; }
    WIN32_FILE_ATTRIBUTE_DATA fad;
    if (!GetFileAttributesExW(full, GetFileExInfoStandard, &fad) ||
        (fad.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0) {
        free(full); return NULL;
    }
    *out_size = ((uint64_t)fad.nFileSizeHigh << 32) | (uint64_t)fad.nFileSizeLow;
    *out_mtime = ((uint64_t)fad.ftLastWriteTime.dwHighDateTime << 32) |
        (uint64_t)fad.ftLastWriteTime.dwLowDateTime;
    return full;
}

static void bp_img_cache_clear_slot(BpWinImageSlot *s) {
    if (s->pixels && g_img_cache_bytes >= (uint64_t)s->bytes) g_img_cache_bytes -= (uint64_t)s->bytes;
    free(s->path); free(s->pixels);
    ZeroMemory(s, sizeof(*s));
}

bool bp_win_image_cache_stat(const char *path, uint64_t *out_size, uint64_t *out_mtime) {
    if (!out_size || !out_mtime) return false;
    *out_size = 0; *out_mtime = 0;
    wchar_t *full = bp_img_cache_norm_stat(path, out_size, out_mtime);
    if (!full) return false;
    free(full);
    return true;
}

bool bp_win_image_cache_get(const char *path, uint32_t target_w, uint32_t target_h,
    int32_t scale_mode, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height) {
    if (!out_pixels || !out_width || !out_height) return false;
    *out_pixels = NULL;
    uint64_t file_size = 0, mtime = 0;
    wchar_t *full = bp_img_cache_norm_stat(path, &file_size, &mtime);
    if (!full) return false;
    bool hit = false;
    AcquireSRWLockExclusive(&g_img_cache_lock);
    for (uint32_t i = 0; i < BP_IMG_CACHE_SLOTS; i++) {
        BpWinImageSlot *s = &g_img_cache[i];
        if (s->pixels && s->path && s->file_size == file_size && s->mtime == mtime &&
            s->target_w == target_w && s->target_h == target_h &&
            s->scale_mode == scale_mode && _wcsicmp(s->path, full) == 0) {
            uint8_t *copy = (uint8_t *)malloc(s->bytes);
            if (copy) {
                memcpy(copy, s->pixels, s->bytes);
                *out_pixels = copy; *out_width = s->width; *out_height = s->height;
                s->used_seq = ++g_img_cache_seq;
                hit = true;
            }
            break;
        }
    }
    ReleaseSRWLockExclusive(&g_img_cache_lock);
    free(full);
    return hit;
}

void bp_win_image_cache_put(const char *path, uint32_t target_w, uint32_t target_h,
    int32_t scale_mode, uint64_t expected_size, uint64_t expected_mtime,
    const uint8_t *pixels, int32_t width, int32_t height) {
    if (!pixels || width <= 0 || height <= 0 ||
        (uint32_t)width > BP_WIN_MAX_TEXTURE_DIM || (uint32_t)height > BP_WIN_MAX_TEXTURE_DIM) return;
    uint64_t bytes64 = (uint64_t)(uint32_t)width * (uint64_t)(uint32_t)height * 4ULL;
    if (!bytes64 || bytes64 > BP_IMG_CACHE_MAX_BYTES || bytes64 > (uint64_t)SIZE_MAX) return;
    uint64_t file_size = 0, mtime = 0;
    wchar_t *full = bp_img_cache_norm_stat(path, &file_size, &mtime);
    if (!full) return;
    if (file_size != expected_size || mtime != expected_mtime) { free(full); return; }
    uint8_t *copy = (uint8_t *)malloc((size_t)bytes64);
    if (!copy) { free(full); return; }
    memcpy(copy, pixels, (size_t)bytes64);
    AcquireSRWLockExclusive(&g_img_cache_lock);
    for (uint32_t i = 0; i < BP_IMG_CACHE_SLOTS; i++) {
        BpWinImageSlot *s = &g_img_cache[i];
        if (s->path && s->target_w == target_w && s->target_h == target_h &&
            s->scale_mode == scale_mode && _wcsicmp(s->path, full) == 0) bp_img_cache_clear_slot(s);
    }
    while (g_img_cache_bytes + bytes64 > BP_IMG_CACHE_MAX_BYTES) {
        uint32_t victim = BP_IMG_CACHE_SLOTS;
        for (uint32_t i = 0; i < BP_IMG_CACHE_SLOTS; i++) {
            if (g_img_cache[i].pixels &&
                (victim == BP_IMG_CACHE_SLOTS || g_img_cache[i].used_seq < g_img_cache[victim].used_seq))
                victim = i;
        }
        if (victim == BP_IMG_CACHE_SLOTS) break;
        bp_img_cache_clear_slot(&g_img_cache[victim]);
    }
    uint32_t dst = BP_IMG_CACHE_SLOTS;
    for (uint32_t i = 0; i < BP_IMG_CACHE_SLOTS; i++) {
        if (!g_img_cache[i].pixels) { dst = i; break; }
        if (dst == BP_IMG_CACHE_SLOTS || g_img_cache[i].used_seq < g_img_cache[dst].used_seq) dst = i;
    }
    if (g_img_cache[dst].pixels) bp_img_cache_clear_slot(&g_img_cache[dst]);
    g_img_cache[dst] = (BpWinImageSlot){
        .path = full, .file_size = file_size, .mtime = mtime, .used_seq = ++g_img_cache_seq,
        .target_w = target_w, .target_h = target_h, .scale_mode = scale_mode,
        .width = width, .height = height, .bytes = (size_t)bytes64, .pixels = copy,
    };
    g_img_cache_bytes += bytes64;
    ReleaseSRWLockExclusive(&g_img_cache_lock);
}

void bp_win_image_cache_trim(void) {
    AcquireSRWLockExclusive(&g_img_cache_lock);
    for (uint32_t i = 0; i < BP_IMG_CACHE_SLOTS; i++) bp_img_cache_clear_slot(&g_img_cache[i]);
    g_img_cache_bytes = 0;
    ReleaseSRWLockExclusive(&g_img_cache_lock);
}
