# FFI ABI & IPC Protocol

## ABI v3 (`host/native/bp_host.h`, ADR-0006b & ADR-0008)

All C/ObjC functions are prefixed `bp_host_*` and allowlisted in `crates/bp-host/build.rs`. Shared layouts are declared with `#[repr(C)]` in `crates/bp-host/src/abi.rs` and pinned by `_Static_assert(sizeof(...))` / `_Static_assert(offsetof(...))` in the header. Structs larger than 64 bytes are not `Copy`.

- `BP_HOST_ABI_VERSION == 3u` (additive extensions over ABI v2).
- Render modes: `BP_MODE_IDLE=0`, `BP_MODE_SHADER=1`, `BP_MODE_VIDEO=2`, `BP_MODE_WEB=3`, `BP_MODE_IMAGE=4`, `BP_MODE_SCENE=5`.

### Capabilities and errors

- `uint64_t bp_host_caps(void)` replaces legacy magic return codes.
- Bits: `BP_CAP_LIVE_SHADERS=1<<0`, `BP_CAP_VIDEO_LOOP=1<<1`, `BP_CAP_WEBVIEW=1<<2`, `BP_CAP_GPU_COMPOSITOR=1<<3`, `BP_CAP_DISPLAY_LINK=1<<4`, `BP_CAP_IPC_NATIVE=1<<5`, `BP_CAP_OFFSCREEN_GPU=1<<6`.
- **macOS 15+ (`arm64`)**: advertises all 7 bits (`caps = 127`).
- **Windows 11 (`x86_64`)**: advertises live shaders, video loop, WebView2, GPU compositor, native IPC, and offscreen GPU (`caps = 111`, no macOS `BP_CAP_DISPLAY_LINK`).
- `BpErr` is `int32_t`: `BP_OK=0`, `BP_ERR_INVALID_ARG=-1`, `BP_ERR_UNSUPPORTED=-2`, `BP_ERR_NOT_FOUND=-3`, `BP_ERR_PERMISSION=-4`, `BP_ERR_IO=-5`, `BP_ERR_COMPILE_FAILED=-6`, `BP_ERR_DEVICE_LOST=-7`, `BP_ERR_IPC_BUSY=-8`, `BP_ERR_IPC_DISCONNECT=-9`, `BP_ERR_INTERNAL=-10`.
- Native functions map `errno` / `GetLastError()` into `BpErr`. Detailed OS errors go to stderr or the IPC `error.msg`, never directly through FFI.

### ABI v3 Additive Extensions (ADR-0006b, ADR-0008, ADR-0011)

| Function | macOS | Windows 11 | Purpose |
|---|---|---|---|
| `bp_host_render_preview_rgba` | `IOSurface` 2-slot ring | `ID3D11Device` + `D3D11_USAGE_STAGING` ring | Zero-disk-I/O in-memory 60fps Studio preview (`0 B/s` SSD writes) |
| `bp_host_decode_scaled_rgba` | `CGImageSourceCreateThumbnailAtIndex` | `IWICBitmapScaler` | Hardware 1/8 DCT downscale (`8K` thumbnail `<= 2 MiB` RAM) |
| `bp_host_http_download` | `NSURLSession` + CommonCrypto | `WinHTTP` + BCrypt | Streaming inbox OS TLS 1.3 downloader with size caps + on-the-fly SHA-256 |
| `bp_host_open_file_dialog` | `NSOpenPanel` | `IFileOpenDialog` | Native file picker for import workflows |
| `bp_host_haptic_tick` | `NSHapticFeedbackManager` | no-op | Subtle haptic feedback on magnetic detents |
| `bp_host_prefers_reduced_motion` | `NSWorkspace` accessibility | `SystemParametersInfo` | Respect OS reduced-motion settings |
| Daemon tray | `NSStatusItem` | `Shell_NotifyIconW` | Daemon-hosted system tray (closed GUI = `0.0 MiB` RAM) |

### Stable display identity and thread affinity

- `BpMonitorInfo.display_id[128]` contains a macOS UUID from `CGDisplayCreateUUIDFromDisplayID` (`cg-<uint32>` fallback for virtual displays) or Windows monitor device path. `WallpaperConfig.display_id` stores `"all"` or that stable ID; old `monitor_index` values are migrated on read.
- Every header declaration carries one affinity tag:
  - `[GUI-SAFE]`: safe in the GUI/CLI process; never touches the daemon delegate or runs `NSApp`.
  - `[DAEMON-MAIN-THREAD]`: daemon main OS thread only; windows, IPC server, media players, WebView.
  - `[DAEMON-RENDER-THREAD]`: render callback only; no AppKit/UI calls, atomic or locked parameter snapshot.

