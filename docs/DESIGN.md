# Bloodpaper Design System (`v0.1.4+`)

Status: **Approved** (2026-12-24) | Scope: macOS 15+ Apple Silicon (`arm64`, Metal) & Windows 11 22H2/24H2+ (`x86_64`, D3D12) | Engine: Blood `v0.0.19` `pkg/ui`

## 1. Visual Identity & Core Laws

Bloodpaper fuses **Swiss / Bauhaus Architectural Modernism** with **Morning-Dew Grainy Liquid Glass** over a **100% full-bleed floating canvas**.

1. **Zero Boxed Sidebars ("Floaty on Canvas")**: Never dock fixed left navigation sidebars, right square inspector columns, or opaque full-width top/bottom app bars. The live wallpaper canvas (or full-bleed masonry artwork wall) fills the entire `1280x760` (min `1120x680`) window edge-to-edge. All UI elements float as modular translucent glass blades, slabs, or unboxed hairline lists.
2. **Strict `0px` Architectural Geometry (`CornerShape.Sharp`)**: Zero pills, zero capsules, zero circular buttons, zero rounded card corners (`radius: 0.0`, `corners: ui.CornerShape.Sharp`). Every floating command blade, effects slab, masonry tile, button, segmented toggle, slider thumb, and status marker uses sharp 90-degree Bauhaus geometry.
3. **Drafting Registration & Hairlines**: Floating glass slabs carry delicate `1px` borders snapped to physical pixels and minimal `+` drafting corner registration ticks drawn via `View.canvas`. Dividers are `1px` hairlines, never heavy card-in-card nesting.
4. **Grainy Morning-Dew Liquid Glass**: Every floating surface uses a 3-layer GPU recipe built directly on Blood `pkg/ui`:
   - Layer 1 (Backdrop Blur): `overlay: true`, `blocks_input: false`, `glass: ui.Glass.Surface`, `frost: 0.84..0.85` (`pkg/ui` backdrop blur opacity `0.0..1.0`, consistent budget on Metal & D3D12).
   - Layer 2 (Condensation Grain + Hairlines): `View.canvas` subtle `2.5-3.5%` monochrome fine grain + `1px` crisp architectural rules and `+` corner ticks.
   - Layer 3 (Specular Dew Rim): `ui.GlassRim { width: 1.0, glow_spread: 8.0, glow: 0.08, prism: 0.18..0.28, sheen: 0.32, corner: 0.45, wash: 0.10 }`. Keep `prism <= 0.30` so edges read as subtle physical optics, never neon borders.
5. **Restrained Single Accent Rule**: Each theme permits exactly **one** architectural Bauhaus accent color (`<= 3%` viewport area): active square `5x5px` status dot, active `2px` tab underline, active segmented fill, and `[ APPLY ]` action block.

## 2. Approved Reference Screens

Every UI implementation and Gate G7 visual QA pass MUST match these four approved references committed in `docs/design/`:

| Screen | Reference File | Proves |
|---|---|---|
| Studio View (Dark) | `docs/design/01-studio-twilight.jpg` | Unified top Command Blade, unboxed bottom-left Swiss index, bottom-right sharp `0px` `ASCII MATRIX / FX` slab with `+` ticks and rectangular slider detents |
| Library Masonry Wall | `docs/design/02-library-celadon.jpg` | Full-bleed 4-column `0px` masonry artwork wall, selected-tile `+` corner brackets + centered sharp `[ ▶ APPLY \| FX ]` frosted badge, bottom floating sharp Filter Blade |
| Studio View (Light Theme Parity) | `docs/design/03-studio-limestone.jpg` | 1-to-1 layout invariance when switching to a warm pastel theme (`Limestone Braun`) over live halftone/ASCII artwork |
| Displays & Themes Overlay | `docs/design/04-displays-blueprint.jpg` | Architectural dual-monitor blueprint schematic, sharp `TARGET / FIT / RENDER SCALE` segmented controls, 5-theme swatch selector + `AUTO ADAPT TO WALLPAPER` |

## 3. Switchable Architectural Themes (5 Built-In + Auto-Adapt)

Users switch themes instantaneously via the **5 micro-square theme swatches (`10x10px`, `0px` corners)** on the right end of the top Command Blade or in the `DISPLAYS` -> `APPEARANCE / THEMES` slab. Selected theme persists in `WallpaperConfig` (`theme_id: str`, `theme_auto_adapt: bool`).

