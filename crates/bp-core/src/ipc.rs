//! `bp-ipc` v1 NDJSON wire schema (`ADR-0005`, `ADR-0006`).
//! Transport is provided by the native host; this module only validates and (de)serializes frames.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Maximum NDJSON frame payload size (1 MiB).
pub const IPC_MAX_FRAME_BYTES: usize = 1_048_576;

pub const IPC_CLIENT_TIMEOUT_MS: u32 = 2000;

/// Typed IPC protocol error (`BP_ERR_INVALID_ARG`, `BP_ERR_UNSUPPORTED`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcError {
    pub code: String,
    pub msg: String,
}

impl fmt::Display for IpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.msg)
    }
}

impl std::error::Error for IpcError {}

#[derive(Debug, Clone, PartialEq)]
pub struct IpcRequest {
    pub v: u64,
    pub id: u64,
    pub cmd: String,
    pub mode: String,
    pub target: String,
    pub display: String,
    pub scale: String,
    pub fps: i32,
    pub render_scale: f32,
    pub muted: bool,
    pub volume: i32,
    pub pause_fs: bool,
    pub pause_bat: bool,
    pub paused: bool,
    pub msl: String,
    pub hlsl: String,
    pub params_json: String,
    pub packed_params: Vec<u8>,
    pub fx_msl: String,
    pub fx_hlsl: String,
    pub packed_fx: Vec<u8>,
    pub fx_json: String,
}

