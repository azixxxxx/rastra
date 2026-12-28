//! Command-line argument parser for the `rastra` single binary (`ADR-0006`).

use bp_core::binary::ascii_lower;
use bp_core::config::{ScaleMode, scale_mode_from_str};
use bp_core::effects::{FxConfig, FxConfigV2, FxMode, FxPalette};
use bp_core::project::classify_file_ext;

fn sanitize_f32(v: f32, default: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        default
    }
}

pub fn clamp_render_scale(v: f32) -> f32 {
    sanitize_f32(v, 1.0, 0.5, 1.0)
}

pub fn clamp_shader_speed(v: f32) -> f32 {
    sanitize_f32(v, 1.0, 0.25, 2.0)
}

/// Clamp daemon/playback target FPS strictly to `15..=120` (default `60`) so
/// `interval == 0` 100% CPU loops are impossible across Rust, macOS, and Windows.
pub fn clamp_fps(v: i32) -> i32 {
    if v <= 0 { 60 } else { v.clamp(15, 120) }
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
    supplied: Vec<String>,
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
            supplied: Vec::new(),
        }
    }
}

impl FxFlagSet {
    /// Patch an [`FxConfigV2`] while preserving modular `motion`, `param_a`, `param_b`, `param_c`,
    /// and `speed` unless `--fx` explicitly switches to a different mode.
    pub fn patch_v2(&self, mut base: FxConfigV2) -> FxConfigV2 {
        if self.supplied.iter().any(|flag| flag == "--fx") {
            if self.mode.eq_ignore_ascii_case("none") {
                let speed = base.speed;
                let patched_base = self.patch(FxConfig::default());
                return FxConfigV2 {
                    base: patched_base,
                    speed,
                    ..FxConfigV2::default()
                };
            }
            let patched_base = self.patch(base.base);
            if patched_base.mode != base.base.mode {
                let speed = base.speed;
                base = FxConfigV2::from(&patched_base);
                base.speed = speed;
                return base;
            }
            base.base = patched_base;
            return base;
        }
        base.base = self.patch(base.base);
        base
    }

    pub fn patch(&self, mut base: FxConfig) -> FxConfig {
        let values = self.to_fx_config();
        if self.supplied.iter().any(|flag| flag == "--fx") {
            if self.mode.eq_ignore_ascii_case("none") {
                base = FxConfig::default();
            }
            base.mode = values.mode;
            match ascii_lower(self.mode.trim()).as_str() {
                "crt" => base.crt = values.crt,
                "chromatic" => base.chromatic = values.chromatic,
                "grain" => base.grain = values.grain,
                "bloom" => base.bloom = values.bloom,
                "glitch" => base.glitch = values.glitch,
                "split" => {
                    base.split_enabled = true;
                    base.split_pos = values.split_pos;
                }
                _ => (),
            }
        }
        for flag in &self.supplied {
            match flag.as_str() {
                "--fx-density" => base.density = values.density,
                "--fx-scale" => base.scale = values.scale,
                "--fx-bayer" => base.bayer_size = values.bayer_size,
                "--fx-palette" => base.palette = values.palette,
                "--fx-crt" => base.crt = values.crt,
                "--fx-chroma" => base.chromatic = values.chromatic,
                "--fx-grain" => base.grain = values.grain,
                "--fx-bloom" => base.bloom = values.bloom,
                "--fx-glitch" => base.glitch = values.glitch,
                "--fx-split" => {
                    base.split_enabled = values.split_enabled;
                    base.split_pos = values.split_pos;
                }
                "--fx-mix" => base.color_mix = values.color_mix,
                "--fx-contrast" => base.contrast = values.contrast,
                _ => (),
            }
        }
        base
    }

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
    pub supplied_flags: Vec<String>,
}

