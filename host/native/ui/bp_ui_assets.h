#ifndef RASTRA_UI_ASSETS_H
#define RASTRA_UI_ASSETS_H

#include <stdint.h>
#include <math.h>
#include "bp_ui.h"

// Shared deterministic 64x64 tileable blue-noise R8 grain generator.
// Golden FNV-1a over 4096 bytes: ff3d12f0 (verified Apple Clang 21 at -O0/-O2/-O3).
// Combines R2 low-discrepancy jitter with a toroidal 3x3 high-pass Laplacian
// pass and histogram rank normalization so grain has zero directional banding
// and stays byte-identical on macOS Metal and Windows 11 D3D11.
static inline uint32_t bp_ui_hash32(uint32_t x) {
    x ^= x >> 16;
    x *= 0x7feb352du;
    x ^= x >> 15;
    x *= 0x846ca68bu;
    x ^= x >> 16;
    return x;
}

static inline void bp_ui_generate_blue_noise_64(uint8_t out_r8[BP_UI_BLUENOISE_DIM * BP_UI_BLUENOISE_DIM]) {
    enum { N = BP_UI_BLUENOISE_DIM, TOTAL = N * N, BINS = 1024 };
    int32_t raw[TOTAL], hp[TOTAL];
    // Fixed-point R2 jitter plus integer hash noise. No floating-point or wrap-index vectorization.
#if defined(__clang__)
#pragma clang loop vectorize(disable)
#endif
    for (int y = 0; y < N; y++) {
#if defined(__clang__)
#pragma clang loop vectorize(disable)
#endif
        for (int x = 0; x < N; x++) {
            uint32_t h = bp_ui_hash32((uint32_t)(y * N + x) * 2654435761u + 0x9e3779b9u);
            uint32_t gx = (49492u * (uint32_t)x + 37359u * (uint32_t)y + 32768u) & 0xFFFFu;
            uint32_t gy = (49693u * (uint32_t)x + 54150u * (uint32_t)y + 32768u) & 0xFFFFu;
            raw[y * N + x] = (int32_t)(((h & 0xFFFFu) + gx + gy) / 2u);
        }
    }
    // Two toroidal high-pass iterations suppress low-frequency clumping.
    for (int pass = 0; pass < 2; pass++) {
#if defined(__clang__)
#pragma clang loop vectorize(disable)
#endif
        for (int y = 0; y < N; y++) {
#if defined(__clang__)
#pragma clang loop vectorize(disable)
#endif
            for (int x = 0; x < N; x++) {
                int32_t sum = 0;
                for (int dy = -1; dy <= 1; dy++) {
                    for (int dx = -1; dx <= 1; dx++) {
                        if (dx == 0 && dy == 0) continue;
                        int nx = (x + dx + N) & (N - 1), ny = (y + dy + N) & (N - 1);
                        int32_t wt = (dx == 0 || dy == 0) ? 9830 : 6554; // 0.15 / 0.10 in Q16
                        sum += (raw[ny * N + nx] * wt) / 65536;
                    }
                }
                hp[y * N + x] = raw[y * N + x] - sum;
            }
        }
        for (int i = 0; i < TOTAL; i++) raw[i] = hp[i];
    }
    int32_t lo = raw[0], hi = raw[0];
    for (int i = 1; i < TOTAL; i++) {
        if (raw[i] < lo) lo = raw[i];
        if (raw[i] > hi) hi = raw[i];
    }
    uint16_t hist[BINS] = {0};
    int32_t span = hi > lo ? hi - lo : 1;
    for (int i = 0; i < TOTAL; i++) {
        int b = (int)(((int64_t)(raw[i] - lo) * (BINS - 1) + span / 2) / span);
        if (b < 0) b = 0;
        if (b >= BINS) b = BINS - 1;
        hist[b]++;
    }
    uint32_t cdf[BINS], acc = 0;
    for (int b = 0; b < BINS; b++) {
        cdf[b] = acc + hist[b] / 2u;
        acc += hist[b];
    }
    for (int i = 0; i < TOTAL; i++) {
        int b = (int)(((int64_t)(raw[i] - lo) * (BINS - 1) + span / 2) / span);
        if (b < 0) b = 0;
        if (b >= BINS) b = BINS - 1;
        uint32_t v = (cdf[b] * 255u) / (uint32_t)(TOTAL - 1);
        out_r8[i] = (uint8_t)(v > 255u ? 255u : v);
    }
}

static inline uint32_t bp_ui_utf8_decode(const char *s, uint32_t len, uint32_t *pos) {
    if (!s || !pos || *pos >= len) return 0;
    const uint8_t *p = (const uint8_t *)s;
    uint32_t i = *pos;
    uint8_t b0 = p[i];
    if (b0 < 0x80u) { *pos = i + 1u; return (uint32_t)b0; }
    if (b0 >= 0xC2u && b0 <= 0xDFu && i + 1u < len) {
        uint8_t b1 = p[i + 1u];
        if ((b1 & 0xC0u) == 0x80u) {
            *pos = i + 2u;
            return ((uint32_t)(b0 & 0x1Fu) << 6) | (uint32_t)(b1 & 0x3Fu);
        }
    } else if (b0 >= 0xE0u && b0 <= 0xEFu && i + 2u < len) {
        uint8_t b1 = p[i + 1u], b2 = p[i + 2u];
        if ((b1 & 0xC0u) == 0x80u && (b2 & 0xC0u) == 0x80u) {
            uint32_t cp = ((uint32_t)(b0 & 0x0Fu) << 12) | ((uint32_t)(b1 & 0x3Fu) << 6) | (uint32_t)(b2 & 0x3Fu);
            if (cp >= 0x800u && !(cp >= 0xD800u && cp <= 0xDFFFu)) {
                *pos = i + 3u;
                return cp;
            }
        }
    } else if (b0 >= 0xF0u && b0 <= 0xF4u && i + 3u < len) {
        uint8_t b1 = p[i + 1u], b2 = p[i + 2u], b3 = p[i + 3u];
        if ((b1 & 0xC0u) == 0x80u && (b2 & 0xC0u) == 0x80u && (b3 & 0xC0u) == 0x80u) {
            uint32_t cp = ((uint32_t)(b0 & 0x07u) << 18) | ((uint32_t)(b1 & 0x3Fu) << 12)
                        | ((uint32_t)(b2 & 0x3Fu) << 6) | (uint32_t)(b3 & 0x3Fu);
            if (cp >= 0x10000u && cp <= 0x10FFFFu) {
                *pos = i + 4u;
                return cp;
            }
        }
    }
    uint32_t need = b0 >= 0xF0u && b0 <= 0xF4u ? 4u : b0 >= 0xE0u && b0 <= 0xEFu ? 3u :
        b0 >= 0xC2u && b0 <= 0xDFu ? 2u : 1u;
    uint32_t next = i + 1u;
    while (next < i + need && next < len && (p[next] & 0xC0u) == 0x80u) ++next;
    *pos = next;
    return 0xFFFDu;
}

static inline float bp_ui_clampf(float v, float lo, float hi) {
    if (!(v >= lo)) return lo; // maps NaN and < lo to lo
    if (v > hi) return hi;
    return v;
}

#endif // RASTRA_UI_ASSETS_H
