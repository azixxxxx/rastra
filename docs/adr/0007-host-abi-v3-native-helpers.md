# ADR-0007: Host ABI v3 Preview, Download, Dialog, Tray and Transition Helpers

- Status: Accepted (2026-12-25)
- Supersedes: additive portions of ADR-0006 ABI v2 surface
- Deciders: Architecture Council (Gemini Neon), Bloodpaper maintainers

## Context

ADR-0006 keeps native OS integration in `host/native/` while Rust owns parsing, policy and UI. The v2 ABI has no safe path for the Studio preview ring, bounded thumbnail decoding, streaming downloads, native file selection, daemon tray controls or reduced-motion-aware transitions.

## Decision

1. Bump `BP_HOST_ABI_VERSION` from 2 to 3 without removing or reordering v2 declarations.
2. Add capability bits for preview RGBA, scaled decode, HTTP streaming, file dialog, haptics, tray and transitions.
3. Add `[GUI-SAFE]` helpers:
   - `bp_host_render_preview_rgba`: platform-native shader to straight-alpha RGBA8 through a persistent two-slot ring. macOS uses `IOSurface`; Windows uses one persistent `ID3D11Device` and staging textures. No preview file is written.
   - `bp_host_decode_scaled_rgba`: aspect-preserving ImageIO/WIC decode with a 64 MiB allocation ceiling and explicit `bp_host_free`.
   - `bp_host_http_download`: HTTPS-only NSURLSession/WinHTTP streaming, caller-enforced byte cap, SHA-256 and atomic destination replacement.
   - `bp_host_open_file_dialog`, `bp_host_haptic_tick`, `bp_host_prefers_reduced_motion`.
4. Add `[DAEMON-MAIN-THREAD]` tray and transition configuration hooks. Transition duration is capped at 350 ms, pause flywheel at 200 ms; reduced motion disables animation.
5. Keep every native `.m`/`.c` translation unit at or below 350 lines by placing preview, transition, tray and HTTP code in dedicated modules.

## Consequences

- Rust FFI remains a thin typed wrapper over inbox OS APIs.
- Preview and thumbnail paths avoid temporary disk I/O and Rust TLS/image crates.
- Download inputs remain untrusted: size, URL scheme, output allocation and filesystem replacement are validated natively.
- ABI v3 requires independent Gemini Neon review before merge and live checks on macOS and Windows 11.