impl PlayArgs {
    pub fn new(target: String) -> Self {
        Self {
            target,
            monitor_idx: -1,
            display_id: "all".to_string(),
            scale_mode: ScaleMode::Fill,
            fps_limit: 60,
            render_scale: 1.0,
            shader_speed: 1.0,
            volume: 50,
            muted: true,
            pause_fs: true,
            pause_bat: true,
            duration_sec: 0,
            fx: FxFlagSet::default(),
            daemon: false,
            socket_path: String::new(),
            supplied_flags: Vec::new(),
        }
    }

    pub fn has_flag(&self, flag: &str) -> bool {
        self.supplied_flags.iter().any(|f| f == flag)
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
            view: "library".to_string(),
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoArgs {
    pub path: String,
    pub title: Option<String>,
    pub license: Option<String>,
    pub author: Option<String>,
    pub tags: Option<String>,
    pub out_dir: Option<String>,
    pub json: bool,
}

pub const SUBMIT_USAGE: &str = "rastra submit-video <path> --title <TITLE> --license <cc0-1.0|cc-by-4.0> [--author <AUTHOR>] [--tags <CSV>] [--out-dir <DIR>] [--json]";
pub const IMPORT_USAGE: &str = "rastra import-video <path> [--title <TITLE>] [--json]";
pub const SHADER_USAGE: &str = "rastra shader-qa [--render-dir <DIR>] [--json]";
pub const FX_QA_USAGE: &str = "rastra fx-qa (<slug>|--all) [--wgsl <PATH>] [--std <PATH>] [--post <PATH>] [--baselines <DIR>] --photo <PNG> --out-dir <DIR> [--json]";
pub const DEPTH_MODEL_USAGE: &str = "rastra depth-model status|install|remove [--json]";

/// Parsed command-line options for `rastra fx-qa`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FxQaArgs {
    pub slug: Option<String>,
    pub all: bool,
    pub wgsl_path: Option<String>,
    pub std_path: Option<String>,
    pub post_path: Option<String>,
    pub baselines_dir: Option<String>,
    pub photo_path: String,
    pub out_dir: String,
    pub json: bool,
}

fn parse_fx_qa(args: &[String]) -> CliCmd {
    if args.len() == 2 && (args[1] == "--help" || args[1] == "-h") {
        return CliCmd::Usage(FX_QA_USAGE);
    }
    let mut slug = None;
    let mut all = false;
    let mut wgsl_path = None;
    let mut std_path = None;
    let mut post_path = None;
    let mut baselines_dir = None;
    let mut photo_path = None;
    let mut out_dir = None;
    let mut json = false;
    let mut it = args[1..].iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--help" | "-h" => return CliCmd::Usage(FX_QA_USAGE),
            "--all" if !all => all = true,
            "--json" if !json => json = true,
            "--wgsl" if wgsl_path.is_none() => wgsl_path = it.next().cloned(),
            "--std" if std_path.is_none() => std_path = it.next().cloned(),
            "--post" if post_path.is_none() => post_path = it.next().cloned(),
            "--baselines" if baselines_dir.is_none() => baselines_dir = it.next().cloned(),
            "--photo" if photo_path.is_none() => photo_path = it.next().cloned(),
            "--out-dir" if out_dir.is_none() => out_dir = it.next().cloned(),
            s if !s.starts_with("--") && slug.is_none() => slug = Some(s.to_owned()),
            _ => return CliCmd::Error(FX_QA_USAGE.into()),
        }
    }
    if all == slug.is_some() {
        return CliCmd::Error(FX_QA_USAGE.into());
    }
    let (Some(photo_path), Some(out_dir)) = (photo_path, out_dir) else {
        return CliCmd::Error(FX_QA_USAGE.into());
    };
    CliCmd::FxQa(FxQaArgs {
        slug,
        all,
        wgsl_path,
        std_path,
        post_path,
        baselines_dir,
        photo_path,
        out_dir,
        json,
    })
}

/// Parsed action for `depth-model status|install|remove`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthModelAction {
    Status,
    Install,
    Remove,
}