impl Default for IpcRequest {
    fn default() -> Self {
        Self {
            v: 1,
            id: 1,
            cmd: "status".to_string(),
            mode: String::new(),
            target: String::new(),
            display: "all".to_string(),
            scale: "fill".to_string(),
            fps: 60,
            render_scale: 0.75,
            muted: true,
            volume: 50,
            pause_fs: true,
            pause_bat: true,
            paused: false,
            msl: String::new(),
            hlsl: String::new(),
            params_json: "{}".to_string(),
            packed_params: Vec::new(),
            fx_msl: String::new(),
            fx_hlsl: String::new(),
            packed_fx: Vec::new(),
            fx_json: "{}".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpcResponse {
    pub v: u64,
    pub id: u64,
    pub ok: bool,
    pub data_json: String,
    pub error_code: String,
    pub error_msg: String,
}

impl Default for IpcResponse {
    fn default() -> Self {
        Self {
            v: 1,
            id: 1,
            ok: true,
            data_json: "{}".to_string(),
            error_code: String::new(),
            error_msg: String::new(),
        }
    }
}

fn default_display() -> String {
    "all".to_string()
}

fn default_scale() -> String {
    "fill".to_string()
}

fn default_fps() -> i32 {
    60
}

fn default_render_scale() -> f32 {
    0.75
}

fn default_true() -> bool {
    true
}

fn default_volume() -> i32 {
    50
}

#[derive(Deserialize)]
struct IpcRequestWire {
    v: u64,
    id: u64,
    cmd: String,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    target: String,
    #[serde(default = "default_display")]
    display: String,
    #[serde(default = "default_scale")]
    scale: String,
    #[serde(default = "default_fps")]
    fps: i32,
    #[serde(default = "default_render_scale")]
    render_scale: f32,
    #[serde(default = "default_true")]
    muted: bool,
    #[serde(default = "default_volume")]
    volume: i32,
    #[serde(default = "default_true")]
    pause_fs: bool,
    #[serde(default = "default_true")]
    pause_bat: bool,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    msl: String,
    #[serde(default)]
    hlsl: String,
    #[serde(default)]
    packed_params: Vec<u8>,
    #[serde(default)]
    fx_msl: String,
    #[serde(default)]
    fx_hlsl: String,
    #[serde(default)]
    packed_fx: Vec<u8>,
}

#[derive(Deserialize)]
struct IpcResponseWire {
    v: u64,
    id: u64,
    ok: bool,
}

pub fn ipc_invalid(msg: impl Into<String>) -> IpcError {
    IpcError {
        code: "BP_ERR_INVALID_ARG".to_string(),
        msg: msg.into(),
    }
}

pub fn ipc_unsupported(msg: impl Into<String>) -> IpcError {
    IpcError {
        code: "BP_ERR_UNSUPPORTED".to_string(),
        msg: msg.into(),
    }
}

fn ipc_bad_json() -> IpcError {
    ipc_invalid("malformed bp-ipc JSON frame")
}

pub fn validate_ipc_frame(frame: &[u8]) -> Option<IpcError> {
    if frame.len() > IPC_MAX_FRAME_BYTES {
        return Some(ipc_invalid("bp-ipc frame exceeds 1 MiB"));
    }
    if frame.is_empty() {
        return Some(ipc_invalid("empty bp-ipc frame"));
    }
    None
}

fn ipc_command_known(cmd: &str) -> bool {
    matches!(
        cmd,
        "apply"
            | "set_params"
            | "update_params"
            | "pause"
            | "status"
            | "metrics"
            | "reload_displays"
            | "stop"
    )
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\n' | b'\r') {
        *i += 1;
    }
}

fn scan_json_string(b: &[u8], i: &mut usize) -> bool {
    if *i >= b.len() || b[*i] != b'"' {
        return false;
    }
    *i += 1;
    while *i < b.len() {
        match b[*i] {
            b'\\' => {
                *i += 1;
                if *i >= b.len() {
                    return false;
                }
                if b[*i] == b'u' {
                    *i += 1;
                    for _ in 0..4 {
                        if *i >= b.len() || !b[*i].is_ascii_hexdigit() {
                            return false;
                        }
                        *i += 1;
                    }
                } else {
                    *i += 1;
                }
            }
            b'"' => {
                *i += 1;
                return true;
            }
            _ => *i += 1,
        }
    }
    false
}

fn scan_json_value(b: &[u8], i: &mut usize) -> bool {
    skip_ws(b, i);
    let start = *i;
    if start >= b.len() {
        return false;
    }
    match b[start] {
        b'"' => scan_json_string(b, i),
        b'{' | b'[' => {
            let open = b[start];
            let close = if open == b'{' { b'}' } else { b']' };
            let mut depth: i32 = 0;
            while *i < b.len() {
                let c = b[*i];
                if c == b'"' {
                    if !scan_json_string(b, i) {
                        return false;
                    }
                    continue;
                }
                if c == open {
                    depth += 1;
                } else if c == close {
                    depth -= 1;
                    if depth == 0 {
                        *i += 1;
                        return true;
                    }
                }
                *i += 1;
            }
            false
        }
        _ => {
            while *i < b.len() {
                let c = b[*i];
                if c == b',' || c == b'}' || c == b']' || matches!(c, b' ' | b'\t' | b'\n' | b'\r')
                {
                    break;
                }
                *i += 1;
            }
            *i > start
        }
    }
}

/// Extract the raw JSON text of a top-level object field, preserving formatting and key order.
fn raw_top_level_field(frame: &[u8], target: &str) -> Option<Vec<u8>> {
    let mut i = 0usize;
    skip_ws(frame, &mut i);
    if i >= frame.len() || frame[i] != b'{' {
        return None;
    }
    i += 1;
    skip_ws(frame, &mut i);
    if i < frame.len() && frame[i] == b'}' {
        return None;
    }
    loop {
        skip_ws(frame, &mut i);
        if i >= frame.len() || frame[i] != b'"' {
            return None;
        }
        let key_start = i;
        if !scan_json_string(frame, &mut i) {
            return None;
        }
        let key_end = i;
        let key: String = serde_json::from_slice(&frame[key_start..key_end]).ok()?;
        skip_ws(frame, &mut i);
        if i >= frame.len() || frame[i] != b':' {
            return None;
        }
        i += 1;
        skip_ws(frame, &mut i);
        let val_start = i;
        if !scan_json_value(frame, &mut i) {
            return None;
        }
        let val_end = i;
        if key == target {
            return Some(frame[val_start..val_end].to_vec());
        }
        skip_ws(frame, &mut i);
        if i >= frame.len() {
            return None;
        }
        match frame[i] {
            b',' => {
                i += 1;
            }
            b'}' => return None,
            _ => return None,
        }
    }
}

fn raw_object_field(
    frame: &[u8],
    field: &str,
    default_raw: &str,
) -> Result<String, IpcError> {
    let Some(bytes) = raw_top_level_field(frame, field) else {
        return Ok(default_raw.to_string());
    };
    let raw = String::from_utf8(bytes).map_err(|_| ipc_bad_json())?;
    let value: Value = serde_json::from_str(&raw).map_err(|_| ipc_bad_json())?;
    if !value.is_object() {
        return Err(ipc_invalid(format!("{field} must be a JSON object")));
    }
    Ok(raw)
}

fn validate_ipc_request_ranges(
    render_scale: f32,
    fps: i32,
    volume: i32,
    scale: &str,
) -> Result<(), IpcError> {
    if !render_scale.is_finite() || !(0.5..=1.0).contains(&render_scale) {
        return Err(ipc_invalid("render_scale must be finite and in 0.5..=1.0"));
    }
    if !(15..=120).contains(&fps) {
        return Err(ipc_invalid("fps must be in 15..=120"));
    }
    if !(0..=100).contains(&volume) {
        return Err(ipc_invalid("volume must be in 0..=100"));
    }
    if !matches!(scale, "fill" | "fit" | "stretch") {
        return Err(ipc_invalid("scale must be fill, fit, or stretch"));
    }
    Ok(())
}

/// Decode one NDJSON frame without its trailing newline.
pub fn decode_ipc_request(frame: &[u8]) -> Result<IpcRequest, IpcError> {
    if let Some(e) = validate_ipc_frame(frame) {
        return Err(e);
    }
    let wire: IpcRequestWire = serde_json::from_slice(frame).map_err(|_| ipc_bad_json())?;
    if wire.v != 1 {
        return Err(ipc_unsupported("unsupported bp-ipc protocol version"));
    }
    if !ipc_command_known(&wire.cmd) {
        return Err(ipc_invalid("unknown bp-ipc command"));
    }
    if wire.cmd == "apply" && wire.target.is_empty() {
        return Err(ipc_invalid("apply requires target"));
    }
    validate_ipc_request_ranges(wire.render_scale, wire.fps, wire.volume, &wire.scale)?;
    let params_json = raw_object_field(frame, "params", "{}")?;
    let fx_json = raw_object_field(frame, "fx", "{}")?;
    Ok(IpcRequest {
        v: wire.v,
        id: wire.id,
        cmd: wire.cmd,
        mode: wire.mode,
        target: wire.target,
        display: wire.display,
        scale: wire.scale,
        fps: wire.fps,
        render_scale: wire.render_scale,
        muted: wire.muted,
        volume: wire.volume,
        pause_fs: wire.pause_fs,
        pause_bat: wire.pause_bat,
        paused: wire.paused,
        msl: wire.msl,
        hlsl: wire.hlsl,
        params_json,
        packed_params: wire.packed_params,
        fx_msl: wire.fx_msl,
        fx_hlsl: wire.fx_hlsl,
        packed_fx: wire.packed_fx,
        fx_json,
    })
}

/// Decode a response envelope. Data stays as raw JSON for command-specific callers.
pub fn decode_ipc_response(frame: &[u8]) -> Result<IpcResponse, IpcError> {
    if let Some(e) = validate_ipc_frame(frame) {
        return Err(e);
    }
    let wire: IpcResponseWire = serde_json::from_slice(frame).map_err(|_| ipc_bad_json())?;
    if wire.v != 1 {
        return Err(ipc_unsupported("unsupported bp-ipc protocol version"));
    }
    let data_json = match raw_top_level_field(frame, "data") {
        Some(bytes) => String::from_utf8(bytes).map_err(|_| ipc_bad_json())?,
        None => "{}".to_string(),
    };
    let (error_code, error_msg) = match raw_top_level_field(frame, "error") {
        Some(bytes) => {
            let value: Value = serde_json::from_slice(&bytes).map_err(|_| ipc_bad_json())?;
            let obj = value.as_object().ok_or_else(ipc_bad_json)?;
            let code = match obj.get("code") {
                None => "BP_ERR_INTERNAL".to_string(),
                Some(Value::String(s)) => s.clone(),
                Some(_) => return Err(ipc_bad_json()),
            };
            let msg = match obj.get("msg") {
                None => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(_) => return Err(ipc_bad_json()),
            };
            (code, msg)
        }
        None => (String::new(), String::new()),
    };
    if !wire.ok && error_code.is_empty() {
        return Err(ipc_bad_json());
    }
    Ok(IpcResponse {
        v: wire.v,
        id: wire.id,
        ok: wire.ok,
        data_json,
        error_code,
        error_msg,
    })
}

fn json_string(s: &str) -> Result<String, IpcError> {
    serde_json::to_string(s).map_err(|_| ipc_invalid("failed to encode bp-ipc string"))
}

fn json_value_or_null<T: Serialize>(v: &T) -> Result<String, IpcError> {
    serde_json::to_string(v).map_err(|_| ipc_invalid("failed to encode bp-ipc JSON field"))
}

fn normalize_object_json(raw: &str, label: &str) -> Result<String, IpcError> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|_| ipc_invalid(format!("{label} must be a JSON object")))?;
    if !value.is_object() {
        return Err(ipc_invalid(format!("{label} must be a JSON object")));
    }
    if !raw.contains(['\n', '\r']) {
        return Ok(raw.to_string());
    }
    serde_json::to_string(&value)
        .map_err(|_| ipc_invalid(format!("failed to compact {label} JSON")))
}

