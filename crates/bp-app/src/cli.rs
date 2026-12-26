//! Command-line argument parser for the `rastra` single binary (`ADR-0006`).

use bp_core::binary::ascii_lower;
use bp_core::config::{ScaleMode, scale_mode_from_str};
use bp_core::effects::{FxConfig, FxMode, FxPalette};
use bp_core::project::classify_file_ext;

fn sanitize_f32(v: f32, default: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        default
    }
}

pub fn clamp_render_scale(v: f32) -> f32 {
    sanitize_f32(v, 0.75, 0.5, 1.0)
}

pub fn clamp_shader_speed(v: f32) -> f32 {
    sanitize_f32(v, 1.0, 0.25, 2.0)
}

/// Clamp daemon/playback target FPS strictly to `15..=120` (default `60`) so
/// `interval == 0` 100% CPU loops are impossible across Rust, macOS, and Windows.
pub fn clamp_fps(v: i32) -> i32 {
    if v <= 0 {
        60
    } else {
        v.clamp(15, 120)
    }
}

/// Shared FX CLI flags across `smoke-render`, `play`, `apply`, `set`, `update-params`.
#[derive(Clone, Debug, PartialEq)]
pub struct FxFlagSet {
    pub mode: String,
    pub density: f32,
    pub scale: f32,
    pub bayer: f32,
    pub palette: String,
    pub crt: f32,
    pub chroma: f32,
    pub grain: f32,
    pub bloom: f32,
    pub glitch: f32,
    pub split: f32,
    pub color_mix: f32,
    pub contrast: f32,
    pub any_set: bool,
}

impl Default for FxFlagSet {
    fn default() -> Self {
        Self {
            mode: "none".to_string(),
            density: 64.0,
            scale: 0.75,
            bayer: 4.0,
            palette: "original".to_string(),
            crt: 0.0,
            chroma: 0.0,
            grain: 0.0,
            bloom: 0.0,
            glitch: 0.0,
            split: 0.0,
            color_mix: 0.85,
            contrast: 1.0,
            any_set: false,
        }
    }
}

impl FxFlagSet {
    pub fn to_fx_config(&self) -> FxConfig {
        let m = ascii_lower(self.mode.trim());
        let pal = parse_palette_arg(&self.palette);
        let density = sanitize_f32(self.density, 64.0, 16.0, 128.0);
        let scale = sanitize_f32(self.scale, 0.75, 0.25, 2.0);
        let bayer_f = sanitize_f32(self.bayer, 4.0, 2.0, 8.0);
        let crt_in = sanitize_f32(self.crt, 0.0, 0.0, 1.0);
        let chroma_in = sanitize_f32(self.chroma, 0.0, 0.0, 1.0);
        let grain_in = sanitize_f32(self.grain, 0.0, 0.0, 1.0);
        let bloom_in = sanitize_f32(self.bloom, 0.0, 0.0, 1.0);
        let glitch_in = sanitize_f32(self.glitch, 0.0, 0.0, 1.0);
        let split_in = sanitize_f32(self.split, 0.0, 0.0, 1.0);
        let color_mix = sanitize_f32(self.color_mix, 0.85, 0.0, 1.0);
        let contrast = sanitize_f32(self.contrast, 1.0, 0.5, 2.0);

        let crt_v = if m == "crt" && crt_in <= 0.0 {
            0.85
        } else {
            crt_in
        };
        let chroma_v = if m == "chromatic" && chroma_in <= 0.0 {
            0.85
        } else {
            chroma_in
        };
        let grain_v = if m == "grain" && grain_in <= 0.0 {
            0.75
        } else {
            grain_in
        };
        let bloom_v = if m == "bloom" && bloom_in <= 0.0 {
            0.75
        } else {
            bloom_in
        };
        let glitch_v = if m == "glitch" && glitch_in <= 0.0 {
            0.75
        } else {
            glitch_in
        };
        let split_v = if m == "split" && split_in <= 0.0 {
            0.5
        } else {
            split_in
        };
        FxConfig {
            mode: FxMode::from_label(&self.mode),
            density,
            scale,
            bayer_size: bayer_f.round() as i32,
            palette: pal,
            crt: crt_v,
            chromatic: chroma_v,
            grain: grain_v,
            bloom: bloom_v,
            glitch: glitch_v,
            split_enabled: m == "split" || split_v > 0.0,
            split_pos: if split_v > 0.0 { split_v } else { 0.5 },
            color_mix,
            contrast,
            tint_r: 1.0,
            tint_g: 1.0,
            tint_b: 1.0,
        }
    }
}

