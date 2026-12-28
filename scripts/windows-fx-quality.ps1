[CmdletBinding()]
param(
    [string]$Binary = "target\release\rastra.exe",

    [string]$Category = "",

    [string]$Mode = "",

    [string]$Sources = "DETAIL,DARK,BRIGHT",

    [string]$OutDir = "",

    [string]$JsonOut = "",

    [switch]$KeepRaw,

    [ValidateRange(320, 3840)]
    [int]$Width = 1280,

    [ValidateRange(180, 2160)]
    [int]$Height = 720,

    [double]$TimeSec = 2.0
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not [IO.Path]::IsPathRooted($Binary)) {
    $Binary = Join-Path $repoRoot $Binary
}
$script:Binary = (Resolve-Path -LiteralPath $Binary).Path

if ([double]::IsNaN($TimeSec) -or [double]::IsInfinity($TimeSec) -or $TimeSec -lt 0.0) {
    throw "TimeSec must be a finite non-negative number"
}

$inv = [Globalization.CultureInfo]::InvariantCulture
$timeText = $TimeSec.ToString("0.###", $inv)

$cwd = (Get-Location).ProviderPath

function Resolve-UserPath {
    param([Parameter(Mandatory = $true)][string]$Value)
    if ([IO.Path]::IsPathRooted($Value)) {
        return [IO.Path]::GetFullPath($Value)
    }
    return [IO.Path]::GetFullPath((Join-Path $cwd $Value))
}

$script:OutDirProvided = -not [string]::IsNullOrWhiteSpace($OutDir)
if ($script:OutDirProvided) {
    $OutDir = Resolve-UserPath -Value $OutDir
}
if (-not [string]::IsNullOrWhiteSpace($JsonOut)) {
    $JsonOut = Resolve-UserPath -Value $JsonOut
}

# ---------------------------------------------------------------------------
# Canonical 98 active FX catalog (29 legacy + 69 modular), 9 Studio categories.
# Verified against crates/bp-ui/src/state.rs and crates/bp-core/src/effects.rs.
# ---------------------------------------------------------------------------
$fxSpec = @(
    @{ Category = "GRID"; Modes = @(
        @{ Name = "ascii"; Code = 1 },
        @{ Name = "matrix_rain"; Code = 9 },
        @{ Name = "braille_led"; Code = 5 },
        @{ Name = "pixel_art"; Code = 8 },
        @{ Name = "lego"; Code = 31 },
        @{ Name = "disco"; Code = 32 },
        @{ Name = "animated_ascii"; Code = 33 },
        @{ Name = "shape_dots"; Code = 34 },
        @{ Name = "shape_cross"; Code = 35 },
        @{ Name = "shape_diagonal"; Code = 36 },
        @{ Name = "shape_diamond"; Code = 37 },
        @{ Name = "shape_lines"; Code = 38 },
        @{ Name = "shape_mixed"; Code = 39 },
        @{ Name = "hex_mosaic"; Code = 40 },
        @{ Name = "led_matrix"; Code = 41 }
    ) },
    @{ Category = "PRINT"; Modes = @(
        @{ Name = "halftone"; Code = 2 },
        @{ Name = "bayer_dither"; Code = 3 },
        @{ Name = "blue_noise_dither"; Code = 7 },
        @{ Name = "retro_quantize"; Code = 4 },
        @{ Name = "cmyk_drops"; Code = 42 },
        @{ Name = "comic"; Code = 43 },
        @{ Name = "crosshatch"; Code = 44 },
        @{ Name = "cyanotype"; Code = 45 },
        @{ Name = "engraving"; Code = 46 },
        @{ Name = "mezzotint"; Code = 47 },
        @{ Name = "pointillize"; Code = 48 },
        @{ Name = "risograph"; Code = 49 },
        @{ Name = "sketch"; Code = 50 },
        @{ Name = "stippling"; Code = 51 },
        @{ Name = "warhol"; Code = 52 },
        @{ Name = "woodblock"; Code = 53 }
    ) },
    @{ Category = "GEO"; Modes = @(
        @{ Name = "kaleidoscope"; Code = 22 },
        @{ Name = "droste"; Code = 54 },
        @{ Name = "flow_field"; Code = 55 },
        @{ Name = "forms"; Code = 56 },
        @{ Name = "iso_extrude"; Code = 57 },
        @{ Name = "lattice"; Code = 58 },
        @{ Name = "low_poly"; Code = 59 },
        @{ Name = "neon_grid"; Code = 60 },
        @{ Name = "schematic"; Code = 61 },
        @{ Name = "specimen"; Code = 62 },
        @{ Name = "topography"; Code = 63 },
        @{ Name = "truchet"; Code = 64 }
    ) },
    @{ Category = "GLASS"; Modes = @(
        @{ Name = "gaussian_blur"; Code = 14 },
        @{ Name = "frosted_glass"; Code = 15 },
        @{ Name = "tilt_shift"; Code = 16 },
        @{ Name = "radial_blur"; Code = 17 },
        @{ Name = "fluted_glass"; Code = 65 },
        @{ Name = "glass_orb"; Code = 66 },
        @{ Name = "vitrine"; Code = 67 },
        @{ Name = "motion_blur"; Code = 91 }
    ) },
    @{ Category = "LIGHT"; Modes = @(
        @{ Name = "bloom"; Code = 18 },
        @{ Name = "halation"; Code = 19 },
        @{ Name = "orton_glow"; Code = 20 },
        @{ Name = "duotone"; Code = 10 },
        @{ Name = "posterize"; Code = 11 },
        @{ Name = "thermal"; Code = 13 },
        @{ Name = "anaglyph_3d"; Code = 68 },
        @{ Name = "dreamdust"; Code = 69 },
        @{ Name = "edge_glow"; Code = 70 },
        @{ Name = "gradient_map"; Code = 71 },
        @{ Name = "light_wind"; Code = 72 },
        @{ Name = "prism"; Code = 73 },
        @{ Name = "warpbloom"; Code = 74 }
    ) },
    @{ Category = "PAINT"; Modes = @(
        @{ Name = "ink_sobel"; Code = 12 },
        @{ Name = "chrome"; Code = 75 },
        @{ Name = "crystallize"; Code = 76 },
        @{ Name = "emboss"; Code = 77 },
        @{ Name = "marble"; Code = 78 },
        @{ Name = "molten_metal"; Code = 79 },
        @{ Name = "oil_paint"; Code = 80 },
        @{ Name = "thin_film"; Code = 81 },
        @{ Name = "watercolor"; Code = 82 },
        @{ Name = "waves"; Code = 83 }
    ) },
    @{ Category = "GLITCH"; Modes = @(
        @{ Name = "vhs"; Code = 23 },
        @{ Name = "glitch"; Code = 24 },
        @{ Name = "beacon"; Code = 84 },
        @{ Name = "datamosh"; Code = 85 },
        @{ Name = "digital_distortion"; Code = 86 },
        @{ Name = "forensics"; Code = 87 },
        @{ Name = "lofi"; Code = 88 },
        @{ Name = "pixel_sort"; Code = 89 },
        @{ Name = "scanline"; Code = 90 }
    ) },
    @{ Category = "WARP"; Modes = @(
        @{ Name = "liquid_refraction"; Code = 21 },
        @{ Name = "pinch"; Code = 92 },
        @{ Name = "polar"; Code = 93 },
        @{ Name = "ripple"; Code = 94 },
        @{ Name = "shear"; Code = 95 },
        @{ Name = "smudge"; Code = 96 },
        @{ Name = "spherize"; Code = 97 },
        @{ Name = "twirl"; Code = 98 },
        @{ Name = "zigzag"; Code = 99 }
    ) },
    @{ Category = "LIVE"; Modes = @(
        @{ Name = "living_scene"; Code = 25 },
        @{ Name = "water_flow"; Code = 26 },
        @{ Name = "sunbeams"; Code = 27 },
        @{ Name = "breeze"; Code = 28 },
        @{ Name = "particles"; Code = 29 },
        @{ Name = "twinkle"; Code = 30 }
    ) }
)

$fxEntries = New-Object System.Collections.Generic.List[object]
foreach ($catBlock in $fxSpec) {
    foreach ($m in $catBlock.Modes) {
        $code = [int]$m.Code
        $kind = "modular"
        if ($code -le 30) { $kind = "legacy" }
        $fxEntries.Add([pscustomobject]@{
            Category = [string]$catBlock.Category
            Mode = [string]$m.Name
            Code = $code
            Kind = $kind
        })
    }
}

if ($fxEntries.Count -ne 98) {
    throw "Internal FX catalog error: expected 98 entries, got $($fxEntries.Count)"
}

$seenCodes = New-Object 'System.Collections.Generic.HashSet[int]'
foreach ($e in $fxEntries) {
    if (-not $seenCodes.Add($e.Code)) {
        throw "Internal FX catalog error: duplicate code $($e.Code)"
    }
}

$allModes = @($fxEntries | ForEach-Object { $_.Mode })
$allCategories = @("GRID", "PRINT", "GEO", "GLASS", "LIGHT", "PAINT", "GLITCH", "WARP", "LIVE")
$allSources = @("DETAIL", "DARK", "BRIGHT")
$sourceFiles = @{
    DETAIL = "color_detail_chart.png"
    DARK = "dark_city_stars.png"
    BRIGHT = "bright_alpine_day.png"
}

$selectedCategories = New-Object System.Collections.Generic.List[string]
if (-not [string]::IsNullOrWhiteSpace($Category)) {
    foreach ($raw in ($Category -split ',')) {
        $c = $raw.Trim().ToUpperInvariant()
        if ($c -eq "") { continue }
        if ($allCategories -notcontains $c) {
            throw "Unknown category '$c'. Valid categories: $($allCategories -join ', ')"
        }
        if (-not $selectedCategories.Contains($c)) { $selectedCategories.Add($c) }
    }
}
if ($selectedCategories.Count -eq 0) {
    foreach ($c in $allCategories) { $selectedCategories.Add($c) }
}
$orderedCategories = @($allCategories | Where-Object { $selectedCategories.Contains($_) })

$modeFilter = New-Object System.Collections.Generic.List[string]
if (-not [string]::IsNullOrWhiteSpace($Mode)) {
    foreach ($raw in ($Mode -split ',')) {
        $m = $raw.Trim().ToLowerInvariant()
        if ($m -eq "") { continue }
        if ($allModes -notcontains $m) {
            throw "Unknown FX mode '$m'. Valid modes: $($allModes -join ', ')"
        }
        if (-not $modeFilter.Contains($m)) { $modeFilter.Add($m) }
    }
}
$useModeFilter = ($modeFilter.Count -gt 0)

$selectedSources = New-Object System.Collections.Generic.List[string]
if (-not [string]::IsNullOrWhiteSpace($Sources)) {
    foreach ($raw in ($Sources -split ',')) {
        $src = $raw.Trim().ToUpperInvariant()
        if ($src -eq "") { continue }
        if ($allSources -notcontains $src) {
            throw "Unknown source '$src'. Valid sources: $($allSources -join ', ')"
        }
        if (-not $selectedSources.Contains($src)) { $selectedSources.Add($src) }
    }
}
if ($selectedSources.Count -eq 0) {
    foreach ($src in $allSources) { $selectedSources.Add($src) }
}
$orderedSources = @($allSources | Where-Object { $selectedSources.Contains($_) })

$selectedByCategory = @{}
$selectedFxCount = 0
foreach ($cat in $orderedCategories) {
    $list = @($fxEntries | Where-Object {
        $_.Category -eq $cat -and (-not $useModeFilter -or $modeFilter.Contains($_.Mode))
    })
    $selectedByCategory[$cat] = $list
    $selectedFxCount += $list.Count
}
if ($selectedFxCount -le 0) {
    throw "No FX selected by the provided -Category / -Mode filters"
}

# ---------------------------------------------------------------------------
# Embedded C# (C# 5 compatible for Windows PowerShell 5.1 CodeDom).
# System.Drawing only; no unsafe code; Marshal.Copy on LockBits buffers.
# ---------------------------------------------------------------------------
$csharpSource = @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;

namespace RastraFxQuality
{
    public class MetricResult
    {
        public int Width;
        public int Height;
        public double LaplacianSharpnessRatio;
        public double LaplacianVarClean;
        public double LaplacianVarFx;
        public double SobelEdgePreservation;
        public double SobelEnergyRatio;
        public double P1Luma;
        public double P99Luma;
        public double DynamicRangeP99P1;
        public double HighlightClipPct;
        public double ShadowCrushPct;
        public double MaeVsClean;
        public double MeanLuma;
        public double StdLuma;
    }

    public static class ImageOps
    {
        static double Clamp01(double v) { return v < 0.0 ? 0.0 : (v > 1.0 ? 1.0 : v); }
        static byte B8(double v) { int i = (int)(Clamp01(v) * 255.0 + 0.5); return (byte)i; }
        static double Mix(double a, double b, double t) { return a + (b - a) * t; }
        static int ClampInt(int v, int lo, int hi) { return v < lo ? lo : (v > hi ? hi : v); }

        internal class PixelCanvas
        {
            public int W;
            public int H;
            public byte[] P;