/// Parsed command-line options for `depth-model`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepthModelArgs {
    pub action: DepthModelAction,
    pub json: bool,
}

fn parse_depth_model_args(args: &[String], start: usize) -> CliCmd {
    if args.get(start).is_some_and(|s| s == "--help" || s == "-h") {
        return CliCmd::Usage(DEPTH_MODEL_USAGE);
    }
    let Some(sub) = args.get(start) else {
        return CliCmd::Error(DEPTH_MODEL_USAGE.to_string());
    };
    let action = match ascii_lower(sub.trim()).as_str() {
        "status" => DepthModelAction::Status,
        "install" => DepthModelAction::Install,
        "remove" => DepthModelAction::Remove,
        _ => return CliCmd::Error(DEPTH_MODEL_USAGE.to_string()),
    };
    let mut json = false;
    for flag in &args[start + 1..] {
        match flag.as_str() {
            "--json" if !json => json = true,
            _ => return CliCmd::Error(DEPTH_MODEL_USAGE.to_string()),
        }
    }
    CliCmd::DepthModel(DepthModelArgs { action, json })
}

fn parse_video(args: &[String], submit: bool) -> CliCmd {
    let usage = if submit { SUBMIT_USAGE } else { IMPORT_USAGE };
    if args.len() == 2 && args[1] == "--help" {
        return CliCmd::Usage(usage);
    }
    let Some(path) = args.get(1).filter(|s| !s.starts_with("--")) else {
        return CliCmd::Error(usage.into());
    };
    let mut video = VideoArgs {
        path: path.clone(),
        ..VideoArgs::default()
    };
    let mut flags = args[2..].iter();
    while let Some(flag) = flags.next() {
        let slot = match flag.as_str() {
            "--json" if !video.json => {
                video.json = true;
                continue;
            }
            "--title" => &mut video.title,
            "--license" if submit => &mut video.license,
            "--tags" if submit => &mut video.tags,
            "--author" if submit => &mut video.author,
            "--out-dir" if submit => &mut video.out_dir,
            _ => return CliCmd::Error(usage.into()),
        };
        if slot.is_some() {
            return CliCmd::Error(format!("duplicate {flag}"));
        }
        *slot = flags.next().cloned();
    }
    if submit {
        if video.title.is_none() || video.license.is_none() {
            return CliCmd::Error(usage.into());
        }
        CliCmd::SubmitVideo(video)
    } else {
        CliCmd::ImportVideo(video)
    }
}

fn parse_shader_qa(args: &[String]) -> CliCmd {
    let mut dir = None;
    let mut json = false;
    let mut flags = args[1..].iter();
    while let Some(flag) = flags.next() {
        match flag.as_str() {
            "--help" if args.len() == 2 => return CliCmd::Usage(SHADER_USAGE),
            "--json" if !json => json = true,
            "--render-dir" if dir.is_none() => dir = flags.next().cloned(),
            _ => return CliCmd::Error(SHADER_USAGE.into()),
        }
    }
    CliCmd::ShaderQa { dir, json }
}