pub fn parse_palette_arg(raw: &str) -> FxPalette {
    let trimmed = raw.trim();
    if let Ok(num) = trimmed.parse::<f32>() {
        return match num.round() as i32 {
            1 => FxPalette::OneBit,
            2 => FxPalette::GameBoy,
            3 => FxPalette::Cga,
            4 => FxPalette::Pico8,
            5 => FxPalette::C64,
            6 => FxPalette::Custom,
            _ => FxPalette::Original,
        };
    }
    FxPalette::from_label(trimmed)
}

/// Parsed command-line options for `daemon`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DaemonArgs {
    pub foreground: bool,
    pub socket_path: String,
    pub duration_sec: i32,
    pub no_restore: bool,
}

/// Parsed command-line options for `next`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NextArgs {
    pub socket_path: String,
    pub display_id: String,
    pub shader_only: bool,
}

/// Parsed command-line options for `play`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayArgs {
    pub target: String,
    pub monitor_idx: i32,
    pub display_id: String,
    pub scale_mode: ScaleMode,
    pub fps_limit: i32,
    pub render_scale: f32,
    pub shader_speed: f32,
    pub volume: i32,
    pub muted: bool,
    pub pause_fs: bool,
    pub pause_bat: bool,
    pub duration_sec: i32,
    pub fx: FxFlagSet,
    pub daemon: bool,
    pub socket_path: String,
}

impl PlayArgs {
    pub fn new(target: String) -> Self {
        Self {
            target,
            monitor_idx: -1,
            display_id: "all".to_string(),
            scale_mode: ScaleMode::Fill,
            fps_limit: 60,
            render_scale: 0.75,
            shader_speed: 1.0,
            volume: 50,
            muted: true,
            pause_fs: true,
            pause_bat: true,
            duration_sec: 0,
            fx: FxFlagSet::default(),
            daemon: false,
            socket_path: String::new(),
        }
    }
}

/// Parsed command-line options for `stop`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StopArgs {
    pub force: bool,
    pub socket_path: String,
}

/// Parsed command-line options for `smoke-render`.
#[derive(Clone, Debug, PartialEq)]
pub struct SmokeRenderArgs {
    pub target: String,
    pub out_path: String,
    pub width: u32,
    pub height: u32,
    pub time_sec: f32,
    pub force_cpu: bool,
    pub fx: FxFlagSet,
}

impl SmokeRenderArgs {
    pub fn new(target: String, out_path: String) -> Self {
        Self {
            target,
            out_path,
            width: 640,
            height: 360,
            time_sec: 2.0,
            force_cpu: false,
            fx: FxFlagSet::default(),
        }
    }
}

/// Parsed command-line options for `set`, `apply`, and `update-params`.
#[derive(Clone, Debug, PartialEq)]
pub struct FxIpcArgs {
    pub cmd: String,
    pub target: String,
    pub socket_path: String,
    pub speed: Option<f32>,
    pub fx: FxFlagSet,
}

/// Parsed action for `autostart enable|disable|status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutostartAction {
    Enable,
    Disable,
    Status,
}

/// Parsed command-line options for `gui`.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiArgs {
    pub headless_out: Option<String>,
    pub frames: u32,
    pub view: String,
    pub theme: Option<String>,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub socket_path: String,
    pub filters_open: bool,
    pub query: Option<String>,
}

impl Default for GuiArgs {
    fn default() -> Self {
        Self {
            headless_out: None,
            frames: 15,
            view: "studio".to_string(),
            theme: None,
            width: 1280,
            height: 760,
            scale: 2.0,
            socket_path: String::new(),
            filters_open: false,
            query: None,
        }
    }
}

/// Parsed action for `cache status|gc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheAction {
    Status,
    Gc,
}

/// Parsed command-line options for `cache`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheArgs {
    pub action: CacheAction,
    pub root: Option<String>,
    pub quota_mib: Option<u64>,
}