            public PixelCanvas(int w, int h)
            {
                W = w;
                H = h;
                P = new byte[w * h * 4];
            }

            public void Set(int x, int y, double r, double g, double b)
            {
                if (x < 0 || y < 0 || x >= W || y >= H) return;
                int i = (y * W + x) * 4;
                P[i] = B8(b / 255.0);
                P[i + 1] = B8(g / 255.0);
                P[i + 2] = B8(r / 255.0);
                P[i + 3] = 255;
            }

            public void Set8(int x, int y, int r, int g, int b)
            {
                if (x < 0 || y < 0 || x >= W || y >= H) return;
                int i = (y * W + x) * 4;
                P[i] = (byte)ClampInt(b, 0, 255);
                P[i + 1] = (byte)ClampInt(g, 0, 255);
                P[i + 2] = (byte)ClampInt(r, 0, 255);
                P[i + 3] = 255;
            }

            public void Add(int x, int y, double r, double g, double b, double k)
            {
                if (x < 0 || y < 0 || x >= W || y >= H) return;
                int i = (y * W + x) * 4;
                double nb = P[i] + b * k;
                double ng = P[i + 1] + g * k;
                double nr = P[i + 2] + r * k;
                P[i] = B8(nb / 255.0);
                P[i + 1] = B8(ng / 255.0);
                P[i + 2] = B8(nr / 255.0);
                P[i + 3] = 255;
            }

            public void FillRect(int x0, int y0, int w, int h, double r, double g, double b)
            {
                int x1 = Math.Min(W, x0 + w);
                int y1 = Math.Min(H, y0 + h);
                for (int y = Math.Max(0, y0); y < y1; y++)
                    for (int x = Math.Max(0, x0); x < x1; x++)
                        Set(x, y, r, g, b);
            }

            public Bitmap ToBitmap()
            {
                Bitmap bmp = new Bitmap(W, H, PixelFormat.Format32bppArgb);
                BitmapData bd = bmp.LockBits(new Rectangle(0, 0, W, H), ImageLockMode.WriteOnly, PixelFormat.Format32bppArgb);
                try
                {
                    for (int y = 0; y < H; y++)
                    {
                        IntPtr dst = new IntPtr(bd.Scan0.ToInt64() + (long)y * bd.Stride);
                        Marshal.Copy(P, y * W * 4, dst, W * 4);
                    }
                }
                finally
                {
                    bmp.UnlockBits(bd);
                }
                return bmp;
            }
        }

        static void DrawLine(PixelCanvas c, int x0, int y0, int x1, int y1, double r, double g, double b, int thickness)
        {
            int dx = Math.Abs(x1 - x0);
            int dy = -Math.Abs(y1 - y0);
            int sx = x0 < x1 ? 1 : -1;
            int sy = y0 < y1 ? 1 : -1;
            int err = dx + dy;
            int x = x0;
            int y = y0;
            while (true)
            {
                c.Set(x, y, r, g, b);
                if (thickness >= 2)
                {
                    c.Set(x + 1, y, r, g, b);
                    c.Set(x, y + 1, r, g, b);
                    c.Set(x + 1, y + 1, r, g, b);
                }
                if (x == x1 && y == y1) break;
                int e2 = 2 * err;
                if (e2 >= dy) { err += dy; x += sx; }
                if (e2 <= dx) { err += dx; y += sy; }
            }
        }

        // -------------------------------------------------------------------
        // Test source 1: DARK (midnight city, stars, neon windows, laser lines)
        // -------------------------------------------------------------------
        static void DrawDark(PixelCanvas c, int W, int H)
        {
            double s = Math.Min(W / 1280.0, H / 720.0);
            int horizon = (int)Math.Round(0.62 * H);
            if (horizon < 2) horizon = 2;
            if (horizon > H - 2) horizon = H - 2;

            // Deep midnight sky gradient #030612 -> #0D1630
            for (int y = 0; y < horizon; y++)
            {
                double t = (double)y / Math.Max(1, horizon - 1);
                double r = Mix(3, 13, t);
                double g = Mix(6, 22, t);
                double b = Mix(18, 48, t);
                for (int x = 0; x < W; x++) c.Set(x, y, r, g, b);
            }

            // Crisp 1px and 2px stars with varying intensities
            uint seed = 0x5EED1234u;
            for (int i = 0; i < 640; i++)
            {
                seed = seed * 1664525u + 1013904223u;
                uint ra = seed;
                seed = seed * 1664525u + 1013904223u;
                uint rb = seed;
                seed = seed * 1664525u + 1013904223u;
                uint rc = seed;
                int x = (int)(ra % (uint)W);
                int y = (int)(rb % (uint)Math.Max(1, (int)(horizon * 0.97)));
                double k = 0.35 + 0.65 * ((rc & 0xFFFFu) / 65535.0);
                int tint = (int)((rc >> 16) % 3u);
                double sr = tint == 0 ? 255.0 : (tint == 1 ? 188.0 : 255.0);
                double sg = tint == 0 ? 255.0 : (tint == 1 ? 214.0 : 232.0);
                double sb = tint == 0 ? 255.0 : (tint == 1 ? 255.0 : 198.0);
                if ((i % 19) == 0)
                {
                    c.Set(x, y, sr * k, sg * k, sb * k);
                    c.Set(x + 1, y, sr * k * 0.92, sg * k * 0.92, sb * k * 0.92);
                    c.Set(x, y + 1, sr * k * 0.92, sg * k * 0.92, sb * k * 0.92);
                    c.Set(x + 1, y + 1, sr * k * 0.85, sg * k * 0.85, sb * k * 0.85);
                }
                else
                {
                    c.Set(x, y, sr * k, sg * k, sb * k);
                }
            }

            // Crisp moon disc
            double moonX = 0.78 * W;
            double moonY = 0.16 * H;
            double moonR = 0.052 * H;
            int mx0 = (int)(moonX - moonR - 1);
            int mx1 = (int)(moonX + moonR + 2);
            int my0 = (int)(moonY - moonR - 1);
            int my1 = (int)(moonY + moonR + 2);
            double m1x = moonX - moonR * 0.30;
            double m1y = moonY - moonR * 0.20;
            double m2x = moonX + moonR * 0.28;
            double m2y = moonY + moonR * 0.25;
            for (int y = Math.Max(0, my0); y < Math.Min(horizon, my1); y++)
            {
                for (int x = Math.Max(0, mx0); x < Math.Min(W, mx1); x++)
                {
                    double ddx = x + 0.5 - moonX;
                    double ddy = y + 0.5 - moonY;
                    double d = Math.Sqrt(ddx * ddx + ddy * ddy);
                    if (d <= moonR)
                    {
                        double shade = 0.88 + 0.12 * (1.0 - d / moonR);
                        double p1 = Math.Sqrt((x + 0.5 - m1x) * (x + 0.5 - m1x) + (y + 0.5 - m1y) * (y + 0.5 - m1y));
                        double p2 = Math.Sqrt((x + 0.5 - m2x) * (x + 0.5 - m2x) + (y + 0.5 - m2y) * (y + 0.5 - m2y));
                        if (p1 < moonR * 0.30 || p2 < moonR * 0.22) shade -= 0.14;
                        c.Set(x, y, 236.0 * shade, 242.0 * shade, 255.0 * shade);
                    }
                }
            }

            // Water base gradient
            int waterH = Math.Max(1, H - horizon);
            for (int y = horizon; y < H; y++)
            {
                double t = (double)(y - horizon) / Math.Max(1, waterH - 1);
                double r = Mix(7, 2, t);
                double g = Mix(16, 5, t);
                double b = Mix(38, 14, t);
                for (int x = 0; x < W; x++) c.Set(x, y, r, g, b);
            }

            // Specular moonlight reflection column
            for (int y = horizon; y < H; y++)
            {
                double t = (double)(y - horizon) / Math.Max(1, waterH - 1);
                double halfW = (0.018 + 0.075 * t) * W;
                int x0 = (int)(moonX - halfW);
                int x1 = (int)(moonX + halfW);
                for (int x = x0; x <= x1; x++)
                {
                    if (x < 0 || x >= W) continue;
                    uint hsh = unchecked((uint)(x * 73856093 + y * 19349663 + 1013904223));
                    hsh ^= hsh >> 13;
                    hsh *= 1274126177u;
                    hsh ^= hsh >> 16;
                    double q = (hsh & 0xFFFFu) / 65535.0;
                    double edge = 1.0 - Math.Abs(x - moonX) / Math.Max(1.0, halfW);
                    double dens = 0.30 + 0.45 * edge;
                    if (q < dens * 0.62)
                    {
                        double k = 0.25 + 0.75 * (1.0 - t) * edge + 0.30 * ((hsh >> 16) / 65535.0);
                        k = Clamp01(k);
                        c.Set(x, y, 190.0 * k + 8, 220.0 * k + 12, 255.0 * k + 18);
                    }
                }
            }

            // Sparse dim water ripples across full width
            int rippleStep = Math.Max(2, (int)Math.Round(4 * s));
            int rippleXStep = Math.Max(3, (int)Math.Round(7 * s));
            for (int y = horizon + 2; y < H; y += rippleStep)
            {
                for (int x = 0; x < W; x += rippleXStep)
                {
                    uint hsh = unchecked((uint)(x * 2654435761u + y * 40503));
                    if ((hsh & 7u) == 0u) c.Add(x, y, 40, 90, 140, 0.35);
                }
            }

            // Horizon rim line
            for (int x = 0; x < W; x++)
            {
                double dist = Math.Abs(x - moonX) / Math.Max(1.0, 0.18 * W);
                double k = Clamp01(1.0 - dist);
                c.Set(x, horizon, 28 + 170 * k, 48 + 176 * k, 80 + 172 * k);
            }

            // Urban skyline silhouettes with neon window grids
            int bx = -2;
            int bidx = 0;
            int[] heightsPct = new int[] { 16, 28, 22, 38, 30, 20, 44, 34, 24, 40, 30, 18, 36, 26, 32, 22, 42, 28 };
            int[] widthsPct = new int[] { 5, 7, 4, 8, 6, 5, 7, 6, 5, 8, 7, 4, 6, 5, 7, 5, 8, 6 };
            while (bx < W)
            {
                int bw = Math.Max(8, (int)Math.Round(W * widthsPct[bidx % widthsPct.Length] / 100.0));
                int bh = Math.Max(6, (int)Math.Round(H * heightsPct[bidx % heightsPct.Length] / 100.0));
                int top = horizon - bh;
                if (top < 0) top = 0;
                c.FillRect(bx, top, bw, horizon - top, 4, 7, 14);
                for (int y = top; y < horizon; y++) c.Set8(bx + bw - 1, y, 16, 24, 42);
                if (bidx % 3 == 0)
                {
                    int ax = bx + bw / 2;
                    int ah = (int)Math.Round((8 + (bidx % 5) * 4) * s);
                    for (int y = top - ah; y < top; y++) c.Set8(ax, y, 40, 48, 66);
                    c.Set8(ax, top - ah, 255, 60, 70);
                    if (s >= 0.75)
                    {
                        c.Set8(ax - 1, top - ah, 255, 60, 70);
                        c.Set8(ax + 1, top - ah, 255, 60, 70);
                    }
                }
                int winW = Math.Max(1, (int)Math.Round(2 * s));
                int winH = Math.Max(1, (int)Math.Round(3 * s));
                int colStep = winW + Math.Max(1, (int)Math.Round(3 * s));
                int rowStep = winH + Math.Max(1, (int)Math.Round(4 * s));
                int inset = Math.Max(2, (int)Math.Round(3 * s));
                for (int wy = top + inset; wy + winH < horizon - inset; wy += rowStep)
                {
                    for (int wx = bx + inset; wx + winW < bx + bw - inset; wx += colStep)
                    {
                        uint hsh = unchecked((uint)((long)wx * 374761393L + (long)wy * 668265263L + (long)bidx * 2246822519L));
                        hsh ^= hsh >> 13;
                        hsh *= 1274126177u;
                        hsh ^= hsh >> 16;
                        if ((hsh % 100u) < 62u)
                        {
                            int kind = (int)((hsh >> 8) % 3u);
                            double k = 0.65 + 0.35 * ((hsh >> 16) / 65535.0);
                            double wr = kind == 0 ? 0.0 : (kind == 1 ? 255.0 : 255.0);
                            double wg = kind == 0 ? 229.0 : (kind == 1 ? 45.0 : 180.0);
                            double wb = kind == 0 ? 255.0 : (kind == 1 ? 190.0 : 40.0);
                            for (int yy = 0; yy < winH; yy++)
                                for (int xx = 0; xx < winW; xx++)
                                    c.Set(wx + xx, wy + yy, wr * k, wg * k, wb * k);
                        }
                        else
                        {
                            for (int yy = 0; yy < winH; yy++)
                                for (int xx = 0; xx < winW; xx++)
                                    c.Set8(wx + xx, wy + yy, 11, 17, 32);
                        }
                    }
                }
                bx += bw + ((bidx % 4 == 0) ? Math.Max(1, (int)Math.Round(2 * s)) : 0);
                bidx++;
            }

            // Sharp 1px / 2px diagonal laser and cable lines
            DrawLine(c, (int)(0.04 * W), (int)(0.58 * H), (int)(0.44 * W), (int)(0.08 * H), 60, 240, 255, 1);
            DrawLine(c, (int)(0.50 * W), (int)(0.10 * H), (int)(0.95 * W), (int)(0.53 * H), 255, 50, 210, 1);
            DrawLine(c, (int)(0.33 * W), (int)(0.04 * H), (int)(0.40 * W), (int)(0.60 * H), 255, 184, 64, 2);
            DrawLine(c, (int)(0.58 * W), (int)(0.60 * H), (int)(0.98 * W), (int)(0.12 * H), 80, 245, 255, 2);

            // Thin catenary cables between rooftops (1px)
            for (int ci = 0; ci < 2; ci++)
            {
                double caX0 = (ci == 0 ? 0.06 : 0.52) * W;
                double caX1 = (ci == 0 ? 0.48 : 0.94) * W;
                double caY0 = (ci == 0 ? 0.40 : 0.36) * H;
                double caY1 = (ci == 0 ? 0.38 : 0.43) * H;
                double sag = (ci == 0 ? 0.07 : 0.09) * H;
                int prevX = (int)caX0;
                int prevY = (int)caY0;
                int steps = 36;
                for (int st = 1; st <= steps; st++)
                {
                    double t = (double)st / steps;
                    int nx = (int)Math.Round(Mix(caX0, caX1, t));
                    int ny = (int)Math.Round(Mix(caY0, caY1, t) + sag * 4.0 * t * (1.0 - t));
                    DrawLine(c, prevX, prevY, nx, ny, 150, 170, 200, 1);
                    prevX = nx;
                    prevY = ny;
                }
            }
        }

