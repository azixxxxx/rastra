# Rastra Design System (`v2.4.2`)

Status: **Active** (updated 2026-12-29 for `v2.4.2`) | Scope: macOS 15+ Apple Silicon (`arm64`, Metal) & Windows 11 `22H2/24H2+` (`x86_64`, D3D11) | Engine: Rust `crates/bp-ui` + `clay.h` (`384 KiB` static arena)

## 1. Visual Identity & Core Laws

Rastra fuses **Swiss / Bauhaus Architectural Modernism** with **Morning-Dew Grainy Liquid Glass** over a **100% full-bleed floating canvas**.

1. **Zero Boxed Sidebars ("Floaty on Canvas")**: Never dock fixed left navigation sidebars, right square inspector columns, or opaque full-width top/bottom app bars. The live wallpaper canvas (or full-bleed masonry artwork wall) fills the entire `1280×760` (min `1120×680`) window edge-to-edge. All UI elements float as modular translucent glass blades, slabs, or unboxed hairline lists.
2. **Strict `0px` Architectural Geometry**: Zero rounded card corners, zero circular buttons, zero capsule modals (`radius: 0.0`). Every floating command blade, effects slab, masonry tile, button, segmented toggle, slider thumb, and status marker uses sharp 90-degree Bauhaus geometry. The compact Library `ContentPurity` switcher (`SFW | SKETCHY | NSFW`) follows the same `0px` sharp segmented geometry while acting as the single 1-click safety control on the Filter Blade.
3. **Drafting Registration & Hairlines**: Floating glass slabs carry delicate `1px` borders snapped to physical pixels (`1.0 / scale_factor`) and minimal `+` drafting corner registration ticks. Dividers are `1px` hairlines, never heavy card-in-card nesting.
4. **Grainy Morning-Dew Liquid Glass (`crates/bp-ui/src/theme.rs` + `host/native/ui/`)**: Every floating surface renders through the thin native `clay.h` Metal/D3D11 presenter:
   - Layer 1 (Backdrop Blur): `1/4`-resolution Dual-Kawase blur behind floating slabs on both Metal and D3D11.
   - Layer 2 (Condensation Grain + Hairlines): `64×64` blue-noise monochrome grain (`ThemePalette.grain_alpha`) + `1px` crisp architectural rules and `+` corner ticks.
   - Layer 3 (Specular Dew Rim & Shadow): `ThemePalette.rim_alpha` and `ThemePalette.shadow_alpha` optical edge treatments; keep rims subtle physical optics, never neon outlines.
5. **Restrained Single Accent Rule**: Each theme permits exactly **one** architectural Bauhaus accent color (`<= 3%` viewport area): active square `5×5px` status dot, active `2px` tab underline, active segmented fill, and `[ APPLY ]` action block.

## 2. Reference Screens & Historical Baseline

The four historical reference renders committed in `docs/design/` establish the foundational composition, glass density, `+` registration marks, and light/dark parity. Subsequent `v2.x` updates (Rastra wordmark, 7 Library tabs, `FILTERS` popover + purity switcher, `5×2` Studio FX matrix, header `[ A/B ]`, and `LAUNCH AT LOGIN` in Displays) supersede legacy chrome details in those older mockups:

| Screen | Reference File | Proves |
|---|---|---|
| Studio View (Dark) | `docs/design/01-studio-twilight.jpg` | Unified top Command Blade, unboxed bottom-left Swiss index, bottom-right sharp `0px` FX slab with `+` ticks and rectangular slider detents |
| Library Masonry Wall | `docs/design/02-library-celadon.jpg` | Full-bleed 4-column `0px` masonry artwork wall, selected-tile `+` corner brackets + centered sharp `[ ▶ APPLY \| FX ]` frosted badge, bottom floating sharp Filter Blade |
| Studio View (Light Theme Parity) | `docs/design/03-studio-limestone.jpg` | 1-to-1 layout invariance when switching to a warm pastel theme (`Limestone Braun`) over live halftone/ASCII artwork |
| Displays & Themes Overlay | `docs/design/04-displays-blueprint.jpg` | Architectural dual-monitor blueprint schematic, sharp `TARGET / FIT / RENDER SCALE` segmented controls, 5-theme swatch selector + `AUTO ADAPT TO WALLPAPER` |

## 3. Switchable Architectural Themes (5 Built-In + WCAG AA Guardrails)

Users switch themes instantaneously via the **5 micro-square theme swatches (`11×11px`, `0px` corners)** on the right end of the top Command Blade or in the `DISPLAYS` -> `APPEARANCE / THEMES` slab. Selected theme persists in `WallpaperConfig` (`theme_id`, `theme_auto_adapt`).