/// Parsed command-line options for `catalog search <query>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogSearchArgs {
    pub query: String,
    pub wallhaven: bool,
    pub min_res: Option<String>,
    pub aspect: Option<String>,
    pub category: Option<String>,
    pub page: u16,
    pub limit: usize,
    pub json: bool,
}

impl Default for CatalogSearchArgs {
    fn default() -> Self {
        Self {
            query: String::new(),
            wallhaven: false,
            min_res: None,
            aspect: None,
            category: None,
            page: 1,
            limit: 24,
            json: false,
        }
    }
}

/// Parsed command-line options for `catalog`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogArgs {
    pub json: bool,
    pub policy: bool,
    pub verify_path: Option<String>,
    pub search: Option<CatalogSearchArgs>,
}

/// Parsed top-level CLI command.
#[derive(Clone, Debug, PartialEq)]
pub enum CliCmd {
    Gui(GuiArgs),
    Version,
    Help,
    Doctor,
    Shaders,
    Monitors,
    Scan { dir: String },
    Catalog(CatalogArgs),
    Cache(CacheArgs),
    Import { target: String, out_path: Option<String> },
    Inspect { path: String },
    Unpack { pkg_path: String, out_dir: String, decode_tex: bool },
    Daemon(DaemonArgs),
    Next(NextArgs),
    Play(PlayArgs),
    Stop(StopArgs),
    Status { socket_path: String },
    Metrics { socket_path: String },
    Pause { paused: bool, socket_path: String },
    Autostart(AutostartAction),
    SmokeRender(SmokeRenderArgs),
    FxIpc(FxIpcArgs),
    Error(String),
}

fn parse_monitor_arg(s: &str) -> i32 {
    if ascii_lower(s.trim()) == "all" {
        return -1;
    }
    s.trim().parse::<i32>().unwrap_or(-1)
}

fn parse_socket_opt(args: &[String], start: usize) -> Option<String> {
    let mut sock = String::new();
    let mut i = start;
    while i < args.len() {
        if args[i] == "--socket" && i + 1 < args.len() {
            sock = args[i + 1].clone();
            i += 2;
        } else {
            return None;
        }
    }
    Some(sock)
}

fn try_parse_fx_flag(args: &[String], i: &mut usize, fx: &mut FxFlagSet) -> bool {
    let flag = args[*i].as_str();
    if *i + 1 >= args.len() {
        return false;
    }
    let val = args[*i + 1].as_str();
    match flag {
        "--fx" => {
            fx.mode = val.to_string();
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-density" => {
            fx.density = val.parse::<f32>().unwrap_or(64.0);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-scale" => {
            fx.scale = val.parse::<f32>().unwrap_or(0.75);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-bayer" => {
            fx.bayer = val.parse::<f32>().unwrap_or(4.0);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-palette" => {
            fx.palette = val.to_string();
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-crt" => {
            fx.crt = val.parse::<f32>().unwrap_or(0.0);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-chroma" => {
            fx.chroma = val.parse::<f32>().unwrap_or(0.0);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-grain" => {
            fx.grain = val.parse::<f32>().unwrap_or(0.0);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-bloom" => {
            fx.bloom = val.parse::<f32>().unwrap_or(0.0);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-glitch" => {
            fx.glitch = val.parse::<f32>().unwrap_or(0.0);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-split" => {
            fx.split = val.parse::<f32>().unwrap_or(0.5);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-mix" => {
            fx.color_mix = val.parse::<f32>().unwrap_or(0.85);
            fx.any_set = true;
            *i += 2;
            true
        }
        "--fx-contrast" => {
            fx.contrast = val.parse::<f32>().unwrap_or(1.0);
            fx.any_set = true;
            *i += 2;
            true
        }
        _ => false,
    }
}