## IPC Protocol `bp-ipc v1`

The schema lives in pure Rust `crates/bp-core/src/ipc.rs`, with zero FFI. Transport lives in native code.

- Wire format: UTF-8 NDJSON, one JSON object per `\n`-delimited frame.
- Every request and response has `"v":1`. A different version returns `BP_ERR_UNSUPPORTED`.
- Maximum frame: 1 MiB. Client timeout: 2 seconds.
- Request IDs are `u64`; responses echo the request ID.

```json
{"v":1,"id":1,"cmd":"apply","target":"shader:aurora","display":"all","scale":"fill","fps":60,"render_scale":1.0,"muted":true,"volume":50,"pause_fs":true,"pause_bat":true,"msl":"<compiled MSL>","hlsl":"<compiled HLSL>","fx_msl":"<optional FX MSL>","fx_hlsl":"<optional FX HLSL>","packed_fx":[0,1,2,3],"fx_json":{},"fx_depth_path":"","params":{},"packed_params":[0,1,2,3]}
{"v":1,"id":2,"cmd":"set_params","display":"all","params":{"speed":0.8},"packed_params":[0,1,2,3],"packed_fx":[0,1,2,3]}
{"v":1,"id":3,"cmd":"pause","paused":true}
{"v":1,"id":4,"cmd":"status"}
{"v":1,"id":5,"cmd":"metrics"}
{"v":1,"id":6,"cmd":"reload_displays"}
{"v":1,"id":7,"cmd":"stop"}
```

`msl`, `hlsl`, `params`, `packed_params`, and modular FX payload fields (`fx_msl`, `fx_hlsl`, `packed_fx` carrying 256-byte `FxParams` v2, `fx_json`, and optional `fx_depth_path` for Tier-2 R8 depth maps) are optional. `params` is always a JSON object: named shader controls for `set_params`/`update_params`, or Web properties for web apply. `packed_params` is always a byte array and carries shader uniform bytes. Default `render_scale` is `1.0`. `status` exposes both `paused` and `manual_paused` so Studio preview remains independent of desktop auto-pause.

Response envelope:

```json
{"v":1,"id":1,"ok":true,"data":{}}
{"v":1,"id":2,"ok":false,"error":{"code":"BP_ERR_UNSUPPORTED","msg":"unsupported protocol version"}}
```

Commands are idempotent where possible. `apply` swaps the active renderer in place without destroying the desktop window or causing a black flash.

## Native Transport & Lifecycle

### macOS (`bp_mac_ipc.m`, `bp_mac_ipc_client.m`, `bp_mac_process.m`)

- Single-instance lock: `flock(LOCK_EX | LOCK_NB)` on `~/Library/Application Support/Rastra/daemon.lock`. OS releases it on crash.
- Lock metadata: `{"v":1,"pid":...,"start_us":...,"exe":"..."}`.
- Socket: `$TMPDIR/rastra-$UID/ctl.sock`, directory `0700`, socket `0600`.
- Accepted peers must pass `LOCAL_PEERCRED` with `cr_uid == geteuid()`.
- Reads use `dispatch_source_create(DISPATCH_SOURCE_TYPE_READ, ..., dispatch_get_main_queue())`; no polling loop.
- `stop` sends IPC only. `stop --force` validates both the canonical executable path and `proc_pidinfo(PROC_PIDTBSDINFO)` start time before sending `SIGTERM`.

### Windows 11 (`bp_win_ipc.c`, `bp_win_ipc_client.c`, `bp_win_process.c`)

- Single-instance guard: per-user canonical Named Mutex `Local\RastraDaemon_<canonical_name>` matched via `CompareStringOrdinal` (`bp_win_ipc.c`) so isolated `--socket` benchmark/test daemons never collide with the user's primary daemon.
- Transport: overlapped Named Pipe configured with `PIPE_REJECT_REMOTE_CLIENTS` and a current-user SID DACL.
- Bare `--socket` names are normalized to `\\.\pipe\<name>` inside `bp_win_ipc_client.c`.
- `stop --force` uses `terminate_pid` with self-kill protection, `QueryFullProcessImageNameW` canonical path check, and process start-time validation.