Token values verified against `crates/bp-ui/src/theme.rs`:

| ID | Display Name | Polarity | Ground | Dew-Glass Fill | Hairline | Primary Ink | Muted Ink | Bauhaus Accent |
|---|---|---|---|---|---|---|---|---|
| `twilight_slate` | `01 TWILIGHT SLATE` | Dark (Default) | `#262A30` | `rgba(52,58,67,0.62)` | `#6A727E @ 0.52` | `#EAECEF` | `#A4ADBA` | `#D95F43` (Coral-Vermilion) |
| `morning_mist` | `02 MORNING MIST` | Light | `#ECEEF0` | `rgba(247,249,250,0.68)` | `#A8B0B8 @ 0.72` | `#16181A` | `#5A626A` | `#C83820` (Bauhaus Vermilion) |
| `limestone_braun` | `03 LIMESTONE BRAUN` | Light | `#E8E3DA` | `rgba(244,239,230,0.72)` | `#AEA596 @ 0.74` | `#1D1B18` | `#686056` | `#AE5018` (Burnt Ochre) |
| `blueprint_fog` | `04 BLUEPRINT FOG` | Light | `#DDE4EC` | `rgba(234,240,246,0.66)` | `#90A2B6 @ 0.78` | `#141D28` | `#4E6074` | `#2653B8` (Bauhaus Cobalt) |
| `celadon_sage` | `05 CELADON SAGE` | Light | `#DFE5DF` | `rgba(239,243,239,0.68)` | `#92A094 @ 0.74` | `#18201B` | `#546258` | `#857218` (Muted Brass) |

### Adaptive Contrast & WCAG AA Guardrails (`ensure_contrast_color`, `v2.4.0` Hardened)

- When `theme_auto_adapt == true`: `auto_adapt_step(prev_dark, luma)` computes average luminance `L` (downsampled frame proxy with hysteresis `0.48 / 0.56`) to switch polarity automatically between `twilight_slate` and the user's chosen light theme.
- Across all 5 themes, `resolve_theme_palette` and `ensure_contrast_color` (`crates/bp-ui/src/theme.rs`) enforce minimum contrast ratios against active glass fills: **`>= 7.0:1`** for primary ink, **`>= 4.5:1`** for muted ink (WCAG AA normal text), and **`>= 3.0:1`** for accents and control borders (WCAG 1.4.11 non-text UI contrast).
- **`v2.4.0` Full Contrast & Hover Matrix**: hardened Twilight Slate `accent_text` over tinted fills, Command Blade Pause `control_border` and `OFFLINE` telemetry ink, `PAUSE OFF` hover ink, and light-theme `APPLIED` hover alpha — verified exhaustively across the full `(theme × auto_adapt × luma × prev_dark × hover)` matrix in `crates/bp-ui/src/theme.rs`.

## 4. Persistent Shell & Three Views (`crates/bp-ui/src/views.rs`)

### Persistent Top Command Blade (Shared Across All 3 Views)

- Position: centered horizontally, `top: 24px` (leaves top-left `76pt` clear of macOS traffic lights and top-right `136pt` clear of Windows 11 caption buttons on `>= 1120px` windows).
- Dimensions: `min_w: 680px`, `h: 40px`, sharp `0px` corners, `1px` border, `+` ticks at 4 outer corners.
- Contents left-to-right:
  1. `8×8px` sharp accent square + `RASTRA` bold grotesk wordmark.
  2. Sharp nav tabs: `LIBRARY | STUDIO | DISPLAYS` (active tab carries a crisp `2px` bottom accent bar; keyboard shortcuts `Ctrl/Cmd+1`, `2`, `3`, `F` isolated from text inputs on both macOS and Win11).
  3. Monospace telemetry: active display & live daemon FPS.
  4. Sharp square Pause/Resume button `[ || ]` / `[ ▶ ]` (toggles explicit `manual_paused` independently of read-only `daemon_auto_paused` occlusion/battery state; Studio preview remains decoupled).
  5. Sharp solid accent action button with calm self-contained live feedback: `[ APPLY ]` -> `[ SAVING ]` (gentle breathing pulse + bottom ping-pong hairline strictly inside the `60px` button, never colliding with nav tab underline) -> `[ APPLIED ]`, backed by full `InFlightApply` signature tracking so mid-flight edits preserve `applied_dirty` accurately.
  6. 5 sharp `11×11px` theme color swatches (active swatch framed with crisp `1px` ink border, hover disambiguated from the Displays theme list) for one-click theme switching.
  7. Dismissible floating status toast (`[x]` / `Esc`) clamped clear of the Studio `SAVED` drawer toggle and Command Blade theme tooltips.

