# ADR-0001: Three Packages, Single Binary, and Native IPC

- **Status**: Accepted (Council Consensus, 2026-12-23)
- **Deciders**: Azim Sukhanov (Project Owner), Bloodpaper Architecture Team

## Context

`v0.1.0` spawns one detached `bloodpaper play ...` process per Apply and tracks it via `daemon.pid`. Calling `kill`/`TerminateProcess` on a stale PID risks terminating an unrelated user process (defect `X1`, P0), and `TerminateProcess` skips COM/D3D11 cleanup leaving orphan child HWNDs inside `Progman`/`WorkerW`.

We also verified in Blood `v0.0.19` that `std.sys.Net` supports IPv4/IPv6 only (no Unix domain sockets or Named Pipes), while `std.os.unix_listen` returns `ENOSYS` on Windows. Meanwhile, AppKit (`[NSApp run]`) and Win32 (`GetMessageW` / `MsgWaitForMultipleObjectsEx`) must own the daemon's main thread.

## Decision

1. **Keep 3 packages (`core`, `host`, `app`) and a single binary (`bloodpaper` with a `daemon` subcommand)** instead of creating a 4th `daemon/` package.
2. **One persistent per-session daemon** owns all monitors, pause policies, and renderers; GUI and CLI become thin IPC clients.
3. **Pure-Blood IPC schema** in `core/ipc.blood` (`@derive(Eq, Show, std.Json)`, zero FFI, explicit `"v": 1` on every JSON line).
4. **Thin native IPC transports** inside `host/native/`:
   - macOS (`bp_mac_ipc.m`): `flock` single-instance lock + Unix domain socket at `$TMPDIR/bloodpaper-$UID/ctl.sock` (`0700` dir, `0600` socket) wired into `dispatch_get_main_queue()` via `dispatch_source_create`.
   - Windows (`bp_win_ipc.c`): Named Mutex `Local\BloodpaperDaemon` + overlapped Named Pipe `\\.\pipe\bloodpaper-<SID>` with a DACL granting access **only to the current user's SID** and **`PIPE_REJECT_REMOTE_CLIENTS`**.

## Consequences

- Eliminates PID-reuse kills (`X1`) and enables live `set_params` / flash-free wallpaper switching.
- Avoids cyclic dependencies or extra `allow_callbacks` bridges between a separate `daemon/` package and `host/`.
- Requires `v0.1.1` interim executable-path check (`proc_pidpath` / `QueryFullProcessImageNameW`) until `v0.2` IPC lands.
