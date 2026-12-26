//! `G-FX-Live` pixel-diff gate (`ADR-0010 §3`):
//! Proves that zero-readback two-pass Studio preview (`Presenter::render_preview_ex`)
//! visibly transforms BOTH a compiled WGSL Shader source (`blueprint_iso_grid`) AND an RGBA Image
//! source across `Clean` vs `Ascii`, `GaussianBlur`, `MatrixRain`, `Bloom`, and `Vhs`,
//! with zero all-black/NaN/uniform outputs.

use std::fs;
use std::path::PathBuf;

use bp_core::effects::{FxConfig, FxMode, generate_fx_shader_for_os, pack_fx_params};
use bp_core::shader::{compile_library_shader_for_os, pack_shader_params, shader_source_for_os};
use bp_ui::theme::ThemeId;
use bp_ui::{GuiState, GuiView, Presenter, PreviewRequest, UiContext};

const W: u32 = 640;
const H: u32 = 360;

fn mean_abs_diff(a: &[u8], b: &[u8]) -> f32 {
    assert_eq!(a.len(), b.len());
    let mut sum = 0u64;
    let mut n = 0u64;
    for i in 0..(a.len() / 4) {
        let base = i * 4;
        for c in 0..3 {
            sum += (a[base + c] as i32 - b[base + c] as i32).unsigned_abs() as u64;
            n += 1;
        }
    }
    sum as f32 / n.max(1) as f32
}

fn image_stats(rgba: &[u8]) -> (f32, f32) {
    let mut sum = 0.0f64;
    let mut sum_sq = 0.0f64;
    let pixels = rgba.len() / 4;
    let count = pixels.max(1) as f64;
    for i in 0..pixels {
        let base = i * 4;
        assert_eq!(rgba[base + 3], 255, "preview alpha must be opaque");
        let l = (0.2126 * rgba[base] as f64
            + 0.7152 * rgba[base + 1] as f64
            + 0.0722 * rgba[base + 2] as f64)
            / 255.0;
        sum += l;
        sum_sq += l * l;
    }
    let mean = sum / count;
    let var = (sum_sq / count - mean * mean).max(0.0);
    (mean as f32, var.sqrt() as f32)
}

fn build_rich_test_image(w: u32, h: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            let checker = (((x / 16) + (y / 16)) & 1) as f32;
            let stripe = ((x as f32 * 0.25).sin() * 0.5 + 0.5) * 0.45;
            let spot_dx = fx - 0.55;
            let spot_dy = fy - 0.42;
            let spot = (1.0 - ((spot_dx * spot_dx + spot_dy * spot_dy).sqrt() * 4.5)).clamp(0.0, 1.0);
            let r = ((0.18 + 0.62 * fx + 0.55 * spot + 0.20 * checker).clamp(0.0, 1.0) * 255.0) as u8;
            let g = ((0.14 + 0.50 * fy + 0.45 * spot + 0.18 * stripe).clamp(0.0, 1.0) * 255.0) as u8;
            let b = ((0.24 + 0.52 * (1.0 - fx) + 0.35 * spot + 0.18 * (1.0 - checker)).clamp(0.0, 1.0)
                * 255.0) as u8;
            let o = ((y * w + x) * 4) as usize;
            rgba[o] = r;
            rgba[o + 1] = g;
            rgba[o + 2] = b;
            rgba[o + 3] = 255;
        }
    }
    rgba
}

fn render_studio_canvas_rgba(
    ui: &mut UiContext,
    pres: &mut Presenter,
    tmp_png: &PathBuf,
) -> Vec<u8> {
    let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
    state.viewport_w = W as f32;
    state.viewport_h = H as f32;
    state.hero_image_id = 1;
    let (frame, _) = ui.build_frame(&state, 1.0 / 60.0);
    pres.render_headless_png(&frame, W, H, 1.0, tmp_png)
        .expect("render headless PNG");
    let img = image::open(tmp_png).expect("decode PNG").to_rgba8();
    assert_eq!(img.dimensions(), (W, H));
    img.into_raw()
}