        // -------------------------------------------------------------------
        // Test source 2: BRIGHT (alpine day, snow peaks, bridge grid, foliage)
        // -------------------------------------------------------------------
        static void DrawPineTree(PixelCanvas c, int baseX, int baseY, int height, double s, bool alt)
        {
            if (height < 4) height = 4;
            int layers = 4;
            for (int layer = 0; layer < layers; layer++)
            {
                double lt = (double)layer / layers;
                int topY = baseY - height + (int)(height * 0.55 * lt);
                int botY = baseY - height + (int)(height * (0.42 + 0.58 * (layer + 1) / layers));
                if (layer == layers - 1) botY = baseY;
                int halfW = Math.Max(2, (int)(height * (0.14 + 0.20 * (layer + 1) / layers)));
                for (int y = Math.Max(0, topY); y < Math.Min(c.H, botY); y++)
                {
                    double t = (double)(y - topY) / Math.Max(1, botY - topY);
                    int hw = (int)(halfW * t);
                    if ((y & 1) == 0) hw += 1;
                    int x0 = baseX - hw;
                    int x1 = baseX + hw;
                    double shade = alt ? 1.0 : 0.85;
                    for (int x = x0; x <= x1; x++)
                    {
                        if (((x + y * 2) % 5) == 0) c.Set(x, y, 22 * shade, 74 * shade, 46 * shade);
                        else c.Set(x, y, 9 * shade, 34 * shade, 22 * shade);
                    }
                    if ((y % 2) == 0)
                    {
                        c.Set(x0 - 1, y, 18, 60, 38);
                        c.Set(x1 + 1, y, 18, 60, 38);
                    }
                }
            }
            int trunkTop = baseY - Math.Max(2, height / 6);
            for (int y = trunkTop; y < baseY; y++)
            {
                c.Set(baseX, y, 30, 22, 14);
                if (s >= 1.0) c.Set(baseX + 1, y, 20, 14, 9);
            }
        }

        static void DrawPineCluster(PixelCanvas c, int W, int H, double f0, double f1, double baseY, int count, double s, bool alt)
        {
            for (int i = 0; i < count; i++)
            {
                double t = count == 1 ? 0.5 : (double)i / (count - 1);
                int bx = (int)Math.Round(Mix(f0, f1, t) * W);
                int bh = (int)Math.Round((0.09 + 0.07 * ((i * 37) % 5) / 4.0) * H);
                int by = (int)Math.Round(baseY + (i % 2 == 0 ? 0 : 0.008 * H));
                DrawPineTree(c, bx, by, bh, s, alt || (i % 2 == 1));
            }
        }

        static void DrawForegroundBank(PixelCanvas c, int W, int H, bool left, double s)
        {
            double innerX = left ? 0.22 * W : 0.78 * W;
            double topY = 0.735 * H;
            double bottomInnerX = left ? 0.05 * W : 0.95 * W;
            int topYI = (int)topY;
            if (topYI < 0) topYI = 0;
            for (int y = topYI; y < H; y++)
            {
                double t = (double)(y - topY) / Math.Max(1.0, H - topY);
                double edge = Mix(innerX, bottomInnerX, t);
                int xa = left ? 0 : (int)Math.Round(edge);
                int xb = left ? (int)Math.Round(edge) : W - 1;
                if (xa < 0) xa = 0;
                if (xb >= W) xb = W - 1;
                for (int x = xa; x <= xb; x++)
                {
                    int pat = (x * 3 + y) % 7;
                    double k = pat == 0 ? 0.62 : (pat == 3 ? 0.45 : 0.25);
                    c.Set(x, y, 8 + 22 * k, 30 + 62 * k, 18 + 36 * k);
                }
            }
            for (int y = topYI; y < H; y += 2)
            {
                double t = (double)(y - topY) / Math.Max(1.0, H - topY);
                double edge = Mix(innerX, bottomInnerX, t);
                int ex = (int)Math.Round(edge);
                int dir = left ? 1 : -1;
                int len = Math.Max(2, (int)Math.Round((4 + ((y * 13) % 7)) * s));
                DrawLine(c, ex, y, ex + dir * len, y - len, 16, 56, 36, 1);
                if ((y % 6) == 0) DrawLine(c, ex, y, ex - dir * 2, y - len * 2, 26, 82, 52, 1);
            }
            int step = Math.Max(4, (int)Math.Round(7 * s));
            int rx0 = left ? 0 : (int)(0.92 * W);
            int rx1 = left ? (int)(0.10 * W) : W;
            for (int x = rx0; x < rx1; x += step)
            {
                int hgt = (int)Math.Round((0.07 + 0.05 * ((x * 7) % 5) / 4.0) * H);
                for (int y = Math.Max(0, H - hgt); y < H; y++) c.Set8(x, y, 24, 78, 48);
            }
        }

        static void DrawBright(PixelCanvas c, int W, int H)
        {
            double s = Math.Min(W / 1280.0, H / 720.0);
            int horizon = (int)Math.Round(0.68 * H);
            if (horizon < 4) horizon = 4;
            if (horizon > H - 4) horizon = H - 4;

            // Bright sunlit alpine sky #D8EEFF -> #F8FBFF
            for (int y = 0; y < H; y++)
            {
                double tt = Clamp01((double)y / Math.Max(1, horizon));
                double r = Mix(216, 248, tt);
                double g = Mix(238, 251, tt);
                double b = 255.0;
                for (int x = 0; x < W; x++) c.Set(x, y, r, g, b);
            }

            // Sun disc with crisp stepped halo rings
            double sunX = 0.84 * W;
            double sunY = 0.14 * H;
            double sunR = 0.05 * H;
            int hx0 = (int)(0.58 * W);
            int hy1 = (int)(0.40 * H);
            for (int y = 0; y < hy1; y++)
            {
                for (int x = hx0; x < W; x++)
                {
                    double dx = x + 0.5 - sunX;
                    double dy = y + 0.5 - sunY;
                    double d = Math.Sqrt(dx * dx + dy * dy);
                    if (d <= sunR)
                    {
                        c.Set(x, y, 255, 255, 255);
                    }
                    else if (d <= sunR * 2.6)
                    {
                        double ring = (d - sunR) / (sunR * 1.6);
                        int band = (int)(ring * 4.0);
                        if ((band % 2) == 0) c.Set(x, y, 240, 248, 255);
                    }
                }
            }

            // Snow peaks ridge profile
            double[] ridgePtsX = new double[] { -0.05, 0.05, 0.14, 0.22, 0.31, 0.42, 0.52, 0.63, 0.72, 0.82, 0.92, 1.05 };
            double[] ridgePtsY = new double[] { 0.52, 0.42, 0.26, 0.36, 0.20, 0.33, 0.25, 0.39, 0.23, 0.34, 0.28, 0.47 };
            int[] ridgeY = new int[W];
            for (int x = 0; x < W; x++)
            {
                double u = (double)x / Math.Max(1, W - 1);
                int seg = 0;
                while (seg < ridgePtsX.Length - 2 && u > ridgePtsX[seg + 1]) seg++;
                double t = Clamp01((u - ridgePtsX[seg]) / (ridgePtsX[seg + 1] - ridgePtsX[seg]));
                int jig = (((x * 13 + x / 7) % 5) - 2);
                double yv = Mix(ridgePtsY[seg], ridgePtsY[seg + 1], t) + jig * 0.0012;
                ridgeY[x] = (int)Math.Round(yv * H);
            }
            for (int x = 0; x < W; x++)
            {
                int ry = ridgeY[x];
                if (ry < 0) ry = 0;
                if (ry >= horizon) ry = horizon - 1;
                int litSign = 0;
                if (x > 0 && x < W - 1) litSign = ridgeY[x + 1] - ridgeY[x - 1];
                bool lit = litSign >= 0;
                for (int y = ry; y < horizon; y++)
                {
                    double depth = (double)(y - ry) / Math.Max(1.0, horizon - ry);
                    double r, g, b;
                    if (lit)
                    {
                        r = 252 - 8 * depth;
                        g = 253 - 6 * depth;
                        b = 255 - 2 * depth;
                        if (depth > 0.55 && ((x + y * 2) % 29) == 0) { r = 220; g = 228; b = 240; }
                    }
                    else
                    {
                        r = 148 + 22 * depth;
                        g = 172 + 20 * depth;
                        b = 205 + 14 * depth;
                        if (depth > 0.25 && ((x * 3 + y) % 23) == 0) { r = 112; g = 136; b = 172; }
                        if (depth > 0.62 && ((x + y) % 31) == 0) { r = 236; g = 242; b = 252; }
                    }
                    c.Set(x, y, r, g, b);
                }
                c.Set(x, ry, 176, 192, 218);
                if (ry + 1 < horizon) c.Set(x, ry + 1, lit ? 255 : 190, lit ? 255 : 204, 255);
            }

            // Turquoise lake
            for (int y = horizon; y < H; y++)
            {
                double t = (double)(y - horizon) / Math.Max(1, H - horizon - 1);
                double r = Mix(42, 8, t);
                double g = Mix(198, 122, t);
                double b = Mix(212, 152, t);
                for (int x = 0; x < W; x++) c.Set(x, y, r, g, b);
            }
            for (int y = horizon; y < H; y++)
            {
                double t = (double)(y - horizon) / Math.Max(1, H - horizon - 1);
                double halfW = (0.02 + 0.10 * t) * W;
                int x0 = (int)(sunX - halfW);
                int x1 = (int)(sunX + halfW);
                for (int x = x0; x <= x1; x++)
                {
                    if (x < 0 || x >= W) continue;
                    uint hsh = unchecked((uint)(x * 73856093 + y * 19349663 + 7919));
                    hsh ^= hsh >> 13;
                    hsh *= 1274126177u;
                    hsh ^= hsh >> 16;
                    double q = (hsh & 0xFFFFu) / 65535.0;
                    double edge = 1.0 - Math.Abs(x - sunX) / Math.Max(1.0, halfW);
                    if (q < 0.22 + 0.34 * edge)
                    {
                        double k = 0.55 + 0.45 * edge;
                        c.Set(x, y, Mix(42, 250, k), Mix(198, 254, k), Mix(212, 255, k));
                    }
                }
            }
            int dashStep = Math.Max(2, (int)Math.Round(5 * s));
            int dashLen = Math.Max(2, (int)Math.Round(12 * s));
            int dashGap = Math.Max(8, (int)Math.Round(36 * s));
            for (int y = horizon + 3; y < H; y += dashStep)
            {
                for (int x = ((y * 37) % 23); x < W; x += dashGap)
                {
                    uint hsh = unchecked((uint)((long)x * 2246822519L + (long)y * 3266489917L));
                    if ((hsh & 3u) == 0u)
                        for (int k = 0; k < dashLen; k++) c.Set(x + k, y, 225, 252, 253);
                    else if ((hsh & 7u) == 1u)
                        for (int k = 0; k < dashLen; k++) c.Set(x + k, y, 5, 96, 124);
                }
            }

            // Crisp dark architectural geometric bridge / grid in midground
            double deckTop = 0.585 * H;
            double deckBot = 0.607 * H;
            double bx0 = 0.045 * W;
            double bx1 = 0.955 * W;
            int deckX0 = (int)bx0;
            int deckX1 = (int)bx1;
            int deckY0 = (int)Math.Round(deckTop);
            int deckY1 = (int)Math.Round(deckBot);
            c.FillRect(deckX0, deckY0, deckX1 - deckX0, Math.Max(2, deckY1 - deckY0), 18, 22, 30);
            for (int x = deckX0; x < deckX1; x++) c.Set8(x, deckY0, 84, 96, 116);

            // Truss: vertical hangers + X bracing between towers
            double spanX0 = 0.14 * W;
            double spanX1 = 0.86 * W;
            int towerTop = (int)Math.Round(0.33 * H);
            int trussTopY = towerTop + Math.Max(4, (int)Math.Round(8 * s));
            int bays = 18;
            for (int b = 0; b < bays; b++)
            {
                int xa = (int)Math.Round(Mix(spanX0, spanX1, (double)b / bays));
                int xb = (int)Math.Round(Mix(spanX0, spanX1, (double)(b + 1) / bays));
                DrawLine(c, xa, trussTopY, xa, deckY0, 26, 31, 41, 1);
                DrawLine(c, xa, trussTopY, xb, deckY0, 32, 38, 50, 1);
                DrawLine(c, xa, deckY0, xb, trussTopY, 32, 38, 50, 1);
            }
            DrawLine(c, (int)spanX0, trussTopY, (int)spanX1, trussTopY, 22, 26, 34, 2);

            // Towers and cable fans
            double[] towerF = new double[] { 0.14, 0.38, 0.62, 0.86 };
            int towerW = Math.Max(3, (int)Math.Round(12 * s));
            foreach (double tf in towerF)
            {
                int tx = (int)Math.Round(tf * W);
                int xL = tx - towerW / 2;
                int xR = xL + towerW - 1;
                c.FillRect(xL, towerTop, towerW, deckY0 - towerTop, 20, 24, 33);
                for (int y = towerTop; y < deckY0; y++)
                {
                    c.Set8(xL, y, 66, 78, 98);
                    c.Set8(xR, y, 12, 15, 21);
                }
                int tickStep = Math.Max(7, (int)Math.Round(14 * s));
                for (int y = towerTop + 6; y < deckY0; y += tickStep)
                    c.FillRect(xL, y, towerW, 1, 70, 82, 104);
                c.FillRect(xL - 2, towerTop - 2, towerW + 4, 3, 26, 30, 40);
                for (int k = 1; k <= 9; k++)
                {
                    int cxo = tx + (int)Math.Round((k - 5) * 0.024 * W);
                    if (cxo < deckX0 || cxo > deckX1) continue;
                    DrawLine(c, tx, towerTop, cxo, deckY0, 32, 40, 54, 1);
                }
            }

            // Far-shore pine silhouettes with 1px needle edges
            DrawPineCluster(c, W, H, 0.02, 0.20, horizon, 7, s, false);
            DrawPineCluster(c, W, H, 0.80, 0.98, horizon, 7, s, true);

            // Crisp 1px blueprint lines (dark cyan on bright sky, white on lake)
            int bpY = (int)Math.Round(0.20 * H);
            int bpX0 = (int)(0.05 * W);
            int bpX1 = (int)(0.34 * W);
            DrawLine(c, bpX0, bpY, bpX1, bpY, 24, 96, 140, 1);
            int tick = Math.Max(2, (int)Math.Round(4 * s));
            for (int k = 0; k <= 10; k++)
            {
                int tx = (int)Math.Round(Mix(bpX0, bpX1, k / 10.0));
                DrawLine(c, tx, bpY - tick, tx, bpY + tick, 24, 96, 140, 1);
            }
            DrawLine(c, bpX0, bpY, (int)(0.10 * W), (int)(0.30 * H), 24, 96, 140, 1);

            int bp2Y = (int)Math.Round(0.88 * H);
            int bp2X0 = (int)(0.28 * W);
            int bp2X1 = (int)(0.70 * W);
            DrawLine(c, bp2X0, bp2Y, bp2X1, bp2Y, 245, 250, 255, 1);
            int tick2 = Math.Max(2, (int)Math.Round(5 * s));
            for (int k = 0; k <= 12; k++)
            {
                int tx = (int)Math.Round(Mix(bp2X0, bp2X1, k / 12.0));
                DrawLine(c, tx, bp2Y - tick2, tx, bp2Y + tick2, 245, 250, 255, 1);
            }
            DrawLine(c, bp2X0, bp2Y, (int)(0.31 * W), (int)(0.95 * H), 245, 250, 255, 1);

            // Foreground banks with high-frequency vertical/diagonal needle hatching
            DrawForegroundBank(c, W, H, true, s);
            DrawForegroundBank(c, W, H, false, s);
        }