| ID | Display Name | Polarity | Ground | Dew-Glass Fill | Hairline | Primary Ink | Muted Ink | Bauhaus Accent |
|---|---|---|---|---|---|---|---|---|
| `twilight_slate` | `01 TWILIGHT SLATE` | Dark (Default) | `#262A30` | `rgba(52,58,67,0.62)` | `#3E444E` | `#EAECEF` | `#8E97A4` | `#D95F43` (Coral-Vermilion) |
| `morning_mist` | `02 MORNING MIST` | Light | `#ECEEF0` | `rgba(247,249,250,0.68)` | `#CFD5DA` | `#16181A` | `#5D656E` | `#E04A2F` (Bauhaus Vermilion) |
| `limestone_braun` | `03 LIMESTONE BRAUN` | Light | `#E8E3DA` | `rgba(244,239,230,0.72)` | `#CFC7BA` | `#1D1B18` | `#6E675E` | `#C86428` (Burnt Ochre) |
| `blueprint_fog` | `04 BLUEPRINT FOG` | Light | `#DDE4EC` | `rgba(234,240,246,0.66)` | `#B4C2D1` | `#141D28` | `#526478` | `#2653B8` (Bauhaus Cobalt) |
| `celadon_sage` | `05 CELADON SAGE` | Light | `#DFE5DF` | `rgba(239,243,239,0.68)` | `#BAC5BB` | `#18201B` | `#57665C` | `#B8A236` (Muted Brass) |

### Adaptive Contrast Guardrail (`AUTO ADAPT TO WALLPAPER`)

- When `theme_auto_adapt == true`: compute average luminance `L` (8x8 downsampled thumbnail/frame proxy with hysteresis `0.48 / 0.56`). If `L <= 0.48`, switch glass polarity to `twilight_slate` while preserving the user's chosen accent if desired; if `L >= 0.56`, switch to the user's chosen light pastel theme (`morning_mist` / `limestone_braun` / `blueprint_fog` / `celadon_sage`).
- When `theme_auto_adapt == false`: strictly obey the user's selected theme; ensure minimum `>= 7:1` ink-to-glass legibility by modulating `GlassRim.wash` (`0.08..0.16`) and backdrop fill alpha (`0.60..0.78`, stepping up to `0.98` only when extreme opposite-polarity wallpapers require it to preserve `>= 7:1`).

## 4. Persistent Shell & Three Views

### Persistent Top Command Blade (Shared Across All 3 Views)

- Position: centered horizontally, `top: 24px` (leaves top-left `76pt` clear of macOS traffic lights and top-right `136pt` clear of Windows 11 caption buttons on `>= 1120px` windows).
- Dimensions: `min_w: 680px`, `h: 40px`, `CornerShape.Sharp`, `1px` border, `+` ticks at 4 outer corners.
- Contents left-to-right:
  1. `8x8px` sharp accent square + `BLOODPAPER` bold grotesk wordmark.
  2. Sharp nav tabs: `LIBRARY | STUDIO | DISPLAYS` (active tab carries a crisp `2px` bottom accent bar).
  3. Monospace telemetry: `D1 · 60 FPS` (clicks through or reflects active display & daemon rate).
  4. Sharp square Pause/Resume button `[ || ]` / `[ ▶ ]` (reflects live daemon `"paused": true/false`).
  5. Sharp solid accent button `[ APPLY ]` (applies current wallpaper + live effect chain over IPC).
  6. 5 tiny sharp `10x10px` theme color swatches (active swatch framed with crisp `1px` ink border) for one-click theme switching.

### View 1: `STUDIO` (Default Landing View)

- **Layer 0 (Full-Bleed Live Canvas)**: Real-time GPU preview of the active wallpaper (4K image, video, WGSL shader, or WE 2D scene) rendered with the active **Effects Studio** stack (`ASCII`, `Halftone`, `Bayer Dither`, `Chromatic`, `CRT`, `Grain`, optional live `A/B Split Wipe` hairline).
- **Bottom-Left Unboxed Swiss Editorial Index**: Floating `left: 32px, bottom: 28px`, `w: 260px`. Zero opaque box — only a gentle feathered contrast scrim + crisp `1px` horizontal hairline rows showing the top/recent items (`01  AURORA  SHDR`, `02  MIST FIELD  4K`, ...) with a `5x5px` sharp accent square on the active row. Scrollable with mouse wheel / Up-Down arrows.
- **Bottom-Right Sharp Frosted Effects Slab**: Floating `right: 32px, bottom: 28px`, `w: 340px`, `CornerShape.Sharp`, `+` corner ticks.
  - Header: `<ACTIVE FX> / FX` + subtle monospace tag (`STUDIO VIEW · FX-01`).
  - Sliders (max 4-5 visible at once): `1px` hairline rail with sharp `4x14px` rectangular frosted glass thumb + right-aligned tabular monospace value (`SCALE 0.75`, `DENSITY 64`, `SPEED 1.0`, `GRAIN 16`).
  - Bottom mode switcher: sharp segmented row (`ASCII | HALFTONE | DITHER | CRT | GRAIN` / `NONE`) with `5x5px` accent square on active pass(es).