fn bool_str(v: bool) -> &'static str {
    if v { "true" } else { "false" }
}

/// Encode one request. `params_json` must already be a valid JSON object.
pub fn encode_ipc_request(r: &IpcRequest) -> Result<String, IpcError> {
    validate_ipc_request_ranges(r.render_scale, r.fps, r.volume, &r.scale)?;
    let compact_params = normalize_object_json(&r.params_json, "params")?;
    let emit_fx = !r.fx_json.is_empty() && r.fx_json != "{}";
    let compact_fx = if emit_fx {
        Some(normalize_object_json(&r.fx_json, "fx")?)
    } else {
        None
    };
    let mut parts: Vec<String> = Vec::with_capacity(20);
    parts.push(format!("\"v\":{}", r.v));
    parts.push(format!("\"id\":{}", r.id));
    parts.push(format!("\"cmd\":{}", json_string(&r.cmd)?));
    if !r.mode.is_empty() {
        parts.push(format!("\"mode\":{}", json_string(&r.mode)?));
    }
    if !r.target.is_empty() {
        parts.push(format!("\"target\":{}", json_string(&r.target)?));
    }
    parts.push(format!("\"display\":{}", json_string(&r.display)?));
    parts.push(format!("\"scale\":{}", json_string(&r.scale)?));
    parts.push(format!("\"fps\":{}", r.fps));
    parts.push(format!("\"render_scale\":{}", json_value_or_null(&r.render_scale)?));
    parts.push(format!("\"muted\":{}", bool_str(r.muted)));
    parts.push(format!("\"volume\":{}", r.volume));
    parts.push(format!("\"pause_fs\":{}", bool_str(r.pause_fs)));
    parts.push(format!("\"pause_bat\":{}", bool_str(r.pause_bat)));
    parts.push(format!("\"paused\":{}", bool_str(r.paused)));
    if !r.msl.is_empty() {
        parts.push(format!("\"msl\":{}", json_string(&r.msl)?));
    }
    if !r.hlsl.is_empty() {
        parts.push(format!("\"hlsl\":{}", json_string(&r.hlsl)?));
    }
    parts.push(format!("\"params\":{compact_params}"));
    parts.push(format!(
        "\"packed_params\":{}",
        json_value_or_null(&r.packed_params)?
    ));
    if !r.fx_msl.is_empty() {
        parts.push(format!("\"fx_msl\":{}", json_string(&r.fx_msl)?));
    }
    if !r.fx_hlsl.is_empty() {
        parts.push(format!("\"fx_hlsl\":{}", json_string(&r.fx_hlsl)?));
    }
    if !r.packed_fx.is_empty() {
        parts.push(format!(
            "\"packed_fx\":{}",
            json_value_or_null(&r.packed_fx)?
        ));
    }
    if let Some(fx_compact) = compact_fx {
        parts.push(format!("\"fx\":{fx_compact}"));
    }
    let line = format!("{{{}}}", parts.join(","));
    if line.len() > IPC_MAX_FRAME_BYTES {
        return Err(ipc_invalid("encoded IPC request exceeds frame cap"));
    }
    Ok(line)
}