        // -------------------------------------------------------------------
        // Test source 3: DETAIL (resolution / color / typography chart)
        // -------------------------------------------------------------------
        static void DrawDetailBase(PixelCanvas c, int W, int H)
        {
            int mx = W / 2;
            int my = H / 2;
            int qw = mx;
            int qh = my;
            double s = Math.Min(W / 1280.0, H / 720.0);

            // Base background
            for (int i = 0; i < c.P.Length; i += 4)
            {
                c.P[i] = 22;
                c.P[i + 1] = 24;
                c.P[i + 2] = 26;
                c.P[i + 3] = 255;
            }

            // ---- Quadrant 1: color gradients, RGB/CMY bars, grayscale wedge ----
            int gradW = Math.Max(4, (int)(0.62 * qw));
            int gradH = Math.Max(4, (int)(0.76 * qh));
            for (int y = 0; y < gradH; y++)
            {
                for (int x = 0; x < gradW; x++)
                {
                    double u = x / Math.Max(1.0, gradW - 1);
                    double v = y / Math.Max(1.0, gradH - 1);
                    double ramp = Clamp01(u * 0.55 + v * 0.65);
                    // Portrait-like warm skin tonal ramp
                    double r = Mix(255, 170, ramp);
                    double g = Mix(224, 74, ramp);
                    double b = Mix(196, 86, ramp);
                    // Radial jewel gradient 1: emerald / teal
                    double d1 = Math.Sqrt((u - 0.76) * (u - 0.76) + (v - 0.22) * (v - 0.22));
                    double w1 = Clamp01(1.0 - d1 / 0.58);
                    w1 = w1 * w1;
                    r = Mix(r, 0, w1 * 0.85);
                    g = Mix(g, 196, w1 * 0.85);
                    b = Mix(b, 168, w1 * 0.85);
                    // Radial jewel gradient 2: violet / indigo
                    double d2 = Math.Sqrt((u - 0.24) * (u - 0.24) + (v - 0.78) * (v - 0.78));
                    double w2 = Clamp01(1.0 - d2 / 0.60);
                    w2 = w2 * w2;
                    r = Mix(r, 118, w2 * 0.8);
                    g = Mix(g, 28, w2 * 0.8);
                    b = Mix(b, 190, w2 * 0.8);
                    // Warm golden highlight
                    double d3 = Math.Sqrt((u - 0.42) * (u - 0.42) + (v - 0.34) * (v - 0.34));
                    double w3 = Clamp01(1.0 - d3 / 0.40);
                    w3 = w3 * w3;
                    r = Mix(r, 255, w3 * 0.65);
                    g = Mix(g, 204, w3 * 0.55);
                    b = Mix(b, 72, w3 * 0.35);
                    c.Set(x, y, r, g, b);
                }
            }

            int barsX0 = gradW;
            int barsW = qw - gradW;
            int[] barR = new int[] { 255, 0, 0, 0, 255, 255 };
            int[] barG = new int[] { 0, 255, 0, 255, 0, 255 };
            int[] barB = new int[] { 0, 0, 255, 255, 255, 0 };
            for (int bi = 0; bi < 6; bi++)
            {
                int x0 = barsX0 + (int)((long)barsW * bi / 6);
                int x1 = barsX0 + (int)((long)barsW * (bi + 1) / 6);
                for (int y = 0; y < gradH; y++)
                    for (int x = x0; x < x1; x++)
                        c.Set8(x, y, barR[bi], barG[bi], barB[bi]);
            }

            int wedgeY0 = gradH + Math.Max(2, (int)Math.Round(4 * s));
            if (wedgeY0 > qh - 2) wedgeY0 = qh - 2;
            int contW = (int)(0.55 * qw);
            for (int y = wedgeY0; y < qh; y++)
            {
                for (int x = 0; x < contW; x++)
                {
                    double gv = x / Math.Max(1.0, contW - 1);
                    c.Set(x, y, gv, gv, gv);
                }
                for (int x = contW; x < qw; x++)
                {
                    int step = (int)((long)(x - contW) * 16 / Math.Max(1, qw - contW));
                    if (step > 15) step = 15;
                    double gv = step / 15.0;
                    c.Set(x, y, gv, gv, gv);
                }
            }

            // ---- Quadrant 2: checkerboards + line-pair resolution wedges ----
            int q2x = mx;
            int q2y = 0;
            int pad = Math.Max(2, (int)Math.Round(6 * s));
            int innerW = qw - 2 * pad;
            int innerH = qh - 2 * pad;
            if (innerW < 8) innerW = 8;
            if (innerH < 8) innerH = 8;
            int topH = Math.Max(4, (int)(0.48 * innerH));
            int gap = Math.Max(2, (int)Math.Round(5 * s));
            int cellW = (innerW - 3 * gap) / 4;
            if (cellW < 2) cellW = 2;
            for (int pi = 0; pi < 4; pi++)
            {
                int px0 = q2x + pad + pi * (cellW + gap);
                int py0 = q2y + pad;
                for (int y = 0; y < topH; y++)
                {
                    for (int x = 0; x < cellW; x++)
                    {
                        if (pi == 3)
                        {
                            if (((x + y) & 1) == 0) c.Set8(px0 + x, py0 + y, 255, 0, 0);
                            else c.Set8(px0 + x, py0 + y, 0, 255, 255);
                        }
                        else
                        {
                            int col;
                            if (pi == 0) col = ((x + y) & 1) == 0 ? 255 : 0;
                            else if (pi == 1) col = (((x >> 1) + (y >> 1)) & 1) == 0 ? 255 : 0;
                            else col = (((x >> 2) + (y >> 2)) & 1) == 0 ? 255 : 0;
                            c.Set8(px0 + x, py0 + y, col, col, col);
                        }
                    }
                }
            }

            int wy0 = q2y + pad + topH + gap * 2;
            int wyH = q2y + qh - pad - wy0;
            if (wyH < 4) wyH = 4;
            int wColW = (innerW - 2 * gap) / 3;
            if (wColW < 2) wColW = 2;
            int[] periods = new int[] { 1, 2, 3, 4, 6, 8 };
            for (int wi = 0; wi < 3; wi++)
            {
                int wx0 = q2x + pad + wi * (wColW + gap);
                for (int y = 0; y < wyH; y++)
                {
                    int band = (int)((long)y * periods.Length / Math.Max(1, wyH));
                    if (band >= periods.Length) band = periods.Length - 1;
                    int p = (int)Math.Round(periods[band] * Math.Max(0.6, s));
                    if (p < 1) p = 1;
                    int bandStart = (int)((long)band * wyH / periods.Length);
                    int ly = y - bandStart;
                    for (int x = 0; x < wColW; x++)
                    {
                        bool on;
                        if (wi == 0) on = ((ly / p) & 1) == 0;
                        else if (wi == 1) on = ((x / p) & 1) == 0;
                        else on = (((x + ly) / p) & 1) == 0;
                        int v = on ? 255 : 0;
                        c.Set8(wx0 + x, wy0 + y, v, v, v);
                    }
                }
            }

            // ---- Quadrant 3: 1px hairline concentric rings + Siemens star ----
            int q3y = my;
            double cx = qw * 0.5;
            double cy = q3y + qh * 0.5;
            double rMax = 0.47 * Math.Min(qw, qh);
            double rStar = rMax * 0.56;
            int spokes = 48;
            for (int y = q3y; y < q3y + qh && y < H; y++)
            {
                for (int x = 0; x < qw && x < W; x++)
                {
                    double dx = x + 0.5 - cx;
                    double dy = y + 0.5 - cy;
                    double d = Math.Sqrt(dx * dx + dy * dy);
                    if (d <= rStar)
                    {
                        double ang = Math.Atan2(dy, dx);
                        double u = (ang / (2.0 * Math.PI) + 0.5) * spokes;
                        int sector = (int)Math.Floor(u);
                        int v = ((sector & 1) == 0) ? 255 : 0;
                        c.Set(x, y, v, v, v);
                        if (d > rStar - 1.5) c.Set8(x, y, 230, 236, 255);
                        if (d < Math.Max(2.0, 4.0 * s)) c.Set8(x, y, 230, 44, 52);
                    }
                    else if (d <= rMax)
                    {
                        int dd = (int)Math.Floor(d - rStar);
                        bool ring = (dd % 3) == 0;
                        c.Set8(x, y, ring ? 236 : 10, ring ? 242 : 12, ring ? 255 : 18);
                    }
                    else
                    {
                        c.Set8(x, y, 12, 14, 20);
                    }
                }
            }

            // ---- Quadrant 4 base (typography + Bauhaus drawn in overlay) ----
            for (int y = my; y < H; y++)
                for (int x = mx; x < W; x++)
                    c.Set8(x, y, 13, 15, 19);

            // 1px quadrant dividers
            for (int x = 0; x < W; x++) c.Set8(x, my, 70, 76, 90);
            for (int y = 0; y < H; y++) c.Set8(mx, y, 70, 76, 90);
        }

