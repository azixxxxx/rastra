#ifndef RASTRA_WIN_STATIC_PIXELS_H
#define RASTRA_WIN_STATIC_PIXELS_H
#include "bp_host.h"
#include <math.h>
#include <string.h>

// The WIC decoder has already applied orientation and downsampling. Match the
// image shader's pixel centers for a second monitor, crop or upscale.
static inline void bp_static_pixels(uint8_t *dst, int w, int h, const uint8_t *src, int sw, int sh, int mode) {
    if (!dst || !src || w <= 0 || h <= 0 || sw <= 0 || sh <= 0) return;
    if (sw == w && sh == h) {
        size_t n = (size_t)w * (size_t)h;
        for (size_t i = 0; i < n; i++) {
            uint32_t px;
            memcpy(&px, src + i * 4u, 4u);
            uint32_t bgra = (px & 0x0000FF00u) | ((px & 0x000000FFu) << 16) |
                ((px & 0x00FF0000u) >> 16) | 0xFF000000u;
            memcpy(dst + i * 4u, &bgra, 4u);
        }
        return;
    }
    double sx = (double)sw / w, sy = (double)sh / h;
    if (mode == BP_SCALE_FILL) sx = sy = fmin(sx, sy);
    if (mode == BP_SCALE_FIT) sx = sy = fmax(sx, sy);
    if (sx == 1 && sy == 1 && sw >= w && sh >= h && !((sw - w) % 2) && !((sh - h) % 2)) {
        for (int y = 0; y < h; y++) {
            const uint8_t *p = src + ((size_t)(y + (sh - h) / 2) * sw + (sw - w) / 2) * 4;
            for (int x = 0; x < w; x++, p += 4, dst += 4) {
                dst[0] = p[2]; dst[1] = p[1]; dst[2] = p[0]; dst[3] = 255;
            }
        }
        return;
    }
    for (int y = 0; y < h; y++) {
        double v = (y + .5 - h * .5) * sy + sh * .5;
        double fy = fmax(0, fmin(sh - 1, v - .5));
        int y0 = (int)fy, y1 = y0 < sh - 1 ? y0 + 1 : y0;
        fy -= y0;
        for (int x = 0; x < w; x++, dst += 4) {
            double u = (x + .5 - w * .5) * sx + sw * .5;
            dst[3] = 255;
            if (u < 0 || u > sw || v < 0 || v > sh) { dst[0] = dst[1] = dst[2] = 0; continue; }
            double fx = fmax(0, fmin(sw - 1, u - .5));
            int x0 = (int)fx, dx = x0 < sw - 1 ? 4 : 0;
            fx -= x0;
            const uint8_t *a = src + ((size_t)y0 * sw + x0) * 4;
            const uint8_t *b = src + ((size_t)y1 * sw + x0) * 4;
            for (int k = 0; k < 3; k++) {
                double top = a[k] + (a[k + dx] - a[k]) * fx;
                double bottom = b[k] + (b[k + dx] - b[k]) * fx;
                dst[2 - k] = (uint8_t)(top + (bottom - top) * fy + .5);
            }
        }
    }
}

#endif
