# ADR-0008: Host ABI v3 Preview, Download, Dialog, Tray and Transition Helpers

- Status: Accepted (2026-12-25), ABI v3, macOS arm64 and Windows 11 x64 implementations verified and G6-approved (Mistral 5 Flash, DeepSeek V4.1 Flash, Gemini Neon)
- Extends: `0005-daemon-ipc-and-abi-v2.md`, `0006-rust-core-clay-ui-and-extreme-optimization.md` (`ADR-0006b`)
- Deciders: Architecture Council (Gemini Neon), Bloodpaper maintainers

## Context

ADR-0006 keeps native OS integration in `host/native/` while Rust owns parsing, policy and UI. The v2 ABI has no safe path for the Studio preview ring, bounded thumbnail decoding, streaming downloads, native file selection, daemon tray controls or reduced-motion-aware transitions.

## Decision

1. Bump `BP_HOST_ABI_VERSION` from 2 to 3 without removing or reordering v2 declarations.
2. Add capability bits for preview RGBA, scaled decode, HTTP streaming, file dialog, haptics, tray and transitions. A bit is set only when the corresponding implementation is available. `BP_CAP_HAPTIC` is macOS-only.
3. Add `[GUI-SAFE]` helpers:
   - `bp_host_render_preview_rgba`: platform-native shader to straight-alpha RGBA8 through a persistent two-slot ring. macOS uses `IOSurface`; Windows uses one persistent `ID3D11Device` and staging textures. Calls are serialized and synchronous. No preview file is written. `bp_host_preview_release` releases GPU resources.
   - `bp_host_decode_scaled_rgba`: aspect-preserving ImageIO/WIC decode with EXIF orientation, no upscaling, regular-file and source-dimension preflight, a 64 MiB allocation ceiling and explicit `bp_host_free`.
   - `bp_host_http_download`: HTTPS-only NSURLSession/WinHTTP streaming with redirects, cookies and credentials disabled; HTTP 200 only; decoded-byte cap; SHA-256; optional expected digest verification before atomic replacement; private same-directory temporary files.
   - `bp_host_prefers_reduced_motion`.
4. Add `[GUI-MAIN-THREAD]` helpers `bp_host_open_file_dialog` and `bp_host_haptic_tick`. Dialog cancellation returns `BP_ERR_CANCELLED`; insufficient path capacity returns `BP_ERR_TOO_LARGE` without truncation.
5. Add `[DAEMON-MAIN-THREAD]` tray and sticky transition policy hooks. Both are valid before daemon startup as staged configuration and from the running daemon main thread or IPC handler. Transition duration is capped at 350 ms, pause flywheel at 200 ms; reduced motion is checked at every transition start.
6. Add additive `bp-ipc v1` fields accepted by `apply` and `set_params` and returned by `status`: `tray` (boolean), `transition` (string `none|dew|wipe|bayer`), `transition_ms` (u32), and `pause_flywheel_ms` (u32). Millisecond values are clamped; wrong types or unknown transition strings return `BP_ERR_INVALID_ARG`. Tray actions launch Studio only through the canonical current executable path.
7. Keep every native `.m`/`.c` translation unit at or below 350 lines by placing preview, transition, tray and HTTP code in dedicated modules.

## Security and resource limits

- Preview: width and height 1..4096, shader source <= 1 MiB, params <= 4096 bytes, output <= 64 MiB, finite time, slot 0 or 1.
- Image decode: source axes <= 16384, requested bounds 1..16384, output <= 64 MiB, straight-alpha RGBA8.
- Download: `max_bytes` 1..256 MiB, default timeout 120000 ms, mandatory output digest, optional expected digest and downloaded byte count. Non-HTTPS schemes and URL userinfo return `BP_ERR_INVALID_ARG`; overflow returns `BP_ERR_TOO_LARGE`; timeout returns `BP_ERR_TIMEOUT`; digest mismatch returns `BP_ERR_INTEGRITY`. Digest and byte-count outputs are zeroed on every error. Native code rejects localhost and literal loopback/private/link-local destinations; `crates/bp-catalog` owns host allowlisting and DNS/IP policy.
- Dialog: single existing file, ASCII extension tokens, UTF-8 path, no silent truncation, no Windows CWD mutation.
- Native IPC error-string maps must include `BP_ERR_CANCELLED`, `BP_ERR_TOO_LARGE`, `BP_ERR_TIMEOUT`, and `BP_ERR_INTEGRITY`.

## Consequences

- Rust FFI remains a thin typed wrapper over inbox OS APIs.
- Preview and thumbnail paths avoid temporary disk I/O and Rust TLS/image crates.
- Image+FX Studio previews render directly in the `bp-ui` GPU presenter; disk-writing PNG helpers are not used for live preview.
- ABI v3 requires independent Gemini Neon approval and live checks on macOS and Windows 11 before merge.