        static void DrawFittedText(Graphics g, string text, string family, FontStyle style, float sizePt, float maxWidth, Color color, float x, float y, out float height)
        {
            float size = Math.Max(0.8f, sizePt);
            height = size * 1.35f;
            using (Font test = new Font(family, size, style, GraphicsUnit.Point))
            {
                SizeF sz = g.MeasureString(text, test, 100000, StringFormat.GenericTypographic);
                if (sz.Width > maxWidth && sz.Width > 0.01f)
                {
                    size = Math.Max(0.8f, size * (maxWidth / sz.Width) * 0.985f);
                }
            }
            using (Font f = new Font(family, size, style, GraphicsUnit.Point))
            using (SolidBrush br = new SolidBrush(color))
            {
                StringFormat sf = (StringFormat)StringFormat.GenericTypographic.Clone();
                sf.FormatFlags |= StringFormatFlags.NoWrap;
                sf.Trimming = StringTrimming.None;
                g.DrawString(text, f, br, x, y, sf);
                SizeF sz2 = g.MeasureString(text, f, 100000, sf);
                height = sz2.Height;
                sf.Dispose();
            }
        }

        static void DrawDetailOverlay(Graphics g, int W, int H)
        {
            int mx = W / 2;
            int my = H / 2;
            float s = (float)Math.Min(W / 1280.0, H / 720.0);
            g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.PixelOffsetMode = PixelOffsetMode.HighQuality;
            g.SetClip(new Rectangle(mx, my, W - mx, H - my));

            float qx = mx;
            float qy = my;
            float bx = qx + 8f * s;
            float bw = W - qx - 16f * s;

            // Dark typography block: 40pt / 24pt / 14pt
            float by = qy + 8f * s;
            float bh = 142f * s;
            using (SolidBrush b = new SolidBrush(Color.FromArgb(14, 17, 23))) g.FillRectangle(b, bx, by, bw, bh);
            using (Pen p = new Pen(Color.FromArgb(70, 80, 96), 1f)) g.DrawRectangle(p, bx, by, bw, bh);
            float cy = by + 3f * s;
            float th;
            string header = string.Format(CultureInfo.InvariantCulture, "RASTRA FX {0}x{1}", W, H);
            DrawFittedText(g, header, "Consolas", FontStyle.Bold, 40f * s, bw - 16f * s, Color.FromArgb(244, 246, 250), bx + 8f * s, cy, out th);
            cy += th * 0.92f;
            DrawFittedText(g, "AaBbCc 0123456789", "Consolas", FontStyle.Bold, 24f * s, bw - 16f * s, Color.FromArgb(244, 246, 250), bx + 8f * s, cy, out th);
            cy += th * 0.92f;
            DrawFittedText(g, "9pt 14pt 24pt 40pt sharpness 0123456789 AaBbCc", "Consolas", FontStyle.Regular, 14f * s, bw - 16f * s, Color.FromArgb(244, 246, 250), bx + 8f * s, cy, out th);

            // Light typography block: 24pt / 9pt
            float ly = qy + 156f * s;
            float lh = 96f * s;
            using (SolidBrush b = new SolidBrush(Color.FromArgb(244, 246, 250))) g.FillRectangle(b, bx, ly, bw, lh);
            using (Pen p = new Pen(Color.FromArgb(24, 28, 36), 1f)) g.DrawRectangle(p, bx, ly, bw, lh);
            float lcy = ly + 3f * s;
            DrawFittedText(g, "AaBbCc 0123456789", "Consolas", FontStyle.Bold, 24f * s, bw - 16f * s, Color.FromArgb(14, 17, 23), bx + 8f * s, lcy, out th);
            lcy += th * 0.92f;
            string lightLine = string.Format(CultureInfo.InvariantCulture, "RASTRA FX {0}x{1} crisp 9pt AaBbCc 0123456789 fine typography", W, H);
            DrawFittedText(g, lightLine, "Consolas", FontStyle.Regular, 9f * s, bw - 16f * s, Color.FromArgb(14, 17, 23), bx + 8f * s, lcy, out th);

            // High-contrast geometric Bauhaus strip
            float sy = qy + 258f * s;
            float sh = 94f * s;
            using (SolidBrush b = new SolidBrush(Color.FromArgb(240, 238, 230))) g.FillRectangle(b, bx, sy, bw, sh);
            float px = bx + 8f * s;
            float py = sy + 6f * s;
            using (SolidBrush red = new SolidBrush(Color.FromArgb(229, 57, 53)))
                g.FillEllipse(red, px + 4f * s, py + 10f * s, 68f * s, 68f * s);
            using (SolidBrush blue = new SolidBrush(Color.FromArgb(29, 78, 216)))
                g.FillRectangle(blue, px + 86f * s, py + 12f * s, 64f * s, 64f * s);
            using (SolidBrush yellow = new SolidBrush(Color.FromArgb(251, 192, 45)))
                g.FillPolygon(yellow, new PointF[] {
                    new PointF(px + 180f * s, py + 76f * s),
                    new PointF(px + 216f * s, py + 12f * s),
                    new PointF(px + 252f * s, py + 76f * s) });
            using (SolidBrush ink = new SolidBrush(Color.FromArgb(16, 19, 24)))
            {
                g.FillRectangle(ink, px + 272f * s, py + 18f * s, 84f * s, 9f * s);
                g.FillRectangle(ink, px + 272f * s, py + 40f * s, 56f * s, 9f * s);
                g.FillRectangle(ink, px + 272f * s, py + 62f * s, 100f * s, 9f * s);
            }
            using (SolidBrush cyan = new SolidBrush(Color.FromArgb(0, 172, 193)))
                g.FillEllipse(cyan, px + 398f * s, py + 12f * s, 64f * s, 64f * s);
            using (SolidBrush magenta = new SolidBrush(Color.FromArgb(216, 27, 170)))
                g.FillRectangle(magenta, px + 478f * s, py + 12f * s, 56f * s, 64f * s);
            using (Pen outline = new Pen(Color.FromArgb(16, 19, 24), Math.Max(1f, 2f * s)))
            {
                g.DrawRectangle(outline, px + 546f * s, py + 12f * s, 48f * s, 64f * s);
                g.DrawLine(outline, px + 546f * s, py + 12f * s, px + 594f * s, py + 76f * s);
                g.DrawLine(outline, px + 594f * s, py + 12f * s, px + 546f * s, py + 76f * s);
            }
        }

        public static void GenerateSources(string dir, string[] names, int width, int height)
        {
            Directory.CreateDirectory(dir);
            foreach (string rawName in names)
            {
                string name = rawName.Trim().ToUpperInvariant();
                if (name == "DARK")
                {
                    PixelCanvas c = new PixelCanvas(width, height);
                    DrawDark(c, width, height);
                    using (Bitmap bmp = c.ToBitmap())
                        bmp.Save(Path.Combine(dir, "dark_city_stars.png"), ImageFormat.Png);
                }
                else if (name == "BRIGHT")
                {
                    PixelCanvas c = new PixelCanvas(width, height);
                    DrawBright(c, width, height);
                    using (Bitmap bmp = c.ToBitmap())
                        bmp.Save(Path.Combine(dir, "bright_alpine_day.png"), ImageFormat.Png);
                }
                else if (name == "DETAIL")
                {
                    PixelCanvas c = new PixelCanvas(width, height);
                    DrawDetailBase(c, width, height);
                    using (Bitmap bmp = c.ToBitmap())
                    {
                        using (Graphics g = Graphics.FromImage(bmp))
                        {
                            DrawDetailOverlay(g, width, height);
                        }
                        bmp.Save(Path.Combine(dir, "color_detail_chart.png"), ImageFormat.Png);
                    }
                }
                else
                {
                    throw new ArgumentException("Unknown source name: " + rawName);
                }
            }
        }

        // -------------------------------------------------------------------
        // PNG validation + metrics
        // -------------------------------------------------------------------
        public static string ValidatePng(string path, int expectedWidth, int expectedHeight)
        {
            if (!File.Exists(path)) return "PNG was not created: " + path;
            FileInfo fi = new FileInfo(path);
            if (fi.Length <= 0) return "PNG is empty: " + path;
            try
            {
                using (Image img = Image.FromFile(path))
                {
                    if (img.Width != expectedWidth || img.Height != expectedHeight)
                    {
                        return string.Format(CultureInfo.InvariantCulture, "PNG size mismatch: {0}x{1}, expected {2}x{3}", img.Width, img.Height, expectedWidth, expectedHeight);
                    }
                }
            }
            catch (Exception ex)
            {
                return "PNG could not be decoded: " + ex.Message;
            }
            return null;
        }

        static void LoadRgb(string path, out int w, out int h, out float[] r, out float[] g, out float[] b)
        {
            using (Bitmap src0 = new Bitmap(path))
            {
                w = src0.Width;
                h = src0.Height;
                Bitmap work = src0;
                Bitmap conv = null;
                try
                {
                    if (src0.PixelFormat != PixelFormat.Format32bppArgb && src0.PixelFormat != PixelFormat.Format24bppRgb)
                    {
                        conv = new Bitmap(w, h, PixelFormat.Format32bppArgb);
                        using (Graphics gr = Graphics.FromImage(conv))
                        {
                            gr.CompositingMode = CompositingMode.SourceCopy;
                            gr.DrawImage(src0, new Rectangle(0, 0, w, h), 0, 0, w, h, GraphicsUnit.Pixel);
                        }
                        work = conv;
                    }
                    int bpp = work.PixelFormat == PixelFormat.Format32bppArgb ? 4 : 3;
                    BitmapData bd = work.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.ReadOnly, work.PixelFormat);
                    int stride = bd.Stride;
                    byte[] buf = new byte[stride * h];
                    try
                    {
                        Marshal.Copy(bd.Scan0, buf, 0, buf.Length);
                    }
                    finally
                    {
                        work.UnlockBits(bd);
                    }
                    int n = w * h;
                    r = new float[n];
                    g = new float[n];
                    b = new float[n];
                    const double inv255 = 1.0 / 255.0;
                    for (int y = 0; y < h; y++)
                    {
                        int row = y * stride;
                        int di = y * w;
                        for (int x = 0; x < w; x++)
                        {
                            int si = row + x * bpp;
                            b[di + x] = (float)(buf[si] * inv255);
                            g[di + x] = (float)(buf[si + 1] * inv255);
                            r[di + x] = (float)(buf[si + 2] * inv255);
                        }
                    }
                }
                finally
                {
                    if (conv != null) conv.Dispose();
                }
            }
        }

        static double HistPercentile(long[] hist, long total, double q)
        {
            double target = q * total;
            long cum = 0;
            for (int i = 0; i < 256; i++)
            {
                cum += hist[i];
                if (cum >= target && cum > 0) return i / 255.0;
            }
            return 1.0;
        }

