#[cfg(bp_ui_has_presenter)]
use std::path::PathBuf;
#[cfg(bp_ui_has_presenter)]
use bp_ui::{
    artwork, theme::sample_bottom_left_luma, DepthModelUiState, FilterTab, FxCategory, FxMode,
    GuiState, GuiView, LiveFxId, ThemeId, UiContext, WallhavenTopic,
};

#[cfg(bp_ui_has_presenter)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let mut out_dir = PathBuf::from("target/ui-renders");
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--out-dir" && i + 1 < args.len() {
            out_dir = PathBuf::from(&args[i + 1]);
            i += 2;
        } else {
            i += 1;
        }
    }
    std::fs::create_dir_all(&out_dir)?;

    let (w_pt, h_pt, scale) = (1280u32, 760u32, 2.0f32);
    let (w_px, h_px) = ((w_pt as f32 * scale) as u32, (h_pt as f32 * scale) as u32);
    let mut ui = UiContext::init(w_pt as f32, h_pt as f32)
        .map_err(|e| format!("clay init failed: {e}"))?;
    let (arena_used, arena_cap) = (ui.arena_used(), ui.arena_capacity());
    let mut pres = bp_ui::Presenter::new_headless(w_px, h_px, scale)
        .map_err(|e| format!("presenter init failed: {e}"))?;

    // Synthesize zero-copyright architectural backdrops & 480x270 Library thumbnails.
    let concrete = artwork::synth_twilight_concrete(1280, 760);
    let silk = artwork::synth_limestone_silk(1280, 760);
    let bp_wave = artwork::synth_blueprint_wave(1280, 760);
    pres.upload_image(1, &concrete, 1280, 760).map_err(|e| format!("upload 1: {e}"))?;
    pres.upload_image(2, &silk, 1280, 760).map_err(|e| format!("upload 2: {e}"))?;
    pres.upload_image(3, &bp_wave, 1280, 760).map_err(|e| format!("upload 3: {e}"))?;

    let mut tile_ids = Vec::new();
    for t in 0..8usize {
        let tile = artwork::synth_library_tile(t, 480, 270);
        let id = 10 + t as u32;
        pres.upload_image(id, &tile, 480, 270).map_err(|e| format!("upload tile {id}: {e}"))?;
        tile_ids.push(id);
    }

    println!("clay_arena={arena_used}/{arena_cap} bytes (<= 384 KiB)");

    // 1. Studio Twilight (01-studio-twilight.jpg)
    let mut s1 = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
    s1.hero_image_id = 1;
    s1.bottom_left_luma = sample_bottom_left_luma(&concrete, 1280, 760);
    s1.fx_mode = FxMode::Ascii;
    s1.fx_scale = 0.75;
    s1.fx_density = 64.0;
    s1.fx_speed = 1.0;
    s1.fx_grain = 16.0;
    render_one(&mut ui, &mut pres, &s1, w_px, h_px, scale, out_dir.join("studio-twilight.png"))?;

    // 2. Studio Limestone (03-studio-limestone.jpg)
    let mut s2 = GuiState::new(GuiView::Studio, ThemeId::LimestoneBraun, true);
    s2.hero_image_id = 2;
    s2.bottom_left_luma = sample_bottom_left_luma(&silk, 1280, 760);
    s2.fx_mode = FxMode::Halftone;
    s2.fx_scale = 0.75;
    s2.fx_density = 48.0;
    s2.fx_speed = 1.0;
    s2.fx_grain = 12.0;
    s2.items[0].title = "SAND WAVE".into();
    s2.items[1].title = "AURORA".into();
    s2.items[1].kind = bp_ui::state::ItemKind::Shader;
    s2.items[2].title = "MIST FIELD".into();
    render_one(&mut ui, &mut pres, &s2, w_px, h_px, scale, out_dir.join("studio-limestone.png"))?;

    // 3. Library Celadon (02-library-celadon.jpg)
    let mut s3 = GuiState::new(GuiView::Library, ThemeId::CeladonSage, true);
    for (idx, it) in s3.items.iter_mut().enumerate() {
        it.thumb_image_id = tile_ids[idx % tile_ids.len()];
        it.sharp_alpha = 1.0;
    }
    s3.items[1].height_ratio = 0.86;
    s3.items[5].height_ratio = 0.88;
    s3.items[2].title = "SILK FRAGMENTS (PIECE 04 ARCHIVE STUDY)".into();
    s3.items[2].thumb_image_id = 0; // showcase word-safe ellipsis on placeholder tile
    s3.selected_idx = 1; // selected card gets 1px accent frame + ticks only
    s3.selected_asset_id = s3.items.get(1).map(|i| i.id);
    s3.hovered_idx = Some(5); // ONLY hovered card renders [ ▶ APPLY | FX ] badge
    s3.hovered_asset_id = s3.items.get(5).map(|i| i.id);
    s3.sync_layout();
    render_one(&mut ui, &mut pres, &s3, w_px, h_px, scale, out_dir.join("library-celadon.png"))?;

    // 4. Displays Blueprint (04-displays-blueprint.jpg)
    let mut s4 = GuiState::new(GuiView::Displays, ThemeId::BlueprintFog, true);
    s4.hero_image_id = 3;
    s4.render_scale = 0.75;
    render_one(&mut ui, &mut pres, &s4, w_px, h_px, scale, out_dir.join("displays-blueprint.png"))?;

    // 5. Bonus proof frame: Studio Twilight with A/B Split Wipe + Drag-and-Drop overlay
    let mut s5 = s1.clone();
    s5.split_enabled = true;
    s5.split_pos = 0.50;
    s5.motion.split_pos.set_target(0.50, true);
    s5.set_drag_over(true);
    render_one(&mut ui, &mut pres, &s5, w_px, h_px, scale, out_dir.join("studio-split-drop.png"))?;

    // 6. v2.1 Proof: Studio Twilight LIVE tab + Tier 2 AI 2.5D Depth + dismissible toast
    let mut s6 = s1.clone();
    s6.set_fx_category(FxCategory::Live);
    s6.select_live_fx(LiveFxId::Living);
    s6.depth_model_state = DepthModelUiState::Ready;
    s6.depth_ai_enabled = true;
    s6.set_status("APPLIED LIVING PHOTO · 60 FPS".to_string());
    render_one(&mut ui, &mut pres, &s6, w_px, h_px, scale, out_dir.join("v21-studio-live.png"))?;

    // 7. v2.1 Proof: Library Wallhaven tab + Topic Strip + Filter Popover + API Key + Pagination Pill + Search Loupe
    let mut s7 = GuiState::new(GuiView::Library, ThemeId::TwilightSlate, true);
    for (idx, it) in s7.items.iter_mut().enumerate() {
        it.thumb_image_id = tile_ids[idx % tile_ids.len()];
        it.sharp_alpha = 1.0;
        it.source = bp_ui::state::ItemSource::Wallhaven;
        it.category = Some("general".into());
    }
    s7.set_filter(FilterTab::Wallhaven);
    s7.set_wallhaven_topic(WallhavenTopic::Cyberpunk);
    s7.filters_open = true;
    s7.wh_api_key_input = "demo-api-key-1234".into();
    s7.wallhaven_page = 2;
    s7.wallhaven_last_page = 100;
    s7.wallhaven_total = 2400;
    s7.wallhaven_loading_more = true;
    s7.sync_layout();
    render_one(&mut ui, &mut pres, &s7, w_px, h_px, scale, out_dir.join("v21-library-wallhaven.png"))?;

    println!("gpu_bytes_total={}", pres.gpu_bytes());
    Ok(())
}

#[cfg(bp_ui_has_presenter)]
fn render_one(
    ui: &mut UiContext,
    pres: &mut bp_ui::Presenter,
    state: &GuiState,
    w_px: u32,
    h_px: u32,
    scale: f32,
    path: PathBuf,
) -> Result<(), Box<dyn std::error::Error>> {
    let (frame, _hits) = ui.build_frame(state, 1.0 / 60.0);
    pres.render_headless_png(&frame, w_px, h_px, scale, &path)
        .map_err(|e| format!("render {} failed: {e}", path.display()))?;
    let bytes = std::fs::metadata(&path)?.len();
    println!("rendered {} ({bytes} bytes, cmds={}, text={})", path.display(), frame.cmd_count(), frame.text_len());
    Ok(())
}

#[cfg(not(bp_ui_has_presenter))]
fn main() {
    eprintln!("bp-ui-render built without native GPU presenter");
    std::process::exit(1);
}