/// Parsed top-level CLI command.
#[derive(Clone, Debug, PartialEq)]
pub enum CliCmd {
    Gui(GuiArgs),
    Usage(&'static str),
    SubmitVideo(VideoArgs),
    ImportVideo(VideoArgs),
    ShaderQa {
        dir: Option<String>,
        json: bool,
    },
    FxQa(FxQaArgs),
    Resize(String),
    Version,
    Help,
    Doctor,
    Shaders,
    Monitors,
    Scan {
        dir: String,
    },
    Catalog(CatalogArgs),
    Cache(CacheArgs),
    DepthModel(DepthModelArgs),
    Import {
        target: String,
        out_path: Option<String>,
    },
    Inspect {
        path: String,
    },
    Unpack {
        pkg_path: String,
        out_dir: String,
        decode_tex: bool,
    },
    Daemon(DaemonArgs),
    Next(NextArgs),
    Play(PlayArgs),
    Stop(StopArgs),
    Status {
        socket_path: String,
    },
    Metrics {
        socket_path: String,
    },
    Pause {
        paused: bool,
        socket_path: String,
    },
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

fn try_parse_fx_flag(
    args: &[String],
    i: &mut usize,
    fx: &mut FxFlagSet,
    allow_non_finite: bool,
) -> bool {
    let flag = args[*i].as_str();
    let Some(value) = args.get(*i + 1) else {
        return false;
    };
    if flag == "--fx" {
        fx.mode = value.clone();
    } else if flag == "--fx-palette" {
        fx.palette = value.clone();
    } else {
        let field = match flag {
            "--fx-density" => &mut fx.density,
            "--fx-scale" => &mut fx.scale,
            "--fx-bayer" => &mut fx.bayer,
            "--fx-crt" => &mut fx.crt,
            "--fx-chroma" => &mut fx.chroma,
            "--fx-grain" => &mut fx.grain,
            "--fx-bloom" => &mut fx.bloom,
            "--fx-glitch" => &mut fx.glitch,
            "--fx-split" => &mut fx.split,
            "--fx-mix" => &mut fx.color_mix,
            "--fx-contrast" => &mut fx.contrast,
            _ => return false,
        };
        let Ok(number) = value.parse::<f32>() else {
            return false;
        };
        if !allow_non_finite && !number.is_finite() {
            return false;
        }
        *field = number;
    }
    fx.supplied.push(flag.into());
    fx.any_set = true;
    *i += 2;
    true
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
            "--help" | "-h" => return CliCmd::Help,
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
            "--help" | "-h" => return CliCmd::Help,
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
            "--help" | "-h" => return CliCmd::Help,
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
            "--help" | "-h" => return CliCmd::Help,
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
            "--help" | "-h" => return CliCmd::Help,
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
            "--help" | "-h" => return CliCmd::Help,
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
            "--help" | "-h" => return CliCmd::Help,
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
            "--help" | "-h" => return CliCmd::Help,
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
        Some(socket_path) => CliCmd::Pause {
            paused,
            socket_path,
        },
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
        if try_parse_fx_flag(args, &mut i, &mut pa.fx, true) {
            continue;
        }
        match args[i].as_str() {
            "--monitor" if i + 1 < args.len() => {
                pa.monitor_idx = parse_monitor_arg(&args[i + 1]);
                pa.supplied_flags.push("--monitor".to_string());
                i += 2;
            }
            "--display" if i + 1 < args.len() => {
                let d = args[i + 1].trim();
                pa.display_id = if d.is_empty() {
                    "all".to_string()
                } else {
                    d.to_string()
                };
                pa.supplied_flags.push("--display".to_string());
                i += 2;
            }
            "--scale" if i + 1 < args.len() => {
                pa.scale_mode = scale_mode_from_str(&args[i + 1]);
                pa.supplied_flags.push("--scale".to_string());
                i += 2;
            }
            "--fps" if i + 1 < args.len() => {
                pa.fps_limit = clamp_fps(args[i + 1].parse::<i32>().unwrap_or(60));
                pa.supplied_flags.push("--fps".to_string());
                i += 2;
            }
            "--render-scale" if i + 1 < args.len() => {
                let raw = args[i + 1].parse::<f32>().unwrap_or(0.75);
                pa.render_scale = clamp_render_scale(raw);
                pa.supplied_flags.push("--render-scale".to_string());
                i += 2;
            }
            "--speed" if i + 1 < args.len() => {
                let raw = args[i + 1].parse::<f32>().unwrap_or(1.0);
                pa.shader_speed = clamp_shader_speed(raw);
                pa.supplied_flags.push("--speed".to_string());
                i += 2;
            }
            "--volume" if i + 1 < args.len() => {
                pa.volume = args[i + 1].parse::<i32>().unwrap_or(50).clamp(0, 100);
                pa.supplied_flags.push("--volume".to_string());
                i += 2;
            }
            "--duration" if i + 1 < args.len() => {
                pa.duration_sec = args[i + 1].parse::<i32>().unwrap_or(0);
                pa.supplied_flags.push("--duration".to_string());
                i += 2;
            }
            "--socket" if i + 1 < args.len() => {
                pa.socket_path = args[i + 1].clone();
                i += 2;
            }
            "--muted" => {
                pa.muted = true;
                pa.supplied_flags.push("--muted".to_string());
                i += 1;
            }
            "--unmuted" => {
                pa.muted = false;
                pa.supplied_flags.push("--unmuted".to_string());
                i += 1;
            }
            "--no-pause-fullscreen" => {
                pa.pause_fs = false;
                pa.supplied_flags.push("--no-pause-fullscreen".to_string());
                i += 1;
            }
            "--no-pause-battery" => {
                pa.pause_bat = false;
                pa.supplied_flags.push("--no-pause-battery".to_string());
                i += 1;
            }
            "--daemon" => {
                pa.daemon = true;
                i += 1;
            }
            "--help" | "-h" => return CliCmd::Help,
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
        if try_parse_fx_flag(args, &mut i, &mut sa.fx, false) {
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
            "--help" | "-h" => return CliCmd::Help,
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
        fx: FxFlagSet::default(),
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
        if try_parse_fx_flag(args, &mut i, &mut fa.fx, false) {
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
            "--help" | "-h" => return CliCmd::Help,
            other => return CliCmd::Error(format!("unknown flag for {cmd}: {other}")),
        }
    }
    CliCmd::FxIpc(fa)
}

fn is_bare_play_target(first: &str) -> bool {
    let low = ascii_lower(first);
    classify_file_ext(first).is_some()
        || low.ends_with(".bp-scene.json")
        || low.ends_with("scene.json")
}

// Reject malformed values before any handler can start a daemon or write a file.
fn validate_arguments(args: &[String]) -> Result<(), String> {
    let cmd = args[0].as_str();
    let is_play = cmd == "play" || is_bare_play_target(cmd);
    for (i, arg) in args.iter().enumerate() {
        if arg.trim().is_empty() || arg.chars().any(char::is_control) {
            return Err("empty or invalid argument".into());
        }
        let flag = arg.as_str();
        if !flag.starts_with("--")
            || matches!(
                flag,
                "--help"
                    | "--version"
                    | "--foreground"
                    | "--no-restore"
                    | "--shader-only"
                    | "--force"
                    | "--filters-open"
                    | "--json"
                    | "--policy"
                    | "--verify"
                    | "--wallhaven"
                    | "--all"
                    | "--muted"
                    | "--unmuted"
                    | "--no-pause-fullscreen"
                    | "--no-pause-battery"
                    | "--daemon"
                    | "--cpu"
                    | "--decode-tex"
            )
        {
            continue;
        }
        let Some(value) = args.get(i + 1).filter(|v| !v.starts_with("--")) else {
            return Err(format!("{flag} requires a value"));
        };
        let lower = ascii_lower(value.trim());
        let valid = match flag {
            "--duration" => value.parse::<i32>().is_ok_and(|n| n >= 0),
            "--fps" | "--volume" => value.parse::<i32>().is_ok(),
            "--monitor" => lower == "all" || value.parse::<i32>().is_ok_and(|n| n >= -1),
            "--page" => value.parse::<u16>().is_ok_and(|v| v > 0),
            "--limit" => value.parse::<usize>().is_ok_and(|v| v > 0),
            "--frames" | "--width" | "--height" => value
                .parse::<u32>()
                .is_ok_and(|n| n > 0 && (cmd != "smoke-render" || n <= 16384)),
            "--scale" if !matches!(cmd, "gui" | "--headless-render") => {
                matches!(lower.as_str(), "fill" | "fit" | "stretch")
            }
            "--speed" | "--render-scale" if is_play => value.parse::<f32>().is_ok(),
            "--scale" | "--time" | "--speed" | "--render-scale" => {
                value.parse::<f32>().is_ok_and(f32::is_finite)
            }
            "--fx" => {
                FxMode::from_label(value) != FxMode::None
                    || matches!(
                        lower.as_str(),
                        "none" | "crt" | "chromatic" | "grain" | "bloom" | "glitch" | "split"
                    )
            }
            "--fx-palette" => {
                FxPalette::from_label(value) != FxPalette::Original
                    || lower == "original"
                    || value.parse::<u8>().is_ok_and(|v| v <= 6)
            }
            _ => true,
        };
        if !valid {
            return Err(format!("invalid value for {flag}"));
        }
    }
    let positional = match cmd {
        "apply" | "play" | "import" | "inspect" | "scan" => 1,
        "smoke-render" | "unpack" => 2,
        _ => 0,
    };
    if args
        .iter()
        .skip(1)
        .take(positional)
        .any(|s| s.starts_with("--"))
    {
        return Err(format!("expected path or target for {cmd}"));
    }
    match cmd {
        "doctor" | "shaders" | "monitors" | "version" | "--version" | "-v" | "help" | "-h"
        | "--help"
            if args.len() != 1 =>
        {
            Err(format!("unexpected arguments for {cmd}"))
        }
        "inspect" | "scan" if args.len() > 2 => Err(format!("unexpected arguments for {cmd}")),
        "unpack" if args.len() > 4 || args.get(3).is_some_and(|s| s != "--decode-tex") => {
            Err("invalid unpack options".into())
        }
        _ => Ok(()),
    }
}

/// Parse user command-line arguments (`args` excludes argv[0]).
pub fn parse_cli(args: &[String]) -> CliCmd {
    if args.is_empty() {
        return CliCmd::Gui(GuiArgs::default());
    }
    if args.len() == 2 && matches!(args[1].as_str(), "--help" | "-h") {
        match args[0].as_str() {
            "submit-video" => return CliCmd::Usage(SUBMIT_USAGE),
            "import-video" => return CliCmd::Usage(IMPORT_USAGE),
            "shader-qa" => return CliCmd::Usage(SHADER_USAGE),
            "fx-qa" => return CliCmd::Usage(FX_QA_USAGE),
            "depth-model" => return CliCmd::Usage(DEPTH_MODEL_USAGE),
            "gui" | "daemon" | "next" | "stop" | "status" | "metrics" | "pause" | "autostart"
            | "scan" | "catalog" | "cache" | "import" | "inspect" | "unpack" | "play"
            | "smoke-render" | "set" | "apply" | "update-params" | "doctor" | "shaders"
            | "monitors" => return CliCmd::Help,
            _ => {}
        }
    }
    if let Err(e) = validate_arguments(args) {
        return CliCmd::Error(e);
    }
    let first = &args[0];
    if is_bare_play_target(first) {
        return parse_play_args(args, 0);
    }
    match first.as_str() {
        "gui" if args.len() == 3 && args[1] == "--selftest-resize" => {
            CliCmd::Resize(args[2].clone())
        }
        "submit-video" => parse_video(args, true),
        "import-video" => parse_video(args, false),
        "shader-qa" => parse_shader_qa(args),
        "fx-qa" => parse_fx_qa(args),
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
        "depth-model" => parse_depth_model_args(args, 1),
        "import" => parse_import_args(args, 1),
        "inspect" => match args.get(1) {
            Some(path) => CliCmd::Inspect { path: path.clone() },
            None => CliCmd::Error("usage: rastra inspect <path>".to_string()),
        },
        "unpack" => {
            if args.len() < 3 {
                CliCmd::Error(
                    "usage: rastra unpack <file.pkg> <out_dir> [--decode-tex]".to_string(),
                )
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