        public static MetricResult ComputeMetrics(string cleanPath, string fxPath)
        {
            int w0, h0, w1, h1;
            float[] r0, g0, b0, r1, g1, b1;
            LoadRgb(cleanPath, out w0, out h0, out r0, out g0, out b0);
            LoadRgb(fxPath, out w1, out h1, out r1, out g1, out b1);
            if (w0 != w1 || h0 != h1)
            {
                throw new InvalidOperationException(string.Format(CultureInfo.InvariantCulture, "Dimension mismatch: clean {0}x{1}, fx {2}x{3}", w0, h0, w1, h1));
            }
            int W = w0;
            int H = h0;
            int n = W * H;
            if (W < 3 || H < 3) throw new InvalidOperationException("Image too small for metrics");

            float[] lc = new float[n];
            float[] lf = new float[n];
            for (int i = 0; i < n; i++)
            {
                lc[i] = (float)(0.2126 * r0[i] + 0.7152 * g0[i] + 0.0722 * b0[i]);
                lf[i] = (float)(0.2126 * r1[i] + 0.7152 * g1[i] + 0.0722 * b1[i]);
            }

            // 4-neighbor Laplacian variance over interior pixels
            double sumC = 0, sumC2 = 0, sumF = 0, sumF2 = 0;
            long lapCount = 0;
            for (int y = 1; y < H - 1; y++)
            {
                int row = y * W;
                for (int x = 1; x < W - 1; x++)
                {
                    int i = row + x;
                    double vc = (double)lc[i - 1] + lc[i + 1] + lc[i - W] + lc[i + W] - 4.0 * lc[i];
                    double vf = (double)lf[i - 1] + lf[i + 1] + lf[i - W] + lf[i + W] - 4.0 * lf[i];
                    sumC += vc;
                    sumC2 += vc * vc;
                    sumF += vf;
                    sumF2 += vf * vf;
                    lapCount++;
                }
            }
            double lapVarC = 0, lapVarF = 0;
            if (lapCount > 0)
            {
                double mc = sumC / lapCount;
                double mf = sumF / lapCount;
                lapVarC = sumC2 / lapCount - mc * mc;
                lapVarF = sumF2 / lapCount - mf * mf;
                if (lapVarC < 0) lapVarC = 0;
                if (lapVarF < 0) lapVarF = 0;
            }

            // Sobel gradient magnitude Pearson correlation + energy ratio
            double sA = 0, sB = 0, sA2 = 0, sB2 = 0, sAB = 0;
            long sCount = 0;
            for (int y = 1; y < H - 1; y++)
            {
                int row = y * W;
                for (int x = 1; x < W - 1; x++)
                {
                    int i = row + x;
                    double gxc = ((double)lc[i - W + 1] + 2.0 * lc[i + 1] + lc[i + W + 1]) - ((double)lc[i - W - 1] + 2.0 * lc[i - 1] + lc[i + W - 1]);
                    double gyc = ((double)lc[i + W - 1] + 2.0 * lc[i + W] + lc[i + W + 1]) - ((double)lc[i - W - 1] + 2.0 * lc[i - W] + lc[i - W + 1]);
                    double magc = Math.Sqrt(gxc * gxc + gyc * gyc);
                    double gxf = ((double)lf[i - W + 1] + 2.0 * lf[i + 1] + lf[i + W + 1]) - ((double)lf[i - W - 1] + 2.0 * lf[i - 1] + lf[i + W - 1]);
                    double gyf = ((double)lf[i + W - 1] + 2.0 * lf[i + W] + lf[i + W + 1]) - ((double)lf[i - W - 1] + 2.0 * lf[i - W] + lf[i - W + 1]);
                    double magf = Math.Sqrt(gxf * gxf + gyf * gyf);
                    sA += magf;
                    sB += magc;
                    sA2 += magf * magf;
                    sB2 += magc * magc;
                    sAB += magf * magc;
                    sCount++;
                }
            }
            double sobelR = 0;
            double energyRatio = 0;
            if (sCount > 0)
            {
                double denomA = sCount * sA2 - sA * sA;
                double denomB = sCount * sB2 - sB * sB;
                double denom = Math.Sqrt(Math.Max(0.0, denomA) * Math.Max(0.0, denomB));
                if (denom > 1e-18) sobelR = (sCount * sAB - sA * sB) / denom;
                if (sobelR > 1.0) sobelR = 1.0;
                if (sobelR < -1.0) sobelR = -1.0;
                double meanA = sA / sCount;
                double meanB = sB / sCount;
                energyRatio = meanA / Math.Max(meanB, 1e-12);
            }

            // Luminance histogram, clip/crush, MAE, mean/std
            long[] hist = new long[256];
            long highlight = 0;
            long shadow = 0;
            double maeSum = 0;
            double sumL = 0;
            double sumL2 = 0;
            for (int i = 0; i < n; i++)
            {
                double l = lf[i];
                int bin = (int)(l * 255.0 + 0.5);
                if (bin < 0) bin = 0;
                else if (bin > 255) bin = 255;
                hist[bin]++;
                if (l >= 0.985) highlight++;
                if (l <= 0.015) shadow++;
                maeSum += (Math.Abs(r1[i] - r0[i]) + Math.Abs(g1[i] - g0[i]) + Math.Abs(b1[i] - b0[i])) / 3.0;
                sumL += l;
                sumL2 += l * l;
            }
            double p1 = HistPercentile(hist, n, 0.01);
            double p99 = HistPercentile(hist, n, 0.99);
            double meanL = sumL / n;
            double varL = sumL2 / n - meanL * meanL;
            double stdL = Math.Sqrt(Math.Max(0.0, varL));

            MetricResult mr = new MetricResult();
            mr.Width = W;
            mr.Height = H;
            mr.LaplacianVarClean = lapVarC;
            mr.LaplacianVarFx = lapVarF;
            mr.LaplacianSharpnessRatio = lapVarF / Math.Max(lapVarC, 1e-12);
            mr.SobelEdgePreservation = sobelR;
            mr.SobelEnergyRatio = energyRatio;
            mr.P1Luma = p1;
            mr.P99Luma = p99;
            mr.DynamicRangeP99P1 = p99 - p1;
            mr.HighlightClipPct = highlight * 100.0 / n;
            mr.ShadowCrushPct = shadow * 100.0 / n;
            mr.MaeVsClean = maeSum / n;
            mr.MeanLuma = meanL;
            mr.StdLuma = stdL;
            return mr;
        }

        // -------------------------------------------------------------------
        // Annotated contact-sheet stitching
        // -------------------------------------------------------------------
        public static void BuildContactSheet(string outPath, string title, int columns, int tileW, int tileH,
            string[] imagePaths, string[] captions, int[] statusCodes)
        {
            int count = imagePaths == null ? 0 : imagePaths.Length;
            if (captions == null || captions.Length != count) throw new ArgumentException("captions length mismatch");
            if (statusCodes == null || statusCodes.Length != count) throw new ArgumentException("statusCodes length mismatch");
            if (count == 0) throw new ArgumentException("contact sheet needs at least one tile");

            const int stripH = 4;
            const int captionH = 36;
            const int gutter = 8;
            const int margin = 8;
            const int headerH = 44;
            int cellH = stripH + captionH + tileH;
            int cols = Math.Max(1, Math.Min(columns, count));
            int rows = (count + cols - 1) / cols;
            int sheetW = margin * 2 + cols * tileW + (cols - 1) * gutter;
            int sheetH = headerH + margin + rows * cellH + (rows - 1) * gutter + margin;
            string parent = Path.GetDirectoryName(outPath);
            if (!string.IsNullOrEmpty(parent)) Directory.CreateDirectory(parent);

            Color bg = Color.FromArgb(10, 13, 18);
            Color headerBg = Color.FromArgb(18, 22, 30);
            Color captionBg = Color.FromArgb(18, 22, 30);
            Color[] statuses = new Color[] { Color.FromArgb(48, 198, 124), Color.FromArgb(245, 165, 36), Color.FromArgb(229, 72, 77) };

            using (Bitmap sheet = new Bitmap(sheetW, sheetH, PixelFormat.Format32bppArgb))
            using (Graphics g = Graphics.FromImage(sheet))
            {
                g.Clear(bg);
                g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                g.CompositingQuality = CompositingQuality.HighQuality;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;

                using (SolidBrush hb = new SolidBrush(headerBg)) g.FillRectangle(hb, 0, 0, sheetW, headerH);
                using (SolidBrush accent = new SolidBrush(Color.FromArgb(0, 172, 193))) g.FillRectangle(accent, 0, 0, 4, headerH);
                using (Font tf = new Font("Consolas", 14f, FontStyle.Bold, GraphicsUnit.Point))
                using (SolidBrush tb = new SolidBrush(Color.FromArgb(242, 245, 250)))
                {
                    StringFormat sf = (StringFormat)StringFormat.GenericTypographic.Clone();
                    sf.FormatFlags |= StringFormatFlags.NoWrap;
                    g.DrawString(title ?? "", tf, tb, margin + 4f, (headerH - tf.GetHeight(g)) / 2f, sf);
                    sf.Dispose();
                }

                StringFormat capFmt = (StringFormat)StringFormat.GenericTypographic.Clone();
                capFmt.FormatFlags |= StringFormatFlags.NoWrap;
                capFmt.Trimming = StringTrimming.None;
                using (Font baseFont = new Font("Consolas", 11f, FontStyle.Bold, GraphicsUnit.Point))
                using (SolidBrush capBrush = new SolidBrush(Color.FromArgb(246, 248, 252)))
                using (SolidBrush phBrush = new SolidBrush(Color.FromArgb(26, 31, 41)))
                using (SolidBrush errBrush = new SolidBrush(Color.FromArgb(229, 72, 77)))
                {
                    for (int i = 0; i < count; i++)
                    {
                        int col = i % cols;
                        int row = i / cols;
                        int x = margin + col * (tileW + gutter);
                        int y = headerH + margin + row * (cellH + gutter);
                        int sc = ClampInt(statusCodes[i], 0, 2);
                        using (SolidBrush sb = new SolidBrush(statuses[sc])) g.FillRectangle(sb, x, y, tileW, stripH);
                        using (SolidBrush cb = new SolidBrush(captionBg)) g.FillRectangle(cb, x, y + stripH, tileW, captionH);

                        string cap = captions[i] ?? "";
                        SizeF sz = g.MeasureString(cap, baseFont, 100000, capFmt);
                        float fontSize = 11f;
                        float maxW = tileW - 12f;
                        if (sz.Width > maxW && sz.Width > 0.01f) fontSize = Math.Max(6f, 11f * maxW / sz.Width);
                        using (Font f = new Font("Consolas", fontSize, FontStyle.Bold, GraphicsUnit.Point))
                        {
                            SizeF sz2 = g.MeasureString(cap, f, 100000, capFmt);
                            float ty = y + stripH + (captionH - sz2.Height) / 2f;
                            g.DrawString(cap, f, capBrush, x + 6f, ty, capFmt);
                        }

                        Rectangle imgRect = new Rectangle(x, y + stripH + captionH, tileW, tileH);
                        string imgPath = imagePaths[i];
                        bool drawn = false;
                        if (!string.IsNullOrEmpty(imgPath) && File.Exists(imgPath))
                        {
                            try
                            {
                                using (Image img = Image.FromFile(imgPath))
                                {
                                    g.DrawImage(img, imgRect, 0, 0, img.Width, img.Height, GraphicsUnit.Pixel);
                                    drawn = true;
                                }
                            }
                            catch
                            {
                                drawn = false;
                            }
                        }
                        if (!drawn)
                        {
                            g.FillRectangle(phBrush, imgRect);
                            using (Font ef = new Font("Consolas", 16f, FontStyle.Bold, GraphicsUnit.Point))
                            {
                                SizeF es = g.MeasureString("RENDER FAILED", ef);
                                g.DrawString("RENDER FAILED", ef, errBrush, imgRect.X + (imgRect.Width - es.Width) / 2f, imgRect.Y + (imgRect.Height - es.Height) / 2f);
                            }
                        }
                        using (Pen border = new Pen(Color.FromArgb(42, 49, 64), 1f))
                            g.DrawRectangle(border, x, y, tileW - 1, cellH - 1);
                    }
                }
                capFmt.Dispose();
                sheet.Save(outPath, ImageFormat.Png);
            }
        }
    }
}
'@

if ($PSVersionTable.PSVersion.Major -ge 6) {
    # PowerShell 6+ / .NET Core: resolve System.Drawing.Common and its Windows-only helper assemblies.
    Add-Type -AssemblyName System.Drawing.Common
    $coreRefs = New-Object System.Collections.Generic.List[string]
    foreach ($candidate in @(
        [System.Drawing.Bitmap].Assembly.Location,
        [System.Drawing.Rectangle].Assembly.Location
    )) {
        if (-not [string]::IsNullOrWhiteSpace($candidate) -and -not $coreRefs.Contains($candidate)) {
            $coreRefs.Add($candidate)
        }
    }
    foreach ($asmName in @(
        "System.Private.Windows.Core",
        "System.Private.Windows.GdiPlus",
        "System.Runtime",
        "System.Collections",
        "System.Runtime.InteropServices"
    )) {
        try {
            $asm = [System.Reflection.Assembly]::Load($asmName)
            if (-not [string]::IsNullOrWhiteSpace($asm.Location) -and -not $coreRefs.Contains($asm.Location)) {
                $coreRefs.Add($asm.Location)
            }
        } catch {
            # Optional helper assembly not present on this runtime version.
        }
    }
    Add-Type -TypeDefinition $csharpSource -Language CSharp -ReferencedAssemblies @($coreRefs.ToArray())
} else {
    Add-Type -TypeDefinition $csharpSource -Language CSharp -ReferencedAssemblies @("System.Drawing")
}

# ---------------------------------------------------------------------------
# Process isolation helpers (same pattern as scripts/windows-fx-perf.ps1)
# ---------------------------------------------------------------------------
$script:SpawnedPids = New-Object 'System.Collections.Generic.HashSet[int]'

function ConvertTo-NativeArgument([string]$Value) {
    $escaped = [regex]::Replace($Value, '(\\*)"', '$1$1\"')
    $escaped = [regex]::Replace($escaped, '(\\+)$', '$1$1')
    return '"' + $escaped + '"'
}

function Stop-RastraProcessTree {
    param(
        [Parameter(Mandatory = $true)]
        [Diagnostics.Process]$Process,

        [int]$WaitMs = 5000
    )

    try {
        if ($Process.HasExited) { return $true }
    } catch {
        return $true
    }

    $pidToKill = $Process.Id
    $prevEap = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        & taskkill.exe /PID $pidToKill /T /F 2>$null | Out-Null
    } catch {
        # Fall back to Stop-Process below if taskkill is unavailable.
    } finally {
        $ErrorActionPreference = $prevEap
    }

    if (-not $Process.WaitForExit($WaitMs)) {
        try {
            if (-not $Process.HasExited) {
                Stop-Process -Id $pidToKill -Force -ErrorAction SilentlyContinue
            }
        } catch {
            # Final WaitForExit below determines whether termination succeeded.
        }
        return [bool]$Process.WaitForExit($WaitMs)
    }
    return $true
}