fn parse_gui_args(args: &[String], start: usize) -> CliCmd {
    let mut ga = GuiArgs::default();
    let mut i = start;
    while i < args.len() {
        match args[i].as_str() {
            "--headless-render" if i + 1 < args.len() => {
                ga.headless_out = Some(args[i + 1].clone());
                i += 2;
            }
            "--frames" if i + 1 < args.len() => {
                ga.frames = args[i + 1].parse::<u32>().unwrap_or(15).clamp(1, 600);
                i += 2;
            }
            "--view" if i + 1 < args.len() => {
                let v = ascii_lower(args[i + 1].trim());
                if !matches!(v.as_str(), "studio" | "library" | "displays") {
                    return CliCmd::Error(format!(
                        "unknown --view '{v}' (expected studio|library|displays)"
                    ));
                }
                ga.view = v;
                i += 2;
            }
            "--theme" if i + 1 < args.len() => {
                ga.theme = Some(args[i + 1].trim().to_string());
                i += 2;
            }
            "--width" if i + 1 < args.len() => {
                ga.width = args[i + 1].parse::<u32>().unwrap_or(1280).clamp(640, 4096);
                i += 2;
            }
            "--height" if i + 1 < args.len() => {
                ga.height = args[i + 1].parse::<u32>().unwrap_or(760).clamp(420, 2160);
                i += 2;
            }
            "--scale" if i + 1 < args.len() => {
                let s = args[i + 1].parse::<f32>().unwrap_or(2.0);
                ga.scale = sanitize_f32(s, 2.0, 1.0, 3.0);
                i += 2;
            }
            "--socket" if i + 1 < args.len() => {
                ga.socket_path = args[i + 1].clone();
                i += 2;
            }
            "--filters-open" => {
                ga.filters_open = true;
                i += 1;
            }
            "--query" if i + 1 < args.len() => {
                ga.query = Some(args[i + 1].clone());
                i += 2;
            }
            other => return CliCmd::Error(format!("unknown flag for gui: {other}")),
        }
    }
    CliCmd::Gui(ga)
}

fn parse_cache_args(args: &[String], start: usize) -> CliCmd {
    const USAGE: &str = "usage: rastra cache status|gc [--root <dir>] [--quota-mib N]";
    if start >= args.len() {
        return CliCmd::Error(USAGE.to_string());
    }
    let action = match ascii_lower(args[start].trim()).as_str() {
        "status" => CacheAction::Status,
        "gc" => CacheAction::Gc,
        _ => return CliCmd::Error(USAGE.to_string()),
    };
    let mut root = None;
    let mut quota_mib = None;
    let mut i = start + 1;
    while i < args.len() {
        match args[i].as_str() {
            "--root" if i + 1 < args.len() => {
                root = Some(args[i + 1].clone());
                i += 2;
            }
            "--quota-mib" if i + 1 < args.len() => {
                let Ok(v) = args[i + 1].parse::<u64>() else {
                    return CliCmd::Error(format!("invalid --quota-mib: {}", args[i + 1]));
                };
                quota_mib = Some(v);
                i += 2;
            }
            other => return CliCmd::Error(format!("unknown flag for cache: {other}")),
        }
    }
    CliCmd::Cache(CacheArgs {
        action,
        root,
        quota_mib,
    })
}

fn parse_catalog_search_args(args: &[String], start: usize) -> CliCmd {
    let mut sa = CatalogSearchArgs::default();
    let mut query_parts: Vec<String> = Vec::new();
    let mut i = start;
    while i < args.len() {
        match args[i].as_str() {
            "--wallhaven" => {
                sa.wallhaven = true;
                i += 1;
            }
            "--json" => {
                sa.json = true;
                i += 1;
            }
            "--min-res" if i + 1 < args.len() => {
                sa.min_res = Some(args[i + 1].clone());
                i += 2;
            }
            "--aspect" if i + 1 < args.len() => {
                sa.aspect = Some(args[i + 1].clone());
                i += 2;
            }
            "--category" if i + 1 < args.len() => {
                sa.category = Some(args[i + 1].clone());
                i += 2;
            }
            "--page" if i + 1 < args.len() => {
                sa.page = args[i + 1].parse::<u16>().unwrap_or(1).max(1);
                i += 2;
            }
            "--limit" if i + 1 < args.len() => {
                sa.limit = args[i + 1].parse::<usize>().unwrap_or(24).clamp(1, 200);
                i += 2;
            }
            other if other.starts_with("--") => {
                return CliCmd::Error(format!("unknown flag for catalog search: {other}"));
            }
            token => {
                query_parts.push(token.to_string());
                i += 1;
            }
        }
    }
    sa.query = query_parts.join(" ");
    CliCmd::Catalog(CatalogArgs {
        json: sa.json,
        search: Some(sa),
        ..CatalogArgs::default()
    })
}