### View 1: `LIBRARY` (Default Start View, Full-Bleed Virtualized Masonry Wall)

- **Layer 0**: Edge-to-edge virtualized 4-column masonry artwork grid (`gap: 10px`, `0px` sharp tile corners, zero sidebar) showing hardware-downscaled thumbnails of local imports, 95 curated shaders, built-in curated/space collections, and live community feeds.
- **Selected / Hovered Tile**: Framed by 4 crisp `+` corner brackets, an `ACTIVE` badge on the applied item, and a centered floating sharp `0px` frosted glass badge `[ ▶ APPLY | FX ]` clipped/clamped strictly inside safe viewport bounds with inset hover feedback (`APPLY` applies immediately; `FX` switches directly to `STUDIO` with full-res async master upgrade). Card hover is suppressed while the `FILTERS` popover is open.
- **Bottom-Center Floating Filter Blade**: `bottom: 24px`, `h: 40px`, `0px` corners, `+` corner ticks:
  - **7 Transparent Source Tabs**: `ALL | GALLERY | WALLHAVEN | WEBB/ESO | ANIME | ALPHA | SHADERS` (compact: `ALL | GAL | WH | ESA | ANIME | ALPHA | SHDR`). Wallhaven topic chips toggle off cleanly on re-click; `ALPHA` without a key never force-opens `FILTERS`.
  - **Global `ContentPurity` Switcher**: 1-click `SFW | SKETCHY | NSFW` pill on the Filter Blade; downgrading purity resets `nsfw_only` to `false`, cancels & synchronizes download workers (`commit_gate`) strictly before deleting cache-bounded files and updating the fail-closed persistent `NonSfwLedger` (`non_sfw_ratings.json`), while purging grid rows, `filter_cache`, `GpuThumbLru`, and the Studio hero.
  - **Decluttered `FILTERS` Popover (`v2.4.1`)**: removes the duplicated 3-way purity row (owned exclusively by the Filter Blade pill); surfaces a fail-closed **`FEED: ALL | ONLY NSFW`** toggle **only when global `ContentPurity` is `NSFW`** (wired across Library, Studio `SAVED` drawer, Wallhaven `purity=001`, Konachan `rating:explicit`, and AlphaCoders); keeps resolution, aspect ratio, luma/color, compact BYOK API key fields (draft cleared on commit, ASCII-only, redacted in logs), `[x]` / outside-click / `Ctrl+F` dismissal with click-through hit blocking, and dynamic `KIND` row (automatically hidden when no imported videos or scenes exist).
  - Live search input (187 RU/EN concepts) with `[x]` clear button, `CLEAR SEARCH` empty-state CTA preserving focus, and `[ + IMPORT ]` native file dialog.

### View 2: `STUDIO` (Live Full-Res Effects Workspace)

- **Layer 0 (Full-Bleed Live Canvas)**: Real-time GPU preview of the active wallpaper (4K image, video, 95 WGSL shaders, or WE 2D scene) rendered with the active **98 active FX (`29` legacy incl. `6` LIVE + `69` modular modes; `ORIGINAL` = clean pass-through)** stack. Live built-in shaders and all `LIVE` FX continue animating smoothly (16 ms wakeup while `preview_pending` even if the desktop daemon is paused).
- **Collapsible Left `SAVED` Wallpaper Drawer (`v2.4.0` hardened)**: Floating top-left toggle pill `[ ▸ SAVED · N ]` (`[` shortcut) expands a frosted `272pt` sharp `0px` drawer listing locally downloaded, cached, imported, and recently applied wallpapers (filtered fail-closed through `NonSfwLedger`, refreshed on open, newest first, hardware-clipped scrollable rows with resident `64×40` thumbnails reused in preview, 1-click Studio selection, and `[ ▶ ]` quick-apply). Automatically hides the bottom-left Swiss Index while open and clamps the A/B split badge and status toast clear of the drawer.
- **Bottom-Left Unboxed Swiss Editorial Index**: Floating `left: 32px, bottom: 28px`, `w: 260px` (visible when `SAVED` drawer is collapsed). Zero opaque box — stabilized contrast scrim + crisp `1px` horizontal hairline rows with a `5×5px` sharp accent square on the active row.
- **Bottom-Right Sharp Frosted Effects Slab (`v2.4.0` hardened)**:
  - **Header**: Active FX name + compact range counter (`NN-MM/total`) + `[ RESET ]` (clears all FX params, split wipe, drags, and detents cleanly) + `[ A/B ]` (`BEFORE · % · AFTER` split wipe aligned 0.0 px with `IMAGE_COVER` crop, hidden when FX is `ORIGINAL`/`CLEAN`).
  - **Category Matrix (`5×2`) & Pinned `CLEAR` (`v2.4.1`)**: `GRID | PRINT | GEO | GLASS | LIGHT` / `PAINT | GLITCH | WARP | LIVE | ALL`, with **`CLEAR`** (`StudioFxId::Clean`) always pinned at **slot 0 of every category page** (including the `2×4` `LIVE` grid) without changing `active_category` when clearing the active FX; 1-click cold FX apply works cleanly on both Metal and D3D11 (`compile_pending` preserved across target reallocation); de-aliased active chip state (`studio_fx_is_active`), full-track slider hitboxes with optical `BP_UI_FLAG_TEXT_VCENTER`, gutter-aligned chip scrollbar, and hover feedback on every control.
  - **Contextual Controls**: Zero no-op sliders when `ORIGINAL`/`CLEAN` is selected; contextual retro palettes (`ORIG | 1-BIT | GB | CGA | PICO-8` + custom) shown consistently inside `ALL` and isolated from `LIVE`/`Particles` weather presets; `BAYER` bar keyed strictly to Bayer-capable modes (`{2, 4, 8}`); honest Depth AI status feedback; zero redundant bottom toggle clutter.