function Assert-NoSpawnedRastraAlive {
    $lingering = @()
    foreach ($trackedPid in @($script:SpawnedPids)) {
        $alive = Get-Process -Id $trackedPid -ErrorAction SilentlyContinue
        if ($null -ne $alive) {
            $prevEap = $ErrorActionPreference
            try {
                $ErrorActionPreference = 'Continue'
                & taskkill.exe /PID $trackedPid /T /F 2>$null | Out-Null
            } catch {
                Stop-Process -Id $trackedPid -Force -ErrorAction SilentlyContinue
            } finally {
                $ErrorActionPreference = $prevEap
            }
            Start-Sleep -Milliseconds 100
            $stillAlive = Get-Process -Id $trackedPid -ErrorAction SilentlyContinue
            if ($null -ne $stillAlive) { $lingering += $trackedPid }
        }
    }
    if ($lingering.Count -gt 0) {
        throw "Spawned rastra PID(s) still running after cleanup: $($lingering -join ', ')"
    }
}

function Invoke-RastraProcess {
    param(
        [Parameter(Mandatory = $true)]
        [string[]]$Arguments,

        [ValidateRange(1, 3600000)]
        [int]$TimeoutMs = 120000
    )

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $script:Binary
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Arguments = (($Arguments | ForEach-Object {
        ConvertTo-NativeArgument $_
    }) -join ' ')

    $process = New-Object System.Diagnostics.Process
    $process.StartInfo = $psi
    $stopwatch = [Diagnostics.Stopwatch]::StartNew()
    $started = $false
    $timedOut = $false
    try {
        if (-not $process.Start()) {
            throw "Failed to start $($script:Binary)"
        }
        $started = $true
        [void]$script:SpawnedPids.Add($process.Id)
        $stdoutTask = $process.StandardOutput.ReadToEndAsync()
        $stderrTask = $process.StandardError.ReadToEndAsync()

        if (-not $process.WaitForExit($TimeoutMs)) {
            $timedOut = $true
            $stopwatch.Stop()
            [void](Stop-RastraProcessTree -Process $process -WaitMs 5000)
            return [pscustomobject]@{
                Ok = $false
                ExitCode = -1
                TimedOut = $true
                Output = ""
                Error = "rastra timed out after $TimeoutMs ms: $($Arguments -join ' ')"
                ElapsedMs = [math]::Round($stopwatch.Elapsed.TotalMilliseconds, 1)
            }
        }

        $process.WaitForExit()
        $stopwatch.Stop()
        $stdout = $stdoutTask.Result
        $stderr = $stderrTask.Result
        $exitCode = $process.ExitCode

        return [pscustomobject]@{
            Ok = ($exitCode -eq 0)
            ExitCode = $exitCode
            TimedOut = $false
            Output = $stdout
            Error = $stderr
            ElapsedMs = [math]::Round($stopwatch.Elapsed.TotalMilliseconds, 1)
        }
    } catch {
        $stopwatch.Stop()
        return [pscustomobject]@{
            Ok = $false
            ExitCode = -1
            TimedOut = $timedOut
            Output = ""
            Error = $_.Exception.Message
            ElapsedMs = [math]::Round($stopwatch.Elapsed.TotalMilliseconds, 1)
        }
    } finally {
        if ($started) {
            try {
                if (-not $process.HasExited) {
                    [void](Stop-RastraProcessTree -Process $process -WaitMs 5000)
                }
            } catch {
                # Process already gone.
            }
            try { [void]$script:SpawnedPids.Remove($process.Id) } catch { }
        }
        if ($null -ne $stopwatch) { $stopwatch.Stop() }
        $process.Dispose()
    }
}

function Convert-MetricReport {
    param([Parameter(Mandatory = $true)]$Metric)

    return [pscustomobject]@{
        laplacian_sharpness_ratio = [math]::Round([double]$Metric.LaplacianSharpnessRatio, 4)
        laplacian_var_clean = [math]::Round([double]$Metric.LaplacianVarClean, 6)
        laplacian_var_fx = [math]::Round([double]$Metric.LaplacianVarFx, 6)
        sobel_edge_preservation = [math]::Round([double]$Metric.SobelEdgePreservation, 4)
        sobel_energy_ratio = [math]::Round([double]$Metric.SobelEnergyRatio, 4)
        p1_luma = [math]::Round([double]$Metric.P1Luma, 4)
        p99_luma = [math]::Round([double]$Metric.P99Luma, 4)
        dynamic_range_p99_p1 = [math]::Round([double]$Metric.DynamicRangeP99P1, 4)
        highlight_clip_pct = [math]::Round([double]$Metric.HighlightClipPct, 3)
        shadow_crush_pct = [math]::Round([double]$Metric.ShadowCrushPct, 3)
        mae_vs_clean = [math]::Round([double]$Metric.MaeVsClean, 4)
        mean_luma = [math]::Round([double]$Metric.MeanLuma, 4)
        std_luma = [math]::Round([double]$Metric.StdLuma, 4)
    }
}

function Write-JsonReport {
    param(
        [Parameter(Mandatory = $true)]
        [object]$Report,

        [string]$Path
    )

    if ([string]::IsNullOrWhiteSpace($Path)) { return }
    $parent = [IO.Path]::GetDirectoryName($Path)
    if (-not [string]::IsNullOrWhiteSpace($parent)) {
        New-Item -ItemType Directory -Force -Path $parent | Out-Null
    }
    $json = $Report | ConvertTo-Json -Depth 10
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllText($Path, $json + "`n", $utf8NoBom)
}

# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------
$originalTemp = [IO.Path]::GetTempPath()
$runRoot = Join-Path $originalTemp ("rastra-fx-quality-" + [Guid]::NewGuid().ToString("N"))

if ($script:OutDirProvided) {
    $outRoot = $OutDir
} else {
    $outRoot = $runRoot
}
if (-not [string]::IsNullOrWhiteSpace($JsonOut)) {
    if ($JsonOut.StartsWith($runRoot, [StringComparison]::OrdinalIgnoreCase)) {
        throw "JsonOut must be outside the internal temporary directory"
    }
}
if ([string]::IsNullOrWhiteSpace($JsonOut) -and $script:OutDirProvided) {
    $JsonOut = Join-Path $outRoot "metrics.json"
}

if ($script:OutDirProvided -and $outRoot.StartsWith($runRoot, [StringComparison]::OrdinalIgnoreCase)) {
    throw "OutDir must not point into the internal temporary directory"
}

if ($KeepRaw -and -not $script:OutDirProvided) {
    Write-Warning "KeepRaw was set without -OutDir; raw PNGs live in the temporary directory and will be removed on exit."
}

$environmentNames = @(
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "HOME",
    "TEMP",
    "TMP",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "RASTRA_CATALOG_V2_DIR",
    "BP_FX_FORCE_WARP",
    "RASTRA_GRAPHICS_GRACE_MS",
    "RASTRA_KEEP_PREVIEW_PNG",
    "RASTRA_PERF_LOG"
)

