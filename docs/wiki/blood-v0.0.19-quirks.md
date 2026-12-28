# Blood `v0.0.19` Quirks & Agent Cheat Sheet *(Archived)*

> **Archived Reference**: Rastra migrated to the Rust + `naga` + `clay.h` workspace in `v1.0.0` (`ADR-0006b`). This document applies **only** to the permanently archived Blood `v0.0.19` baseline on git tag `v1.0.0-blood-rc1` and is not used by `v2.3.1`.

## Syntax & Semantics (Blood vs Rust)

| Write in Blood `0.0.19` | Do NOT write |
|---|---|
| `let x: u64 = 0`, `x += 1` (locals mutable) | `let mut x = 0` |
| `//` and `///` comments only; one statement per line | `/* */` or `a; b` on one line |
| Qualified paths (`std.sys.Fs.read_text`) | `import` / `use` statements |
| `x.to_u64()`, `x.to_i32()`, `x.to_f32()` | `x as u64` |
| `"hi $name (${u.age + 1})"`, `s.push(t)` | `"a" + "b"` or `"$u.age"` |
| `fn f(x: T) -> U needs { S } fails { E }` | `needs`/`fails` before `-> U` or `Result<U, E>` |
| `mut out: Vec<u8>` in signature AND `f(mut out)` at call site | `out: mut Vec<u8>` or `&mut out` |
| `f(move x)` when transferring ownership; drop `move` for `view` | implicit move everywhere |
| `.Some(x)`, `.None` (use `Option<T>.Some(x)` inside untyped `try`) | `Option.Some { value: x }` |
| `try { f()? } catch { E { .. } => fb }` or `f() ?? fb` | `try { f() }` (without `?` it catches nothing) |
| `if x is .Some(v)` / `let .Some(v) = x else { return }` | 2-arm `match` returning `bool` |
| `{ x => x.ok }` closures | `|x| x.ok` |

## Project-Specific Blood Traps

1. **CLI `args[0]`**: `std.os.args()[0]` is the **first user argument**, NOT the binary path. Obtain the executable path via `WallpaperHost.current_exe_path()` (`_NSGetExecutablePath` / `GetModuleFileNameW`).
2. **Error type mismatch in multi-error `catch`**: when `try { ... }` can raise two error types (e.g., `std.sys.IoError` and `std.Malformed`), match each error type explicitly instead of binding an untyped `e => ...` as a value.
3. **`priv` fields on user package structs**: plain reads of `priv` fields work outside their package (e.g. `sh.schema`, `sh.prog`, `img.w`), while construction and writes stay private. Note: `pkg/shader` `Vm` internals remain inaccessible; `sh.prog` AST fields are readable (verified for Blood `0.0.19`).
4. **FFI reachability (`allow_ffi: true`)**: in a workspace, a non-root member with `ffi` (`rastra.host`) only receives `Cap.Ffi` when reachable from a program root (`rastra.app`) via `Dep { ..., allow_ffi: true }`. Root tests/entries provide `NativeBp` + `WallpaperHost.Live` directly; layers must declare `needs { NativeBp }` rather than calling `provide { NativeBp }` inside.
5. **`std.ffi.CStr`**: converting a Blood `str` with `std.ffi.CStr.from_str(s)` requires `provide { std.mem.Arena }` and fails `std.Malformed` on embedded NUL. Pass byte slices `[u8]` as `(ptr, size_t)` instead of `@ptr` where possible so C can bounds-check length.
6. **OS enum numbering (fixed in `v0.1.1`)**: `std.os.target_os()` returns **`0=Linux, 1=MacOs, 2=Windows, 3=Wasm`** (confirmed in `std/os.blood`). `BP_OS_*` in `host/native/bp_host.h` now uses the same values, with `BP_OS_UNKNOWN=-1`.
7. **Networking & IPC**: `std.sys.Net` supports **IPv4/IPv6 only** (no Unix domain sockets or Named Pipes). `std.os.unix_listen`/`unix_connect` require `std.os.Libc` and return `ENOSYS` on Windows. Use native C/ObjC IPC in `host/native/` (see [ffi-and-ipc.md](ffi-and-ipc.md)). Cross-platform `std.sys.Fs.with_lock` and `std.sys.AtomicFile` do exist.
8. **`pkg/abi` is already locked**: `package.lock` includes `pkg/abi` (`@derive(abi.C, abi.Metal, abi.Wgsl, abi.Hlsl)`). Use it to keep `bp_host.h` structs ABI-exact.
9. **`pkg/ui` text measurement & headless rendering**:
   - Always drive frames with `w.step_host(app, mut sh)` (real CoreText / DirectWrite metrics), NOT `w.step(..., ui.OutlineText {})`, which truncates labels.
   - `--headless-render <png> --frames N` **works on macOS today** (`1.06 ms` Metal submit), but it is **fragile**: `pkg/ui`'s runtime reads OS `argv` directly via `_NSGetArgv()`, bypassing `app/main.blood`'s parsed `CliCmd`. Keep a CI smoke test asserting PNG > 0 bytes so Blood upgrades cannot break it silently.
   - `ui.run` / `ui.Window.run_with` cannot expand cross-package closures that use ambient `needs` services; handle side effects (`Apply`/`Stop`/`Rescan`) in the custom loop outside `App.on`.
10. **Store locks & parallel agents**: `.blood/store-main` acquires exclusive locks during builds/tests (e.g., `k2-staged-checkout.lock`, `pkg-mutation.lock`). Parallel agents MUST use separate `git worktree` checkouts (each with its own `.blood/`), or serialize `blood` commands.
11. **Multi-module `src: "."`**: Blood supports nested subdirectories inside a package's `src: "."` (confirmed in `pkg/image`).
12. **Direct edge on a transitive locked package (`v0.1.2`)**: `pkg/abi` was already present in `package.lock` through `ui`, but its lock entry lacked `ref`. Adding a direct `Dep { name: "abi", source: .Blood }` made `blood check` reject the lock until `ref: "refs/tags/v0.0.19"` was added with the same pinned commit/hash. No package version or content changed.

## Fast Inspection Commands (never guess signatures)

```sh
blood map --sig 'shader.*' 'ui.kit.*' 'lz4.*' 'image.*'
blood show shader.Shader std.os.Os std.sys.DirEntry
blood guide language|ownership|effects|ffi|packages|ui|testing
```