fn parse_catalog_args(args: &[String], start: usize) -> CliCmd {
    if args.get(start).is_some_and(|s| s == "search") {
        return parse_catalog_search_args(args, start + 1);
    }
    let mut ca = CatalogArgs::default();
    let mut i = start;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                ca.json = true;
                i += 1;
            }
            "--policy" => {
                ca.policy = true;
                i += 1;
            }
            "--verify" => {
                if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                    ca.verify_path = Some(args[i + 1].clone());
                    i += 2;
                } else {
                    ca.verify_path = Some(String::new());
                    i += 1;
                }
            }
            other => return CliCmd::Error(format!("unknown flag for catalog: {other}")),
        }
    }
    CliCmd::Catalog(ca)
}

fn parse_import_args(args: &[String], start: usize) -> CliCmd {
    const USAGE: &str = "usage: rastra import <dir|shader.fs|.glsl|.wgsl|.hex|.gpl> [--out <path>]";
    if start >= args.len() {
        return CliCmd::Error(USAGE.to_string());
    }
    let target = args[start].clone();
    let mut out_path = None;
    let mut i = start + 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out" if i + 1 < args.len() => {
                out_path = Some(args[i + 1].clone());
                i += 2;
            }
            other => return CliCmd::Error(format!("unknown flag for import: {other}")),
        }
    }
    CliCmd::Import { target, out_path }
}

fn parse_daemon_args(args: &[String], start: usize) -> CliCmd {
    let mut da = DaemonArgs::default();
    let mut i = start;
    while i < args.len() {
        match args[i].as_str() {
            "--foreground" => {
                da.foreground = true;
                i += 1;
            }
            "--no-restore" => {
                da.no_restore = true;
                i += 1;
            }
            "--socket" if i + 1 < args.len() => {
                da.socket_path = args[i + 1].clone();
                i += 2;
            }
            "--duration" if i + 1 < args.len() => {
                da.duration_sec = args[i + 1].parse::<i32>().unwrap_or(0);
                i += 2;
            }
            other => return CliCmd::Error(format!("unknown flag for daemon: {other}")),
        }
    }
    CliCmd::Daemon(da)
}

fn parse_next_args(args: &[String], start: usize) -> CliCmd {
    let mut na = NextArgs::default();
    let mut i = start;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" if i + 1 < args.len() => {
                na.socket_path = args[i + 1].clone();
                i += 2;
            }
            "--display" if i + 1 < args.len() => {
                na.display_id = args[i + 1].trim().to_string();
                i += 2;
            }
            "--shader-only" => {
                na.shader_only = true;
                i += 1;
            }
            other => return CliCmd::Error(format!("unknown flag for next: {other}")),
        }
    }
    CliCmd::Next(na)
}

fn parse_stop_args(args: &[String], start: usize) -> CliCmd {
    let mut sa = StopArgs::default();
    let mut i = start;
    while i < args.len() {
        match args[i].as_str() {
            "--force" => {
                sa.force = true;
                i += 1;
            }
            "--socket" if i + 1 < args.len() => {
                sa.socket_path = args[i + 1].clone();
                i += 2;
            }
            other => return CliCmd::Error(format!("unknown flag for stop: {other}")),
        }
    }
    CliCmd::Stop(sa)
}

fn parse_pause_args(args: &[String], start: usize) -> CliCmd {
    const USAGE: &str = "usage: rastra pause on|off [--socket <path>]";
    if start >= args.len() {
        return CliCmd::Error(USAGE.to_string());
    }
    let paused = match ascii_lower(args[start].trim()).as_str() {
        "on" => true,
        "off" => false,
        _ => return CliCmd::Error(USAGE.to_string()),
    };
    match parse_socket_opt(args, start + 1) {
        Some(socket_path) => CliCmd::Pause { paused, socket_path },
        None => CliCmd::Error(USAGE.to_string()),
    }
}

fn parse_autostart_args(args: &[String], start: usize) -> CliCmd {
    const USAGE: &str = "usage: rastra autostart enable|disable|status";
    if start + 1 != args.len() {
        return CliCmd::Error(USAGE.to_string());
    }
    match ascii_lower(args[start].trim()).as_str() {
        "enable" => CliCmd::Autostart(AutostartAction::Enable),
        "disable" => CliCmd::Autostart(AutostartAction::Disable),
        "status" => CliCmd::Autostart(AutostartAction::Status),
        _ => CliCmd::Error(USAGE.to_string()),
    }
}

