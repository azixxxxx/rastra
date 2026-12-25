#ifndef BLOODPAPER_UI_ASSETS_H
#define BLOODPAPER_UI_ASSETS_H

#include <stdint.h>
#include <math.h>
#include "bp_ui.h"

// Shared deterministic 64x64 tileable blue-noise R8 grain generator.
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
    enum { N = BP_UI_BLUENOISE_DIM, TOTAL = N * N };
    float raw[TOTAL];
    float hp[TOTAL];
    // Initial white noise + interleaved gradient noise hybrid.
    for (int y = 0; y < N; y++) {
        for (int x = 0; x < N; x++) {
            uint32_t h = bp_ui_hash32((uint32_t)(y * N + x) * 2654435761u + 0x9e3779b9u);
            float w = (float)(h & 0xFFFFu) / 65535.0f;
            float ign = fmodf(52.9829189f * fmodf(0.06711056f * (float)x + 0.00583715f * (float)y, 1.0f), 1.0f);
            raw[y * N + x] = 0.5f * w + 0.5f * ign;
        }
    }
    // Two toroidal high-pass iterations suppress low-frequency clumping.
    for (int pass = 0; pass < 2; pass++) {
        for (int y = 0; y < N; y++) {
            for (int x = 0; x < N; x++) {
                float sum = 0.0f;
                for (int dy = -1; dy <= 1; dy++) {
                    for (int dx = -1; dx <= 1; dx++) {
                        if (dx == 0 && dy == 0) continue;
                        int nx = (x + dx + N) & (N - 1);
                        int ny = (y + dy + N) & (N - 1);
                        float wt = (dx == 0 || dy == 0) ? 0.15f : 0.10f;
                        sum += raw[ny * N + nx] * wt;
                    }
                }
                hp[y * N + x] = raw[y * N + x] - sum;
            }
        }
        for (int i = 0; i < TOTAL; i++) raw[i] = hp[i];
    }
    // Uniform rank normalization (mean ~127.5) without heap allocation:
    // map raw values via a 1024-bin histogram CDF into [0..255].
    float lo = raw[0], hi = raw[0];
    for (int i = 1; i < TOTAL; i++) {
        if (raw[i] < lo) lo = raw[i];
        if (raw[i] > hi) hi = raw[i];
    }
    enum { BINS = 1024 };
    uint16_t hist[BINS] = {0};
    float span = (hi > lo) ? (hi - lo) : 1.0f;
    for (int i = 0; i < TOTAL; i++) {
        int b = (int)(((raw[i] - lo) / span) * (float)(BINS - 1) + 0.5f);
        if (b < 0) b = 0;
        if (b >= BINS) b = BINS - 1;
        hist[b]++;
    }
    uint32_t cdf[BINS];
    uint32_t acc = 0;
    for (int b = 0; b < BINS; b++) {
        cdf[b] = acc + hist[b] / 2u;
        acc += hist[b];
    }
    for (int i = 0; i < TOTAL; i++) {
        int b = (int)(((raw[i] - lo) / span) * (float)(BINS - 1) + 0.5f);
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
    *pos = i + 1u;
    return 0xFFFDu;
}

static inline float bp_ui_clampf(float v, float lo, float hi) {
    if (!(v >= lo)) return lo; // maps NaN and < lo to lo
    if (v > hi) return hi;
    return v;
}

#endif // BLOODPAPER_UI_ASSETS_H