#[test]
fn g_fx_live_transforms_shader_and_image_sources_across_all_gate_modes() {
    if !bp_ui::has_native_presenter() {
        return;
    }

    let is_windows = cfg!(target_os = "windows");
    let os_tag = if is_windows { "windows" } else { "macos" };
    let fx_src = generate_fx_shader_for_os(is_windows);
    let aurora =
        compile_library_shader_for_os("blueprint_iso_grid", os_tag, 1.0).expect("compile shader");
    let aurora_src = shader_source_for_os(os_tag, &aurora);
    let aurora_params = pack_shader_params(1.0, 1.0, 1.0, 0.0);

    let tmp_dir = std::env::temp_dir().join(format!("rastra-g-fx-live-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("create tmp dir");
    let png_path = tmp_dir.join("frame.png");

    let mut ui = UiContext::init(W as f32, H as f32).expect("clay init");
    let mut pres = Presenter::new_headless(W, H, 1.0).expect("headless presenter");

    let gate_modes = [
        ("ascii", FxMode::Ascii, 6.0f32),
        ("gaussian_blur", FxMode::GaussianBlur, 1.0f32),
        ("matrix_rain", FxMode::MatrixRain, 8.0f32),
        ("bloom", FxMode::Bloom, 2.0f32),
        ("vhs", FxMode::Vhs, 2.5f32),
    ];

    // 1. Shader source (blueprint_iso_grid) -> Clean vs each gate FX
    let clean_luma = pres
        .render_preview_ex(&PreviewRequest {
            shader_src: Some(aurora_src),
            shader_params: &aurora_params,
            source_image_id: 0,
            fx_src: None,
            fx_params: &[],
            width: W,
            height: H,
            time_sec: 2.5,
        })
        .expect("shader clean preview");
    assert!(clean_luma.is_finite() && clean_luma > 0.01 && clean_luma < 0.99);
    let shader_clean = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
    let (sc_mean, sc_std) = image_stats(&shader_clean);
    assert!(sc_mean > 0.02 && sc_std > 0.01, "shader clean flat/black: mean={sc_mean} std={sc_std}");

    let mut shader_outputs: Vec<(&str, Vec<u8>)> = Vec::new();
    for &(name, mode, min_mae) in &gate_modes {
        let cfg = FxConfig {
            mode,
            scale: 1.0,
            density: 48.0,
            ..FxConfig::default()
        };
        let fxp = pack_fx_params(&cfg);
        assert_eq!(fxp.len(), 256);
        let luma = pres
            .render_preview_ex(&PreviewRequest {
                shader_src: Some(aurora_src),
                shader_params: &aurora_params,
                source_image_id: 0,
                fx_src: Some(&fx_src),
                fx_params: &fxp,
                width: W,
                height: H,
                time_sec: 2.5,
            })
            .unwrap_or_else(|rc| panic!("shader+{name} preview failed: {rc}"));
        assert!(luma.is_finite() && (0.0..=1.0).contains(&luma));
        let pixels = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        let (mean, std) = image_stats(&pixels);
        assert!(mean > 0.015 && std > 0.008, "shader+{name} black/flat: mean={mean} std={std}");
        let mae = mean_abs_diff(&shader_clean, &pixels);
        assert!(
            mae >= min_mae,
            "shader+{name} diff vs clean too small: MAE={mae:.2} < {min_mae}"
        );
        shader_outputs.push((name, pixels));
    }
    for i in 0..shader_outputs.len() {
        for j in (i + 1)..shader_outputs.len() {
            let pair_mae = mean_abs_diff(&shader_outputs[i].1, &shader_outputs[j].1);
            assert!(
                pair_mae > 1.5,
                "shader FX {} vs {} look identical: MAE={pair_mae:.2}",
                shader_outputs[i].0,
                shader_outputs[j].0
            );
        }
    }

    // 2. Uploaded RGBA Image source (slot 1) -> Clean vs each gate FX
    let test_img = build_rich_test_image(W, H);
    pres.upload_image(1, &test_img, W, H)
        .expect("upload test image to slot 1");
    let img_clean_luma = pres
        .render_preview_ex(&PreviewRequest {
            shader_src: None,
            shader_params: &[],
            source_image_id: 1,
            fx_src: None,
            fx_params: &[],
            width: W,
            height: H,
            time_sec: 2.5,
        })
        .expect("image clean preview");
    assert!(img_clean_luma.is_finite() && img_clean_luma > 0.05);
    let img_clean = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
    let (ic_mean, ic_std) = image_stats(&img_clean);
    assert!(ic_mean > 0.05 && ic_std > 0.02, "image clean flat/black: mean={ic_mean} std={ic_std}");

    let mut image_outputs: Vec<(&str, Vec<u8>)> = Vec::new();
    for &(name, mode, min_mae) in &gate_modes {
        let cfg = FxConfig {
            mode,
            scale: 1.0,
            density: 48.0,
            ..FxConfig::default()
        };
        let fxp = pack_fx_params(&cfg);
        let luma = pres
            .render_preview_ex(&PreviewRequest {
                shader_src: None,
                shader_params: &[],
                source_image_id: 1,
                fx_src: Some(&fx_src),
                fx_params: &fxp,
                width: W,
                height: H,
                time_sec: 2.5,
            })
            .unwrap_or_else(|rc| panic!("image+{name} preview failed: {rc}"));
        assert!(luma.is_finite() && (0.0..=1.0).contains(&luma));
        let pixels = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        let (mean, std) = image_stats(&pixels);
        assert!(mean > 0.015 && std > 0.008, "image+{name} black/flat: mean={mean} std={std}");
        let mae = mean_abs_diff(&img_clean, &pixels);
        assert!(
            mae >= min_mae,
            "image+{name} diff vs clean too small: MAE={mae:.2} < {min_mae}"
        );
        image_outputs.push((name, pixels));
    }
    for i in 0..image_outputs.len() {
        for j in (i + 1)..image_outputs.len() {
            let pair_mae = mean_abs_diff(&image_outputs[i].1, &image_outputs[j].1);
            assert!(
                pair_mae > 1.5,
                "image FX {} vs {} look identical: MAE={pair_mae:.2}",
                image_outputs[i].0,
                image_outputs[j].0
            );
        }
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}