fn parse_play_args(args: &[String], start: usize) -> CliCmd {
    if start >= args.len() {
        return CliCmd::Error("usage: rastra play <target> [options]".to_string());
    }
    let mut pa = PlayArgs::new(args[start].clone());
    let mut i = start + 1;
    while i < args.len() {
        if try_parse_fx_flag(args, &mut i, &mut pa.fx) {
            continue;
        }
        match args[i].as_str() {
            "--monitor" if i + 1 < args.len() => {
                pa.monitor_idx = parse_monitor_arg(&args[i + 1]);
                i += 2;
            }
            "--display" if i + 1 < args.len() => {
                let d = args[i + 1].trim();
                pa.display_id = if d.is_empty() {
                    "all".to_string()
                } else {
                    d.to_string()
                };
                i += 2;
            }
            "--scale" if i + 1 < args.len() => {
                pa.scale_mode = scale_mode_from_str(&args[i + 1]);
                i += 2;
            }
            "--fps" if i + 1 < args.len() => {
                pa.fps_limit = clamp_fps(args[i + 1].parse::<i32>().unwrap_or(60));
                i += 2;
            }
            "--render-scale" if i + 1 < args.len() => {
                let raw = args[i + 1].parse::<f32>().unwrap_or(0.75);
                pa.render_scale = clamp_render_scale(raw);
                i += 2;
            }
            "--speed" if i + 1 < args.len() => {
                let raw = args[i + 1].parse::<f32>().unwrap_or(1.0);
                pa.shader_speed = clamp_shader_speed(raw);
                i += 2;
            }
            "--volume" if i + 1 < args.len() => {
                pa.volume = args[i + 1].parse::<i32>().unwrap_or(50).clamp(0, 100);
                i += 2;
            }
            "--duration" if i + 1 < args.len() => {
                pa.duration_sec = args[i + 1].parse::<i32>().unwrap_or(0);
                i += 2;
            }
            "--socket" if i + 1 < args.len() => {
                pa.socket_path = args[i + 1].clone();
                i += 2;
            }
            "--muted" => {
                pa.muted = true;
                i += 1;
            }
            "--unmuted" => {
                pa.muted = false;
                i += 1;
            }
            "--no-pause-fullscreen" => {
                pa.pause_fs = false;
                i += 1;
            }
            "--no-pause-battery" => {
                pa.pause_bat = false;
                i += 1;
            }
            "--daemon" => {
                pa.daemon = true;
                i += 1;
            }
            other => return CliCmd::Error(format!("unknown flag for play: {other}")),
        }
    }
    CliCmd::Play(pa)
}

fn parse_smoke_args(args: &[String], start: usize) -> CliCmd {
    if start + 1 >= args.len() {
        return CliCmd::Error(
            "usage: rastra smoke-render <shader-id> <out.png> [--width W] [--height H] [--time T] [--cpu]"
                .to_string(),
        );
    }
    let mut sa = SmokeRenderArgs::new(args[start].clone(), args[start + 1].clone());
    let mut i = start + 2;
    while i < args.len() {
        if try_parse_fx_flag(args, &mut i, &mut sa.fx) {
            continue;
        }
        match args[i].as_str() {
            "--width" if i + 1 < args.len() => {
                sa.width = args[i + 1].parse::<u32>().unwrap_or(640);
                i += 2;
            }
            "--height" if i + 1 < args.len() => {
                sa.height = args[i + 1].parse::<u32>().unwrap_or(360);
                i += 2;
            }
            "--time" if i + 1 < args.len() => {
                sa.time_sec = args[i + 1].parse::<f32>().unwrap_or(2.0);
                i += 2;
            }
            "--cpu" => {
                sa.force_cpu = true;
                i += 1;
            }
            other => return CliCmd::Error(format!("unknown flag for smoke-render: {other}")),
        }
    }
    CliCmd::SmokeRender(sa)
}