### View 3: `DISPLAYS` (Displays, Engine & Themes Overlay)

- Centered pair of floating sharp `0px` frosted glass slabs over the live blurred canvas (`gap: 24px`, `+` corner ticks):
  - **Left Slab (`DISPLAYS / TOPOLOGY`)**: Proportional architectural wireframe of connected monitors with idempotent targeting & `applied_dirty` guards; segmented sharp `ON`/`OFF` controls for `TARGET: D1 | D2 | ALL`, `FIT: FILL | FIT | STRETCH`, `RENDER SCALE: 0.50 | 0.75 | 1.00` (default `1.00`), `FPS: 30 | 60`, `PAUSE FULLSCREEN`, `PAUSE BATTERY`, and **`LAUNCH AT LOGIN`** (`LaunchAgent` / `HKCU Run`), plus clean live daemon telemetry (`ENGINE ... · RSS MiB · GPU ms`, zero internal `IPC V1` or synthetic cold-start numbers).
  - **Right Slab (`APPEARANCE / THEMES`)**: Vertical stack of all 5 themes with 3-swatch miniature Bauhaus strips, optical cap-height row centering (`BP_UI_FLAG_TEXT_VCENTER`), disambiguated hover state, `ACTIVE` indicator, and unmistakable `ON`/`OFF` toggle for `AUTO ADAPT TO WALLPAPER`.

## 5. Typography, Motion & Architecture Modules

- **Typography**: Clean neo-grotesk for headings/labels (system SF Pro / Segoe UI Variable with `capHeight` vertical centering `BP_UI_FLAG_TEXT_VCENTER`) + tabular monospace (SF Mono / Cascadia Mono) for every numeric readout (`FPS`, `ms`, `MiB`, resolution, slider values, index numbers).
- **Motion (`crates/bp-ui/src/motion.rs`)**: `120Hz` critically-damped springs (`180ms` theme crossfade, smooth tab underline, magnetic detents, Drag-and-Drop drafting overlay). Respects `bp_host_prefers_reduced_motion`.
- **Module separation**: `crates/bp-ui/src/{theme.rs,views.rs,state.rs,motion.rs,ffi.rs}` (pure Rust + `clay.h` layout) and `crates/bp-app/src/gui/*` (runtime workers, IPC, thumbnail LRU, master resolver), paired with thin native GPU presenters in `host/native/ui/{bp_ui_metal.m,bp_ui_d3d11.c,bp_ui_d3d11_compiler.c}`.

## 6. Gate G7 Visual & Live Interaction QA Checklist (Mandatory Before Merge)

Every GUI PR must render headless screenshots (`--headless-render`) on **both macOS and Windows 11** across dark (`twilight_slate`) and light (`limestone_braun` or `celadon_sage`) themes (plus `scripts/windows-ui-clickthrough.ps1` across all 6 suites / `59/59` checks on Windows 11) and verify:
1. Zero docked sidebars or rounded card/modal corners anywhere in the viewport.
2. Top Command Blade does not collide with macOS traffic lights or Windows 11 caption controls at `1280×760` and `1120×680`.
3. Crisp `0px` corners, pixel-snapped `1px` hairlines, `+` corner ticks, and legible WCAG AA contrast (`>= 7:1` ink / `>= 4.5:1` muted / `>= 3:1` borders) over both bright and dark wallpapers across all 5 themes and hover states.
4. All 3 views (`LIBRARY`, `STUDIO`, `DISPLAYS`) render non-empty, unclipped text and live GPU/thumbnail artwork with zero black frames and Clay arena utilization comfortably below `384 KiB`.
