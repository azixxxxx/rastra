# ADR-0003: Pure-Blood `sh.prog -> HLSL SM 5.0` Emitter for Windows Shaders

- **Status**: Accepted (Council Consensus, 2026-12-23)
- **Deciders**: Azim Sukhanov (Project Owner), Bloodpaper Architecture Team

## Context

`pkg/shader` `v0.0.19` provides WGSL parsing (`sh.prog`), CPU rendering (`render_cpu`), and MSL 3.x emission (`Shader.msl()`), with **no HLSL backend**. On Windows, `v0.1.0` falls back to a single static CPU frame (`1280x720 @ t=1.5s`) and does not handle custom `.wgsl` files.

Options considered:
1. Embed Naga or Tint via C FFI: breaks "zero external DLLs", inflates binary size from 3.3 MB to ~12-18 MB, and complicates `--target x86_64-pc-windows-msvc` cross-IR builds.
2. Clone `pkg/shader/msl.blood` (1,816 LOC): relies on `Vm` internals that are `priv` to `namespace shader`.
3. Direct emitter from validated `sh.prog` AST in `core/shader_hlsl.blood` (estimated 500-900 LOC).

## Decision

Implement **`core/shader_hlsl.blood`** in pure Blood (`0` FFI):
1. Run `shader.load_source` + `sh.msl()` first as the front-end validator.
2. Emit **HLSL SM 5.0** from `sh.prog` (publicly readable fields in Blood `0.0.19`) with explicit **`: packoffset(cK.x|y|z|w)`** annotations derived from `sh.schema.params[i].offset` so `shader.pack_params` bytes match D3D11 `cbuffer` layout identically.
3. Compile at runtime via inbox `d3dcompiler_47.dll` and cache compiled DXBC blobs on disk by `sh.key` (`%LOCALAPPDATA%\Bloodpaper\shader-cache\`).
4. Guard against undocumented `sh.prog` changes across Blood upgrades with:
   - Pinned Blood version (`0.0.19`) in `workspace.blood`.
   - An **AST canary test** pinning the exact shape of `sh.prog`.
   - **Golden tests** verifying `pack_params` vs `packoffset` byte layout, negative `fmod`/`mod`, matrix row/column-major order, and UV Y-flip parity against CPU/MSL outputs.

## Consequences

- Keeps Windows shaders live on D3D11 GPU with zero external DLLs and minimal binary bloat.
- Tightly coupled to `pkg/shader` `v0.0.19`'s internal `sh.prog` representation; any Blood upgrade must pass the AST canary test before merging.