$originalEnvironment = @{}
foreach ($name in $environmentNames) {
    $originalEnvironment[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
}

$failure = $null
$cleanupFailure = $null
$version = "unknown"
$rows = New-Object System.Collections.Generic.List[object]
$contactSheets = New-Object System.Collections.Generic.List[string]
$sourcesReport = New-Object System.Collections.Generic.List[object]
$failedCount = 0
$flaggedTotal = 0
$flagCounts = @{
    BLURRY = 0
    WASHED_OUT = 0
    CRUSHED = 0
    CLIPPED = 0
    NEAR_NOOP = 0
}
$runStopwatch = [Diagnostics.Stopwatch]::StartNew()

try {
    New-Item -ItemType Directory -Force -Path $runRoot | Out-Null
    $sourceDir = Join-Path $runRoot "sources"
    New-Item -ItemType Directory -Force -Path $sourceDir | Out-Null
    $script:OutRoot = $outRoot

    $keepRawPersist = ($KeepRaw -and $script:OutDirProvided)
    if ($keepRawPersist) {
        $rawDir = Join-Path $outRoot "raw"
    } else {
        $rawDir = Join-Path $runRoot "raw"
    }
    New-Item -ItemType Directory -Force -Path $rawDir | Out-Null
    if ($script:OutDirProvided) {
        New-Item -ItemType Directory -Force -Path $outRoot | Out-Null
    }

    # Isolated environment
    $isolatedAppData = Join-Path $runRoot "appdata\Roaming"
    $isolatedLocalAppData = Join-Path $runRoot "appdata\Local"
    $isolatedHome = Join-Path $runRoot "home"
    $isolatedTemp = Join-Path $runRoot "temp"
    foreach ($directory in @($isolatedAppData, $isolatedLocalAppData, $isolatedHome, $isolatedTemp)) {
        New-Item -ItemType Directory -Force -Path $directory | Out-Null
    }
    $isolatedEnvironment = @{
        "APPDATA" = $isolatedAppData
        "LOCALAPPDATA" = $isolatedLocalAppData
        "USERPROFILE" = $isolatedHome
        "HOME" = $isolatedHome
        "TEMP" = $isolatedTemp
        "TMP" = $isolatedTemp
        "TMPDIR" = $isolatedTemp
        "XDG_CONFIG_HOME" = Join-Path $isolatedHome ".config"
        "XDG_CACHE_HOME" = Join-Path $isolatedHome ".cache"
        "XDG_DATA_HOME" = Join-Path $isolatedHome ".local\share"
        "RASTRA_CATALOG_V2_DIR" = "none"
        "BP_FX_FORCE_WARP" = "0"
        "RASTRA_GRAPHICS_GRACE_MS" = "2000"
        "RASTRA_KEEP_PREVIEW_PNG" = $null
        "RASTRA_PERF_LOG" = $null
    }
    foreach ($name in $isolatedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($name, $isolatedEnvironment[$name], "Process")
    }

    # Version probe
    $versionResult = Invoke-RastraProcess -Arguments @("--version") -TimeoutMs 30000
    if (-not $versionResult.Ok) {
        throw "rastra --version failed ($($versionResult.ExitCode)): $($versionResult.Error)"
    }
    $versionText = ([string]$versionResult.Output).Trim()
    if ($versionText -notmatch '^rastra\s+([0-9]+\.[0-9]+\.[0-9]+)') {
        throw "Unable to parse rastra version: $versionText"
    }
    $version = $Matches[1]

    # Generate test sources
    Write-Host ("Generating {0} synthetic source image(s) at {1}x{2}..." -f $orderedSources.Count, $Width, $Height)
    [RastraFxQuality.ImageOps]::GenerateSources($sourceDir, [string[]]$orderedSources, $Width, $Height)

    $sourceCleanMetrics = @{}
    $sourceCleanPath = @{}
    $sourceCleanCaptions = @{}
    foreach ($src in $orderedSources) {
        $cleanPath = Join-Path $sourceDir $sourceFiles[$src]
        $cm = [RastraFxQuality.ImageOps]::ComputeMetrics($cleanPath, $cleanPath)
        $cmRow = Convert-MetricReport -Metric $cm
        $sourceCleanMetrics[$src] = $cmRow
        $sourceCleanPath[$src] = $cleanPath
        $cleanCaption = [string]::Format($inv, "[CLEAN {0} | sharp=1.00 | DR={1:F2} | LapVar={2:0.00000} | luma={3:F2}]", $src, [double]$cmRow.dynamic_range_p99_p1, [double]$cmRow.laplacian_var_clean, [double]$cmRow.mean_luma)
        $sourceCleanCaptions[$src] = $cleanCaption
        $sourcesReport.Add([pscustomobject]@{
            name = $src
            file = [IO.Path]::GetFileName($cleanPath)
            width = $Width
            height = $Height
            clean = $cmRow
        })
    }

    # 00_SOURCES.png overview sheet
    $srcImages = New-Object System.Collections.Generic.List[string]
    $srcCaptions = New-Object System.Collections.Generic.List[string]
    $srcStatuses = New-Object System.Collections.Generic.List[int]
    foreach ($src in $orderedSources) {
        $srcImages.Add($sourceCleanPath[$src])
        $srcCaptions.Add($sourceCleanCaptions[$src])
        $srcStatuses.Add(0)
    }
    $sourcesSheetPath = Join-Path $outRoot "00_SOURCES.png"
    $sourcesTitle = "RASTRA FX QUALITY | CLEAN SOURCES | ${Width}x${Height}"
    [RastraFxQuality.ImageOps]::BuildContactSheet(
        $sourcesSheetPath,
        $sourcesTitle,
        $orderedSources.Count,
        600,
        338,
        $srcImages.ToArray(),
        $srcCaptions.ToArray(),
        $srcStatuses.ToArray()
    )
    $contactSheets.Add("00_SOURCES.png")

    Write-Host ("Catalog: {0} FX selected | categories: {1} | sources: {2} | {3} renders expected" -f $selectedFxCount, ($orderedCategories -join ","), ($orderedSources -join ","), ($selectedFxCount * $orderedSources.Count))

    foreach ($src in $orderedSources) {
        $cleanPath = $sourceCleanPath[$src]
        $cleanCaption = $sourceCleanCaptions[$src]

        foreach ($cat in $orderedCategories) {
            $catEntries = @($selectedByCategory[$cat])
            if ($catEntries.Count -eq 0) { continue }

            $sheetImages = New-Object System.Collections.Generic.List[string]
            $sheetCaptions = New-Object System.Collections.Generic.List[string]
            $sheetStatuses = New-Object System.Collections.Generic.List[int]
            $rawToDelete = New-Object System.Collections.Generic.List[string]
            $sheetImages.Add($cleanPath)
            $sheetCaptions.Add($cleanCaption)
            $sheetStatuses.Add(0)

            $catStopwatch = [Diagnostics.Stopwatch]::StartNew()
            $catFlagged = 0

            foreach ($entry in $catEntries) {
                $modeName = [string]$entry.Mode
                $rawName = "{0}__{1}__{2}.png" -f $src, $cat, $modeName
                $rawPath = Join-Path $rawDir $rawName

                $render = Invoke-RastraProcess -Arguments @(
                    "smoke-render",
                    $cleanPath,
                    $rawPath,
                    "--fx", $modeName,
                    "--width", [string]$Width,
                    "--height", [string]$Height,
                    "--time", $timeText
                ) -TimeoutMs 120000

                $errorText = $null
                $metricRow = $null
                if (-not $render.Ok) {
                    if ($render.TimedOut) {
                        $errorText = "timeout after 120000 ms"
                    } else {
                        $errorText = "exit=$($render.ExitCode): $(([string]$render.Error).Trim())"
                    }
                } elseif (-not (Test-Path -LiteralPath $rawPath -PathType Leaf)) {
                    $errorText = "renderer exit=0 but output PNG missing"
                } else {
                    $sizeErr = [RastraFxQuality.ImageOps]::ValidatePng($rawPath, $Width, $Height)
                    if ($null -ne $sizeErr) {
                        $errorText = [string]$sizeErr
                    } else {
                        try {
                            $m = [RastraFxQuality.ImageOps]::ComputeMetrics($cleanPath, $rawPath)
                            $metricRow = Convert-MetricReport -Metric $m
                        } catch {
                            $errorText = "metrics failed: $($_.Exception.Message)"
                        }
                    }
                }

                if ($null -ne $errorText) {
                    $errorText = ([string]$errorText -replace '\s+', ' ').Trim()
                    if ($errorText.Length -gt 160) { $errorText = $errorText.Substring(0, 160) }
                    $failedCount++
                    $catFlagged++
                    $rows.Add([pscustomobject]@{
                        category = $cat
                        mode = $modeName
                        code = [int]$entry.Code
                        kind = [string]$entry.Kind
                        source = $src
                        width = $Width
                        height = $Height
                        compile_render_ms = [double]$render.ElapsedMs
                        laplacian_sharpness_ratio = $null
                        laplacian_var_clean = $null
                        laplacian_var_fx = $null
                        sobel_edge_preservation = $null
                        sobel_energy_ratio = $null
                        p1_luma = $null
                        p99_luma = $null
                        dynamic_range_p99_p1 = $null
                        highlight_clip_pct = $null
                        shadow_crush_pct = $null
                        mae_vs_clean = $null
                        mean_luma = $null
                        std_luma = $null
                        flags = @()
                        error = $errorText
                    })
                    $sheetImages.Add("")
                    $sheetCaptions.Add([string]::Format($inv, "{0} | ERROR: {1}", $modeName, $errorText))
                    $sheetStatuses.Add(2)
                    Write-Host ("  ERROR {0}: {1}" -f $modeName, $errorText)
                } else {
                    $flags = New-Object System.Collections.Generic.List[string]
                    if ([double]$metricRow.laplacian_sharpness_ratio -lt 0.45) { $flags.Add("BLURRY") }
                    if ([double]$metricRow.dynamic_range_p99_p1 -lt 0.55) { $flags.Add("WASHED_OUT") }
                    if ([double]$metricRow.shadow_crush_pct -gt 25.0) { $flags.Add("CRUSHED") }
                    if ([double]$metricRow.highlight_clip_pct -gt 15.0) { $flags.Add("CLIPPED") }
                    if ([double]$metricRow.mae_vs_clean -lt 0.015) { $flags.Add("NEAR_NOOP") }

                    $status = 0
                    if ($flags.Contains("BLURRY") -or $flags.Contains("NEAR_NOOP")) {
                        $status = 2
                        $catFlagged++
                    } elseif ($flags.Contains("WASHED_OUT") -or $flags.Contains("CRUSHED") -or $flags.Contains("CLIPPED")) {
                        $status = 1
                        $catFlagged++
                    }
                    if ($flags.Count -gt 0) {
                        $flaggedTotal++
                        foreach ($f in $flags) { $flagCounts[$f] = [int]$flagCounts[$f] + 1 }
                    }

                    $rows.Add([pscustomobject]@{
                        category = $cat
                        mode = $modeName
                        code = [int]$entry.Code
                        kind = [string]$entry.Kind
                        source = $src
                        width = $Width
                        height = $Height
                        compile_render_ms = [double]$render.ElapsedMs
                        laplacian_sharpness_ratio = [double]$metricRow.laplacian_sharpness_ratio
                        laplacian_var_clean = [double]$metricRow.laplacian_var_clean
                        laplacian_var_fx = [double]$metricRow.laplacian_var_fx
                        sobel_edge_preservation = [double]$metricRow.sobel_edge_preservation
                        sobel_energy_ratio = [double]$metricRow.sobel_energy_ratio
                        p1_luma = [double]$metricRow.p1_luma
                        p99_luma = [double]$metricRow.p99_luma
                        dynamic_range_p99_p1 = [double]$metricRow.dynamic_range_p99_p1
                        highlight_clip_pct = [double]$metricRow.highlight_clip_pct
                        shadow_crush_pct = [double]$metricRow.shadow_crush_pct
                        mae_vs_clean = [double]$metricRow.mae_vs_clean
                        mean_luma = [double]$metricRow.mean_luma
                        std_luma = [double]$metricRow.std_luma
                        flags = @($flags.ToArray())
                        error = $null
                    })

                    $sheetImages.Add($rawPath)
                    $caption = [string]::Format(
                        $inv,
                        "{0} | sharp={1:F2} | DR={2:F2} | sobel={3:F2} | mae={4:F2}",
                        $modeName,
                        [double]$metricRow.laplacian_sharpness_ratio,
                        [double]$metricRow.dynamic_range_p99_p1,
                        [double]$metricRow.sobel_edge_preservation,
                        [double]$metricRow.mae_vs_clean
                    )
                    $sheetCaptions.Add($caption)
                    $sheetStatuses.Add($status)
                    if (-not $keepRawPersist) { $rawToDelete.Add($rawPath) }
                }
            }

            $catStopwatch.Stop()
            $sheetName = "sheet_${cat}_${src}.png"
            $sheetPath = Join-Path $outRoot $sheetName
            $sheetTitle = "RASTRA FX QUALITY | $cat | $src | ${Width}x${Height} | t=${timeText}s"
            [RastraFxQuality.ImageOps]::BuildContactSheet(
                $sheetPath,
                $sheetTitle,
                4,
                480,
                270,
                $sheetImages.ToArray(),
                $sheetCaptions.ToArray(),
                $sheetStatuses.ToArray()
            )
            $contactSheets.Add($sheetName)

            if (-not $keepRawPersist) {
                foreach ($p in $rawToDelete) {
                    if (Test-Path -LiteralPath $p) {
                        Remove-Item -LiteralPath $p -Force
                    }
                }
            }

            Write-Host ("[{0}] {1}: {2} FX in {3:F1}s | flagged={4} | sheet={5}" -f $src, $cat, $catEntries.Count, ($catStopwatch.Elapsed.TotalMilliseconds / 1000.0), $catFlagged, $sheetName)
        }
    }

    $runStopwatch.Stop()

    # Compile stats
    $totalMs = 0.0
    $msValues = New-Object System.Collections.Generic.List[double]
    foreach ($r in $rows) {
        $v = [double]$r.compile_render_ms
        $msValues.Add($v)
        $totalMs += $v
    }
    $msCount = $msValues.Count
    $meanMs = 0.0
    $medianMs = 0.0
    $maxMs = 0.0
    if ($msCount -gt 0) {
        $meanMs = $totalMs / $msCount
        $sorted = @($msValues | Sort-Object)
        if (($msCount % 2) -eq 1) {
            $medianMs = [double]$sorted[[int]($msCount / 2)]
        } else {
            $medianMs = ([double]$sorted[[int]($msCount / 2) - 1] + [double]$sorted[[int]($msCount / 2)]) / 2.0
        }
        $maxMs = [double](($msValues | Measure-Object -Maximum).Maximum)
    }

    $modesForReport = @(if ($useModeFilter) { $modeFilter.ToArray() } else { @() })
    $report = [pscustomobject]@{
        tool = "windows-fx-quality"
        version = $version
        binary = $script:Binary
        binary_sha256 = (Get-FileHash -LiteralPath $script:Binary -Algorithm SHA256).Hash.ToLowerInvariant()
        utc = [DateTime]::UtcNow.ToString("o")
        width = $Width
        height = $Height
        time_sec = $TimeSec
        filters = [pscustomobject]@{
            categories = @($orderedCategories)
            modes = $modesForReport
            sources = @($orderedSources)
        }
        summary = [pscustomobject]@{
            total_fx_selected = $selectedFxCount
            total_renders = $rows.Count
            failed_renders = $failedCount
            flagged_renders = $flaggedTotal
            total_elapsed_sec = [math]::Round($runStopwatch.Elapsed.TotalSeconds, 2)
            compile_render_ms_total = [math]::Round($totalMs, 1)
            compile_render_ms_mean = [math]::Round($meanMs, 1)
            compile_render_ms_median = [math]::Round($medianMs, 1)
            compile_render_ms_max = [math]::Round($maxMs, 1)
            flags = [pscustomobject]@{
                BLURRY = [int]$flagCounts["BLURRY"]
                WASHED_OUT = [int]$flagCounts["WASHED_OUT"]
                CRUSHED = [int]$flagCounts["CRUSHED"]
                CLIPPED = [int]$flagCounts["CLIPPED"]
                NEAR_NOOP = [int]$flagCounts["NEAR_NOOP"]
            }
        }
        sources = @($sourcesReport.ToArray())
        fx = @($rows.ToArray())
        contact_sheets = @($contactSheets.ToArray())
        notes = @(
            "Metrics computed from LockBits BGRA/BGR buffers; Rec.709 luma = 0.2126*R + 0.7152*G + 0.0722*B.",
            "laplacian_sharpness_ratio = var(Laplacian(fx)) / max(var(Laplacian(clean)), 1e-12) over interior pixels.",
            "sobel_edge_preservation = Pearson correlation of Sobel gradient magnitudes (fx vs clean).",
            "dynamic_range_p99_p1 from exact 256-bin luma histogram; clip/crush thresholds 0.985 / 0.015.",
            "Flags: BLURRY(<0.45 sharp), WASHED_OUT(DR<0.55), CRUSHED(shadow>25%), CLIPPED(highlight>15%), NEAR_NOOP(mae<0.015).",
            "compile_render_ms is full smoke-render process wall time (startup, shader compile, GPU work, readback, PNG encode)."
        )
    }

    $flagSummary = "BLURRY={0} WASHED_OUT={1} CRUSHED={2} CLIPPED={3} NEAR_NOOP={4}" -f `
        $flagCounts["BLURRY"], $flagCounts["WASHED_OUT"], $flagCounts["CRUSHED"], $flagCounts["CLIPPED"], $flagCounts["NEAR_NOOP"]

    Write-Host ""
    Write-Host ("SUMMARY: renders={0} failed={1} flagged={2} | {3}" -f $rows.Count, $failedCount, $flaggedTotal, $flagSummary)
    Write-Host ("TIMING: total={0:F1}s mean={1:F1}ms median={2:F1}ms max={3:F1}ms" -f $runStopwatch.Elapsed.TotalSeconds, $meanMs, $medianMs, $maxMs)
    if ($script:OutDirProvided) {
        Write-Host ("SHEETS: {0} PNG files in {1}" -f $contactSheets.Count, $outRoot)
    } else {
        Write-Host ("SHEETS: {0} PNG files (temporary, deleted on exit; pass -OutDir to keep)" -f $contactSheets.Count)
    }

    if (-not [string]::IsNullOrWhiteSpace($JsonOut)) {
        Write-JsonReport -Report $report -Path $JsonOut
        Write-Host ("JSON: {0}" -f $JsonOut)
    }

    if ($failedCount -gt 0) {
        $failure = New-Object System.Exception("$failedCount render(s) failed; see JSON report and contact sheets for details")
    }
} catch {
    $failure = $_
} finally {
    if ($runStopwatch.IsRunning) { $runStopwatch.Stop() }
    try {
        Assert-NoSpawnedRastraAlive
    } catch {
        $cleanupFailure = $_
    }

    if ([IO.Directory]::Exists($runRoot)) {
        try {
            [IO.Directory]::Delete($runRoot, $true)
        } catch {
            if ($null -eq $cleanupFailure) {
                $cleanupFailure = $_
            } else {
                Write-Host "Temporary directory cleanup also failed: $($_.Exception.Message)"
            }
        }
    }

    foreach ($name in $environmentNames) {
        [Environment]::SetEnvironmentVariable($name, $originalEnvironment[$name], "Process")
    }
}

if ($null -ne $failure) {
    Write-Host "FAIL: $($failure.Exception.Message)"
    exit 1
}

if ($null -ne $cleanupFailure) {
    Write-Host "FAIL cleanup: $($cleanupFailure.Exception.Message)"
    exit 1
}

Write-Host "PASS: windows-fx-quality completed."
exit 0