### View 2: `LIBRARY` (Full-Bleed Masonry Wall)

- **Layer 0**: Edge-to-edge 4-column masonry artwork grid (`gap: 10px`, `0px` sharp tile corners, zero sidebar) showing thumbnails/live previews of local files, built-in WGSL shaders, curated open 4K sources, and Steam Workshop scans.
- **Selected / Hovered Tile**: Framed by 4 crisp `+` corner brackets (`View.canvas`) and a centered floating sharp `0px` frosted glass square badge `[ ▶ APPLY | FX ]` (`APPLY` applies immediately; `FX` switches directly to `STUDIO` with that item loaded).
- **Bottom-Center Floating Filter Blade**: `bottom: 24px`, `h: 40px`, `CornerShape.Sharp`, `+` corner ticks. Contains sharp filter tabs (`ALL | SHADERS | VIDEO | IMAGES | SCENES`), live search toggle/input, and `[ + IMPORT ]` (path input / folder rescan).

### View 3: `DISPLAYS` (Displays, Engine & Themes Overlay)

- Centered pair of floating sharp `0px` frosted glass slabs over the live blurred canvas (`gap: 24px`, `+` corner ticks):
  - **Left Slab (`DISPLAYS / TOPOLOGY`)**: Proportional architectural wireframe of connected monitors (`D1 · MAIN · WxH · ACTIVE`, `D2 · EXT · WxH`), clicking a monitor selects target; segmented sharp toggles for `TARGET: D1 | D2 | ALL`, `FIT: FILL | FIT | STRETCH`, `RENDER SCALE: 0.50 | 0.75 | 1.00`, `FPS: 30 | 60`, `PAUSE FULLSCREEN`, `PAUSE BATTERY`, plus live monospace daemon telemetry (`IPC V1 · RSS MiB · GPU ms`).
  - **Right Slab (`APPEARANCE / THEMES`)**: Vertical stack of all 5 themes, each row showing a 3-swatch miniature Bauhaus square color strip + monospace label (`01 TWILIGHT SLATE` .. `05 CELADON SAGE`), active row framed with `1.5px` accent border and `ACTIVE` tag; footer sharp toggle `AUTO ADAPT TO WALLPAPER: ON | OFF`.

## 5. Typography, Motion & Cross-OS Parity

- **Typography**: Clean neo-grotesk for headings/labels (`Neue Haas Grotesk` / system SF Pro / Segoe UI Variable fallback) + tabular monospace (`IBM Plex Mono` / `SF Mono` / `Cascadia Mono`) for every numeric readout (`FPS`, `ms`, `MiB`, resolution, slider values, index numbers `01..99`) so numbers never jitter horizontally.
- **Motion**: Use `pkg/ui` FLIP springs (`animate: true`, crisp damped spring, no bouncy cartoon overshoot) when switching tabs, updating active underline, or opening/closing floating slabs. Respect reduced-motion settings.
- **DPI & Chrome Parity**:
  - Snap all `1px` borders, hairline rules, and `+` corner ticks to physical pixels (`1.0 / scale_factor`) so Windows 11 125%/150% DPI never blurs hairlines.
  - Keep `app/gui_theme.blood` (theme tokens + `Auto Adapt` math), `app/gui_views.blood` (the 3 floating views), and `app/gui.blood` (state + IPC + Effects chain) cleanly separated and identical across macOS and Windows 11.

## 6. Gate G7 Visual QA Checklist (Mandatory Before Merge)

Every GUI PR must render headless screenshots (`--headless-render`) on **both macOS and Windows 11** across at least `Twilight Slate` (dark) and `Limestone Braun` or `Celadon Sage` (light) and verify:
1. Zero docked sidebars or rounded pills/capsules anywhere in the viewport.
2. Top Command Blade does not collide with macOS traffic lights or Windows 11 caption controls at `1280x760` and `1120x680`.
3. Crisp `0px` corners, visible `1px` hairlines, `+` corner ticks, and legible `>= 7:1` ink contrast over both bright and dark wallpapers.
4. All 3 views (`STUDIO`, `LIBRARY`, `DISPLAYS`) render non-empty, unclipped text and live GPU/thumbnail artwork with zero black frames.