fn parse_fx_ipc_args(args: &[String], start: usize, cmd: &str) -> CliCmd {
    let mut fa = FxIpcArgs {
        cmd: cmd.to_string(),
        target: String::new(),
        socket_path: String::new(),
        speed: None,
        fx: FxFlagSet {
            mode: if cmd == "apply" {
                "none".to_string()
            } else {
                "ascii".to_string()
            },
            ..FxFlagSet::default()
        },
    };
    let mut i = start;
    if cmd == "apply" {
        if start >= args.len() {
            return CliCmd::Error(
                "usage: rastra apply <target> [--fx <mode>] [--socket <path>]".to_string(),
            );
        }
        fa.target = args[start].clone();
        i = start + 1;
    } else if start < args.len() && !args[start].starts_with("--") {
        fa.target = args[start].clone();
        i = start + 1;
    }
    while i < args.len() {
        if try_parse_fx_flag(args, &mut i, &mut fa.fx) {
            continue;
        }
        match args[i].as_str() {
            "--socket" if i + 1 < args.len() => {
                fa.socket_path = args[i + 1].clone();
                i += 2;
            }
            "--speed" if i + 1 < args.len() => {
                let raw = args[i + 1].parse::<f32>().unwrap_or(1.0);
                fa.speed = Some(clamp_shader_speed(raw));
                i += 2;
            }
            other => return CliCmd::Error(format!("unknown flag for {cmd}: {other}")),
        }
    }
    CliCmd::FxIpc(fa)
}

/// Parse user command-line arguments (`args` excludes argv[0]).
pub fn parse_cli(args: &[String]) -> CliCmd {
    if args.is_empty() {
        return CliCmd::Gui(GuiArgs::default());
    }
    let first = &args[0];
    let first_low = ascii_lower(first);
    if classify_file_ext(first).is_some()
        || first_low.ends_with(".bp-scene.json")
        || first_low.ends_with("scene.json")
    {
        return parse_play_args(args, 0);
    }
    match first.as_str() {
        "gui" => parse_gui_args(args, 1),
        "--headless-render" => parse_gui_args(args, 0),
        "--version" | "version" | "-v" => CliCmd::Version,
        "help" | "-h" | "--help" => CliCmd::Help,
        "doctor" => CliCmd::Doctor,
        "shaders" => CliCmd::Shaders,
        "monitors" => CliCmd::Monitors,
        "daemon" => parse_daemon_args(args, 1),
        "next" => parse_next_args(args, 1),
        "stop" => parse_stop_args(args, 1),
        "status" => match parse_socket_opt(args, 1) {
            Some(socket_path) => CliCmd::Status { socket_path },
            None => CliCmd::Error("usage: rastra status [--socket <path>]".to_string()),
        },
        "metrics" => match parse_socket_opt(args, 1) {
            Some(socket_path) => CliCmd::Metrics { socket_path },
            None => CliCmd::Error("usage: rastra metrics [--socket <path>]".to_string()),
        },
        "pause" => parse_pause_args(args, 1),
        "autostart" => parse_autostart_args(args, 1),
        "scan" => CliCmd::Scan {
            dir: args.get(1).cloned().unwrap_or_default(),
        },
        "catalog" => parse_catalog_args(args, 1),
        "cache" => parse_cache_args(args, 1),
        "import" => parse_import_args(args, 1),
        "inspect" => match args.get(1) {
            Some(path) => CliCmd::Inspect { path: path.clone() },
            None => CliCmd::Error("usage: rastra inspect <path>".to_string()),
        },
        "unpack" => {
            if args.len() < 3 {
                CliCmd::Error("usage: rastra unpack <file.pkg> <out_dir> [--decode-tex]".to_string())
            } else {
                CliCmd::Unpack {
                    pkg_path: args[1].clone(),
                    out_dir: args[2].clone(),
                    decode_tex: args.get(3).is_some_and(|s| s == "--decode-tex"),
                }
            }
        }
        "play" => parse_play_args(args, 1),
        "smoke-render" => parse_smoke_args(args, 1),
        "set" => parse_fx_ipc_args(args, 1, "set"),
        "apply" => parse_fx_ipc_args(args, 1, "apply"),
        "update-params" => parse_fx_ipc_args(args, 1, "update-params"),
        other => CliCmd::Error(format!("unknown command: {other} (try 'rastra help')")),
    }
}