pub fn ipc_success(id: u64, data_json: &str) -> IpcResponse {
    IpcResponse {
        v: 1,
        id,
        ok: true,
        data_json: data_json.to_string(),
        error_code: String::new(),
        error_msg: String::new(),
    }
}

pub fn ipc_failure(id: u64, code: &str, msg: &str) -> IpcResponse {
    IpcResponse {
        v: 1,
        id,
        ok: false,
        data_json: "{}".to_string(),
        error_code: code.to_string(),
        error_msg: msg.to_string(),
    }
}

/// Encode one response envelope. `data_json` must already be valid JSON.
pub fn encode_ipc_response(r: &IpcResponse) -> Result<String, IpcError> {
    let mut parts: Vec<String> = Vec::with_capacity(5);
    parts.push(format!("\"v\":{}", r.v));
    parts.push(format!("\"id\":{}", r.id));
    if r.ok {
        let parsed: Value = serde_json::from_str(&r.data_json)
            .map_err(|_| ipc_invalid("response data must be valid JSON"))?;
        let compact = serde_json::to_string(&parsed)
            .map_err(|_| ipc_invalid("failed to compact response data"))?;
        parts.push("\"ok\":true".to_string());
        parts.push(format!("\"data\":{compact}"));
    } else {
        parts.push("\"ok\":false".to_string());
        let err = IpcError {
            code: r.error_code.clone(),
            msg: r.error_msg.clone(),
        };
        let err_json = serde_json::to_string(&err)
            .map_err(|_| ipc_invalid("failed to encode bp-ipc error"))?;
        parts.push(format!("\"error\":{err_json}"));
    }
    let line = format!("{{{}}}", parts.join(","));
    if line.len() > IPC_MAX_FRAME_BYTES {
        return Err(ipc_invalid("encoded IPC response exceeds frame cap"));
    }
    Ok(line)
}

/// Append the NDJSON terminator to an already encoded frame.
pub fn ipc_frame(json: &str) -> String {
    format!("{json}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req_bytes(line: &str) -> &[u8] {
        line.as_bytes()
    }

    fn sample_request(id: u64, cmd: &str) -> IpcRequest {
        IpcRequest {
            id,
            cmd: cmd.to_string(),
            ..IpcRequest::default()
        }
    }

    #[test]
    fn ipc_request_roundtrip_covers_every_command() {
        let requests = vec![
            IpcRequest {
                id: 1,
                cmd: "apply".to_string(),
                target: "shader:aurora".to_string(),
                msl: "shader_vs\nshader_fs".to_string(),
                hlsl: "float4 shader_fs(float4 pos : SV_Position) : SV_Target { return 1.0; }"
                    .to_string(),
                params_json: "{\"speed\":0.8}".to_string(),
                packed_params: vec![0, 1, 255],
                render_scale: 0.75,
                ..IpcRequest::default()
            },
            IpcRequest {
                id: 2,
                cmd: "set_params".to_string(),
                params_json: "{\"speed\":0.5}".to_string(),
                packed_params: vec![3, 4],
                ..IpcRequest::default()
            },
            IpcRequest {
                id: 3,
                cmd: "pause".to_string(),
                paused: true,
                ..IpcRequest::default()
            },
            sample_request(4, "status"),
            sample_request(5, "metrics"),
            sample_request(6, "reload_displays"),
            sample_request(7, "stop"),
        ];
        for req in &requests {
            let line = encode_ipc_request(req).expect("encode");
            assert!(line.len() <= IPC_MAX_FRAME_BYTES);
            let decoded = decode_ipc_request(req_bytes(&line)).expect("decode");
            assert_eq!(decoded.v, req.v);
            assert_eq!(decoded.id, req.id);
            assert_eq!(decoded.cmd, req.cmd);
            assert_eq!(decoded.target, req.target);
            assert_eq!(decoded.display, req.display);
            assert_eq!(decoded.scale, req.scale);
            assert_eq!(decoded.fps, req.fps);
            assert_eq!(decoded.render_scale, req.render_scale);
            assert_eq!(decoded.muted, req.muted);
            assert_eq!(decoded.volume, req.volume);
            assert_eq!(decoded.pause_fs, req.pause_fs);
            assert_eq!(decoded.pause_bat, req.pause_bat);
            assert_eq!(decoded.paused, req.paused);
            assert_eq!(decoded.params_json, req.params_json);
            assert_eq!(decoded.packed_params, req.packed_params);
            assert_eq!(decoded.msl, req.msl);
            assert_eq!(decoded.hlsl, req.hlsl);
            assert!(ipc_frame(&line).ends_with('\n'));
        }
    }

    #[test]
    fn ipc_accepts_minimal_command_frames_with_defaults() {
        let req = decode_ipc_request(req_bytes("{\"v\":1,\"id\":4,\"cmd\":\"status\"}"))
            .expect("minimal");
        assert_eq!(req.v, 1);
        assert_eq!(req.id, 4);
        assert_eq!(req.target, "");
        assert_eq!(req.display, "all");
        assert_eq!(req.scale, "fill");
        assert_eq!(req.fps, 60);
        assert_eq!(req.render_scale, 0.75);
        assert!(req.muted);
        assert_eq!(req.volume, 50);
        assert!(req.pause_fs);
        assert!(req.pause_bat);
        assert!(!req.paused);
        assert_eq!(req.msl, "");
        assert_eq!(req.hlsl, "");
        assert_eq!(req.params_json, "{}");
        assert!(req.packed_params.is_empty());
        assert_eq!(req.fx_json, "{}");
        assert!(req.fx_msl.is_empty());
        assert!(req.fx_hlsl.is_empty());
        assert!(req.packed_fx.is_empty());

        let legacy = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":14,\"cmd\":\"apply\",\"target\":\"shader:aurora\",\"msl\":\"vertex float4 shader_vs\",\"params\":{\"speed\":0.8},\"packed_params\":[1,2,3]}",
        ))
        .expect("legacy apply");
        assert_eq!(legacy.target, "shader:aurora");
        assert_eq!(legacy.msl, "vertex float4 shader_vs");
        assert_eq!(legacy.hlsl, "");
        assert_eq!(legacy.params_json, "{\"speed\":0.8}");
        assert_eq!(legacy.packed_params, vec![1, 2, 3]);
    }

    #[test]
    fn ipc_apply_keeps_params_object_and_packed_bytes_separate() {
        let req = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":8,\"cmd\":\"apply\",\"target\":\"/tmp/a.png\",\"params\":{}}",
        ))
        .expect("decode");
        assert_eq!(req.params_json, "{}");
        assert!(req.packed_params.is_empty());
        assert_eq!(req.render_scale, 0.75);
        let line = encode_ipc_request(&req).expect("encode");
        assert!(line.contains("\"params\":{}"));
        assert!(line.contains("\"packed_params\":[]"));

        let legacy_array = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":9,\"cmd\":\"apply\",\"target\":\"/tmp/a.png\",\"params\":[1,2]}",
        ))
        .expect_err("array params rejected");
        assert_eq!(legacy_array.code, "BP_ERR_INVALID_ARG");
    }

    #[test]
    fn ipc_response_roundtrip_preserves_data_and_typed_errors() {
        let ok = ipc_success(9, "{\"renderer\":\"shader:aurora\",\"paused\":false}");
        let ok_line = encode_ipc_response(&ok).expect("encode ok");
        let ok_decoded = decode_ipc_response(req_bytes(&ok_line)).expect("decode ok");
        assert!(ok_decoded.ok);
        assert_eq!(ok_decoded.id, 9);
        assert!(ok_decoded.data_json.contains("shader:aurora"));
        assert!(ok_decoded.data_json.contains("\"paused\":false"));

        let err = ipc_failure(10, "BP_ERR_IPC_BUSY", "daemon busy");
        let err_line = encode_ipc_response(&err).expect("encode err");
        let err_decoded = decode_ipc_response(req_bytes(&err_line)).expect("decode err");
        assert!(!err_decoded.ok);
        assert_eq!(err_decoded.id, 10);
        assert_eq!(err_decoded.error_code, "BP_ERR_IPC_BUSY");
        assert_eq!(err_decoded.error_msg, "daemon busy");
        assert!(err_line.contains("BP_ERR_IPC_BUSY"));
        assert!(err_line.contains("\"ok\":false"));
        assert!(!err_line.contains("\"data\":"));
        assert!(ok_line.contains("\"ok\":true"));
        assert!(!ok_line.contains("\"error\":"));

        let legacy_resp = decode_ipc_response(req_bytes(
            "{\"v\":1,\"id\":15,\"ok\":true,\"data\":{\"paused\":false}}",
        ))
        .expect("legacy response");
        assert!(legacy_resp.ok);
        assert_eq!(legacy_resp.id, 15);
        assert_eq!(legacy_resp.data_json, "{\"paused\":false}");
        let no_data = decode_ipc_response(req_bytes("{\"v\":1,\"id\":16,\"ok\":true}"))
            .expect("default data");
        assert_eq!(no_data.data_json, "{}");
    }

    #[test]
    fn ipc_rejects_unsupported_versions_in_requests_and_responses() {
        let req = IpcRequest {
            v: 2,
            ..IpcRequest::default()
        };
        let req_line = encode_ipc_request(&req).expect("encode");
        let err = decode_ipc_request(req_bytes(&req_line)).expect_err("v2 request");
        assert_eq!(err.code, "BP_ERR_UNSUPPORTED");
        let resp = IpcResponse {
            v: 2,
            ok: true,
            ..IpcResponse::default()
        };
        let resp_line = encode_ipc_response(&resp).expect("encode");
        let err2 = decode_ipc_response(req_bytes(&resp_line)).expect_err("v2 response");
        assert_eq!(err2.code, "BP_ERR_UNSUPPORTED");
    }

    #[test]
    fn ipc_enforces_one_mib_frame_limit_and_empty_frame() {
        let frame = vec![b' '; IPC_MAX_FRAME_BYTES + 1];
        let err = decode_ipc_request(&frame).expect_err("too large");
        assert_eq!(err.code, "BP_ERR_INVALID_ARG");
        assert!(err.msg.contains("1 MiB"));
        let empty = decode_ipc_request(b"").expect_err("empty");
        assert_eq!(empty.code, "BP_ERR_INVALID_ARG");
        assert!(empty.msg.contains("empty"));

        assert!(validate_ipc_frame(b"").is_some());
        assert!(validate_ipc_frame(&vec![b' '; IPC_MAX_FRAME_BYTES]).is_none());
        assert!(validate_ipc_frame(&vec![b' '; IPC_MAX_FRAME_BYTES + 1]).is_some());
    }

    #[test]
    fn ipc_rejects_broken_json_unknown_commands_and_bad_render_scale() {
        let broken = decode_ipc_request(req_bytes("{\"v\":1,\"id\":1,")).expect_err("broken");
        assert_eq!(broken.code, "BP_ERR_INVALID_ARG");
        let unknown = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":1,\"cmd\":\"launch_missiles\"}",
        ))
        .expect_err("unknown cmd");
        assert_eq!(unknown.code, "BP_ERR_INVALID_ARG");
        let no_target = decode_ipc_request(req_bytes("{\"v\":1,\"id\":1,\"cmd\":\"apply\"}"))
            .expect_err("apply no target");
        assert_eq!(no_target.code, "BP_ERR_INVALID_ARG");
        let low_scale = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":1,\"cmd\":\"status\",\"render_scale\":0.4}",
        ))
        .expect_err("scale low");
        assert_eq!(low_scale.code, "BP_ERR_INVALID_ARG");
        let high_scale = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":1,\"cmd\":\"status\",\"render_scale\":1.5}",
        ))
        .expect_err("scale high");
        assert_eq!(high_scale.code, "BP_ERR_INVALID_ARG");
        let ok_scale = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":1,\"cmd\":\"status\",\"render_scale\":1.0}",
        ))
        .expect("scale 1.0");
        assert_eq!(ok_scale.render_scale, 1.0);
        assert_eq!(IPC_CLIENT_TIMEOUT_MS, 2000);
    }

    #[test]
    fn ipc_hlsl_field_escapes_json_and_keeps_real_json_booleans() {
        let hlsl = "cbuffer Frame : register(b0) {\n  float res_x : packoffset(c0.x);\n};\n// \"quoted\" \\ slash\nfloat4 shader_fs(float4 pos : SV_Position) : SV_Target { return 0.0; }";
        let req = IpcRequest {
            id: 11,
            cmd: "apply".to_string(),
            target: "shader:aurora".to_string(),
            msl: "vertex float4 shader_vs".to_string(),
            hlsl: hlsl.to_string(),
            paused: true,
            muted: false,
            pause_fs: true,
            pause_bat: false,
            ..IpcRequest::default()
        };
        let line = encode_ipc_request(&req).expect("encode");
        assert!(line.contains("\"hlsl\":"));
        assert!(line.contains("\"paused\":true"));
        assert!(line.contains("\"muted\":false"));
        assert!(line.contains("\"pause_fs\":true"));
        assert!(line.contains("\"pause_bat\":false"));
        assert!(line.contains("\\n"));
        assert!(line.contains("\\\"quoted\\\""));
        assert!(line.contains("\\\\ slash"));
        assert!(!line.contains('\n'));
        assert!(!line.contains("\"paused\":\"true\""));
        assert!(!line.contains("\"muted\":\"false\""));
        assert!(!line.contains("\"pause_fs\":\"true\""));
        assert!(!line.contains("\"pause_bat\":\"false\""));
        let decoded = decode_ipc_request(req_bytes(&line)).expect("decode");
        assert_eq!(decoded.hlsl, req.hlsl);
        assert!(decoded.paused);
        assert!(!decoded.muted);
        assert!(decoded.pause_fs);
        assert!(!decoded.pause_bat);

        let win_req = IpcRequest {
            id: 16,
            cmd: "apply".to_string(),
            target: "C:\\Wallpapers\\aurora.wgsl".to_string(),
            hlsl: "float4 x = 1.0f;\r\n\tfloat4 y = x;".to_string(),
            paused: true,
            ..IpcRequest::default()
        };
        let win_line = encode_ipc_request(&win_req).expect("win encode");
        assert!(win_line.contains("C:\\\\Wallpapers\\\\aurora.wgsl"));
        assert!(win_line.contains("\\r\\n\\t"));
        let win_dec = decode_ipc_request(req_bytes(&win_line)).expect("win decode");
        assert_eq!(win_dec.target, win_req.target);
        assert_eq!(win_dec.hlsl, win_req.hlsl);

        let string_bool = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":17,\"cmd\":\"pause\",\"paused\":\"true\"}",
        ))
        .expect_err("string bool rejected");
        assert_eq!(string_bool.code, "BP_ERR_INVALID_ARG");

        let no_hlsl = encode_ipc_request(&sample_request(13, "status")).expect("status");
        assert!(!no_hlsl.contains("\"hlsl\""));
    }

    #[test]
    fn ipc_accepts_update_params_and_set_params_with_fx_fields() {
        let fx_json = "{\"mode\":\"halftone\",\"density\":100.0,\"scale\":1.5,\"bayer_size\":8,\"palette\":\"pico8\",\"crt\":0.25,\"chromatic\":0.5,\"grain\":0.75,\"split_enabled\":true,\"split_pos\":0.4,\"color_mix\":0.6,\"contrast\":1.25,\"tint_r\":0.9,\"tint_g\":0.8,\"tint_b\":0.7}";
        let packed: Vec<u8> = (0..64u8).collect();
        let req = IpcRequest {
            id: 21,
            cmd: "update_params".to_string(),
            target: "shader:aurora".to_string(),
            fx_msl: "fx msl".to_string(),
            fx_hlsl: "fx hlsl".to_string(),
            packed_fx: packed.clone(),
            fx_json: fx_json.to_string(),
            packed_params: vec![1, 2],
            ..IpcRequest::default()
        };
        let line = encode_ipc_request(&req).expect("encode update_params");
        assert!(line.len() <= IPC_MAX_FRAME_BYTES);
        assert!(line.contains("\"cmd\":\"update_params\""));
        assert!(line.contains("\"fx_msl\":"));
        assert!(line.contains("\"fx_hlsl\":"));
        assert!(line.contains("\"packed_fx\":["));
        assert!(line.contains("\"fx\":{"));
        assert!(line.contains("\"split_enabled\":true"));
        assert!(!line.contains("\"split_enabled\":\"true\""));
        let decoded = decode_ipc_request(req_bytes(&line)).expect("decode");
        assert_eq!(decoded.v, 1);
        assert_eq!(decoded.cmd, "update_params");
        assert_eq!(decoded.target, "shader:aurora");
        assert_eq!(decoded.fx_msl, req.fx_msl);
        assert_eq!(decoded.fx_hlsl, req.fx_hlsl);
        assert_eq!(decoded.packed_fx, packed);
        assert_eq!(decoded.packed_fx.len(), 64);
        assert_eq!(decoded.fx_json, fx_json);

        let set_req = IpcRequest {
            id: 22,
            cmd: "set_params".to_string(),
            fx_json: "{\"mode\":\"ascii\",\"split_enabled\":false}".to_string(),
            ..IpcRequest::default()
        };
        let set_line = encode_ipc_request(&set_req).expect("encode set_params");
        assert!(set_line.contains("\"cmd\":\"set_params\""));
        assert!(set_line.contains("\"split_enabled\":false"));
        let set_dec = decode_ipc_request(req_bytes(&set_line)).expect("decode set");
        assert_eq!(set_dec.cmd, "set_params");
        assert_eq!(
            set_dec.fx_json,
            "{\"mode\":\"ascii\",\"split_enabled\":false}"
        );
        assert_eq!(set_dec.fx_msl, "");
        assert_eq!(set_dec.fx_hlsl, "");
        assert!(set_dec.packed_fx.is_empty());
    }

    #[test]
    fn ipc_legacy_v1_frames_without_fx_keep_defaults_and_omit_fx_on_encode() {
        let legacy = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":31,\"cmd\":\"apply\",\"target\":\"shader:aurora\",\"msl\":\"vertex float4 shader_vs\",\"params\":{\"speed\":0.8},\"packed_params\":[1,2]}",
        ))
        .expect("legacy apply");
        assert_eq!(legacy.v, 1);
        assert_eq!(legacy.cmd, "apply");
        assert_eq!(legacy.fx_msl, "");
        assert_eq!(legacy.fx_hlsl, "");
        assert!(legacy.packed_fx.is_empty());
        assert_eq!(legacy.fx_json, "{}");

        let legacy_set = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":32,\"cmd\":\"set_params\",\"params\":{\"speed\":0.4},\"packed_params\":[9]}",
        ))
        .expect("legacy set");
        assert_eq!(legacy_set.cmd, "set_params");
        assert_eq!(legacy_set.fx_json, "{}");
        assert_eq!(legacy_set.fx_msl, "");

        let line = encode_ipc_request(&sample_request(33, "status")).expect("status encode");
        assert!(!line.contains("\"fx_msl\""));
        assert!(!line.contains("\"fx_hlsl\""));
        assert!(!line.contains("\"packed_fx\""));
        assert!(!line.contains("\"fx\""));
        assert!(line.contains("\"v\":1"));

        let empty_fx = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":34,\"cmd\":\"update_params\",\"fx\":{}}",
        ))
        .expect("empty fx");
        assert_eq!(empty_fx.fx_json, "{}");
        let re = encode_ipc_request(&empty_fx).expect("re-encode");
        assert!(!re.contains("\"fx\""));
    }

    #[test]
    fn ipc_rejects_non_object_params_fx_and_bad_encode_payloads() {
        let bad_fx = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":41,\"cmd\":\"update_params\",\"fx\":[1,2]}",
        ))
        .expect_err("array fx");
        assert_eq!(bad_fx.code, "BP_ERR_INVALID_ARG");
        let bad_ver = decode_ipc_request(req_bytes(
            "{\"v\":2,\"id\":42,\"cmd\":\"update_params\",\"fx\":{}}",
        ))
        .expect_err("bad version");
        assert_eq!(bad_ver.code, "BP_ERR_UNSUPPORTED");
        let bad_params = decode_ipc_request(req_bytes(
            "{\"v\":1,\"id\":43,\"cmd\":\"set_params\",\"params\":\"text\"}",
        ))
        .expect_err("string params");
        assert_eq!(bad_params.code, "BP_ERR_INVALID_ARG");

        let mut bad_req = sample_request(44, "set_params");
        bad_req.params_json = "[1,2]".to_string();
        assert!(encode_ipc_request(&bad_req).is_err());
        let mut bad_fx = sample_request(45, "set_params");
        bad_fx.fx_json = "[]".to_string();
        assert!(encode_ipc_request(&bad_fx).is_err());
        let mut bad_cmd = sample_request(46, "status");
        bad_cmd.params_json = "not json".to_string();
        assert!(encode_ipc_request(&bad_cmd).is_err());
    }

    #[test]
    fn ipc_response_error_envelope_validation_and_default_code() {
        let missing_error = decode_ipc_response(req_bytes("{\"v\":1,\"id\":2,\"ok\":false}"))
            .expect_err("missing error");
        assert_eq!(missing_error.code, "BP_ERR_INVALID_ARG");
        let default_code = decode_ipc_response(req_bytes(
            "{\"v\":1,\"id\":3,\"ok\":false,\"error\":{\"msg\":\"boom\"}}",
        ))
        .expect("default error code");
        assert_eq!(default_code.error_code, "BP_ERR_INTERNAL");
        assert_eq!(default_code.error_msg, "boom");
        let bad_error_type = decode_ipc_response(req_bytes(
            "{\"v\":1,\"id\":4,\"ok\":false,\"error\":{\"code\":42}}",
        ))
        .expect_err("bad error code type");
        assert_eq!(bad_error_type.code, "BP_ERR_INVALID_ARG");
        let bad_error_shape = decode_ipc_response(req_bytes(
            "{\"v\":1,\"id\":5,\"ok\":false,\"error\":\"oops\"}",
        ))
        .expect_err("bad error shape");
        assert_eq!(bad_error_shape.code, "BP_ERR_INVALID_ARG");

        let bad_data = IpcResponse {
            id: 1,
            ok: true,
            data_json: "{broken".to_string(),
            ..IpcResponse::default()
        };
        assert!(encode_ipc_response(&bad_data).is_err());
    }

    #[test]
    fn ipc_defaults_match_documented_v1_schema() {
        let req = IpcRequest::default();
        assert_eq!(req.v, 1);
        assert_eq!(req.id, 1);
        assert_eq!(req.cmd, "status");
        assert_eq!(req.display, "all");
        assert_eq!(req.scale, "fill");
        assert_eq!(req.fps, 60);
        assert_eq!(req.render_scale, 0.75);
        assert!(req.muted);
        assert_eq!(req.volume, 50);
        assert!(req.pause_fs);
        assert!(req.pause_bat);
        assert!(!req.paused);
        assert_eq!(req.params_json, "{}");
        assert_eq!(req.fx_json, "{}");
        let resp = IpcResponse::default();
        assert!(resp.ok);
        assert_eq!(resp.data_json, "{}");
        let line = encode_ipc_request(&req).expect("encode default");
        let decoded = decode_ipc_request(req_bytes(&line)).expect("decode default");
        assert_eq!(decoded, req);
        let err = IpcError {
            code: "BP_ERR_INVALID_ARG".to_string(),
            msg: "bad".to_string(),
        };
        assert_eq!(err.to_string(), "BP_ERR_INVALID_ARG: bad");
    }

    #[test]
    fn ipc_raw_field_scanner_preserves_nested_objects_and_escaped_keys() {
        let line = "{\"v\":1,\"id\":50,\"cmd\":\"set_params\",\"params\":{\"a\":{\"b\":1},\"c\":[1,2]},\"fx\":{\"mode\":\"ascii\",\"split_enabled\":true}}";
        let decoded = decode_ipc_request(req_bytes(line)).expect("decode");
        assert_eq!(decoded.params_json, "{\"a\":{\"b\":1},\"c\":[1,2]}");
        assert_eq!(decoded.fx_json, "{\"mode\":\"ascii\",\"split_enabled\":true}");

        let escaped_key =
            "{\"v\":1,\"id\":51,\"cmd\":\"set_params\",\"par\\u0061ms\":{\"x\":true}}";
        let decoded_escaped = decode_ipc_request(req_bytes(escaped_key)).expect("escaped key");
        assert_eq!(decoded_escaped.params_json, "{\"x\":true}");
    }
}
