//! `G-FX-Live` pixel-diff gate (`ADR-0010 §3`):
//! Proves that zero-readback two-pass Studio preview (`Presenter::render_preview_ex`)
//! visibly transforms BOTH a compiled WGSL Shader source (`blueprint_iso_grid`) AND an RGBA Image
//! source across `Clean` vs `Ascii`, `GaussianBlur`, `MatrixRain`, `Bloom`, and `Vhs`,
//! with zero all-black/NaN/uniform outputs.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use bp_core::depth_engine::{DEPTH_MAP_H, DEPTH_MAP_W, compute_depth_map_r8};
use bp_core::effects::{
    FxConfig, FxConfigV2, FxMode, generate_fx_shader_for_mode, generate_fx_shader_for_os,
    generate_fx_shader_for_os_with_depth, pack_fx_params, pack_fx_params_v2,
};
use bp_core::shader::{
    compile_library_shader, compile_library_shader_for_os, pack_shader_params, shader_source_for_os,
};
use bp_ui::theme::ThemeId;
use bp_ui::{GuiState, GuiView, Presenter, PreviewRequest, UiContext};

const W: u32 = 640;
const H: u32 = 360;
/// `UiContext::init` owns a process-global exclusive Clay arena; serialize tests in this binary.
static CLAY_LOCK: Mutex<()> = Mutex::new(());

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
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    assert!(
        bp_ui::has_native_presenter(),
        "native GPU presenter must be available on macOS/Windows"
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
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

    let _clay_guard = CLAY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

fn build_bright_yellow_test_image(w: u32, h: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            let wave = ((fx * 18.0).sin() * (fy * 12.0).cos()) * 0.08;
            let r = ((0.95 + wave).clamp(0.75, 1.0) * 255.0) as u8;
            let g = ((0.88 + wave).clamp(0.68, 0.98) * 255.0) as u8;
            let b = ((0.12 + 0.04 * fx).clamp(0.05, 0.22) * 255.0) as u8;
            let o = ((y * w + x) * 4) as usize;
            rgba[o] = r;
            rgba[o + 1] = g;
            rgba[o + 2] = b;
            rgba[o + 3] = 255;
        }
    }
    rgba
}

fn center_canvas_channel_means(rgba: &[u8], w: u32, h: u32) -> (f32, f32, f32) {
    // Sample open center Studio canvas away from top blade, left Swiss index, and right FX slab.
    let x0 = (w as f32 * 0.28) as u32;
    let x1 = (w as f32 * 0.66) as u32;
    let y0 = (h as f32 * 0.22) as u32;
    let y1 = (h as f32 * 0.80) as u32;
    let mut r_sum = 0.0f64;
    let mut g_sum = 0.0f64;
    let mut b_sum = 0.0f64;
    let mut n = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let o = ((y * w + x) * 4) as usize;
            assert_eq!(rgba[o + 3], 255, "center canvas alpha must be opaque");
            r_sum += rgba[o] as f64 / 255.0;
            g_sum += rgba[o + 1] as f64 / 255.0;
            b_sum += rgba[o + 2] as f64 / 255.0;
            n += 1;
        }
    }
    let denom = n.max(1) as f64;
    ((r_sum / denom) as f32, (g_sum / denom) as f32, (b_sum / denom) as f32)
}

#[test]
fn g_fx_live_v21_adaptive_matrix_living_photo_and_tier2_depth() {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    assert!(
        bp_ui::has_native_presenter(),
        "native GPU presenter must be available on macOS/Windows"
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    if !bp_ui::has_native_presenter() {
        return;
    }

    let is_windows = cfg!(target_os = "windows");
    let fx_src = generate_fx_shader_for_os(is_windows);
    let fx_depth_src = generate_fx_shader_for_os_with_depth(is_windows);

    let tmp_dir =
        std::env::temp_dir().join(format!("rastra-g-fx-live-v21-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("create tmp dir");
    let png_path = tmp_dir.join("frame_v21.png");

    let _clay_guard = CLAY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ui = UiContext::init(W as f32, H as f32).expect("clay init");
    let mut pres = Presenter::new_headless(W, H, 1.0).expect("headless presenter");

    // 1. Adaptive Matrix Rain on a bright yellow test image: MUST preserve warm source hues
    //    (mean_R > mean_B and mean_R > 0.35), never collapsing to monochrome neon green!
    let yellow_img = build_bright_yellow_test_image(W, H);
    pres.upload_image(1, &yellow_img, W, H)
        .expect("upload bright yellow test image");
    let mut matrix_v2 = FxConfigV2::from(&FxConfig {
        mode: FxMode::MatrixRain,
        scale: 1.0,
        density: 48.0,
        ..FxConfig::default()
    });
    matrix_v2.matrix_rain = true;
    matrix_v2.speed = 1.0;
    let matrix_params = pack_fx_params_v2(&matrix_v2);
    let matrix_luma = pres
        .render_preview_ex(&PreviewRequest {
            shader_src: None,
            shader_params: &[],
            source_image_id: 1,
            fx_src: Some(&fx_src),
            fx_params: &matrix_params,
            width: W,
            height: H,
            time_sec: 1.8,
        })
        .expect("adaptive matrix preview");
    assert!(matrix_luma.is_finite() && matrix_luma > 0.15);
    let matrix_rgba = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
    let (mean_r, _mean_g, mean_b) = center_canvas_channel_means(&matrix_rgba, W, H);
    assert!(
        mean_r > mean_b && mean_r > 0.35,
        "Adaptive Matrix on bright yellow image must preserve warm yellow/red hue: mean_R={mean_r:.3}, mean_B={mean_b:.3}"
    );

    // 2. Living-Photo Tier-1 FX (LivingScene, WaterFlow, Sunbeams, Breeze, Particles, Twinkle):
    //    produce distinct non-black animated frames at t = 0.2s vs t = 2.4s.
    let rich_img = build_rich_test_image(W, H);
    pres.upload_image(1, &rich_img, W, H)
        .expect("upload rich test image");

    for (name, mode) in [
        ("living_scene", FxMode::LivingScene),
        ("water_flow", FxMode::WaterFlow),
        ("sunbeams", FxMode::Sunbeams),
        ("breeze", FxMode::Breeze),
        ("particles", FxMode::Particles),
        ("twinkle", FxMode::Twinkle),
    ] {
        let mut v2 = FxConfigV2::from(&FxConfig {
            mode,
            scale: 1.0,
            density: 64.0,
            ..FxConfig::default()
        });
        v2.speed = 1.4;
        let fxp = pack_fx_params_v2(&v2);

        pres.render_preview_ex(&PreviewRequest {
            shader_src: None,
            shader_params: &[],
            source_image_id: 1,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 0.2,
        })
        .unwrap_or_else(|rc| panic!("{name} t=0.2 failed: {rc}"));
        let frame_a = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        let (mean_a, std_a) = image_stats(&frame_a);
        assert!(
            mean_a > 0.04 && std_a > 0.015,
            "{name} t=0.2 black/flat: mean={mean_a:.3} std={std_a:.3}"
        );

        pres.render_preview_ex(&PreviewRequest {
            shader_src: None,
            shader_params: &[],
            source_image_id: 1,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 2.4,
        })
        .unwrap_or_else(|rc| panic!("{name} t=2.4 failed: {rc}"));
        let frame_b = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        let (mean_b_luma, std_b) = image_stats(&frame_b);
        assert!(
            mean_b_luma > 0.04 && std_b > 0.015,
            "{name} t=2.4 black/flat: mean={mean_b_luma:.3} std={std_b:.3}"
        );

        let diff = mean_abs_diff(&frame_a, &frame_b);
        let changed_px = frame_a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(frame_b.as_chunks::<4>().0.iter())
            .filter(|(pa, pb)| pa[0] != pb[0] || pa[1] != pb[1] || pa[2] != pb[2])
            .count();
        assert!(
            diff >= 0.03 && changed_px >= 200,
            "{name} frames at t=0.2s vs t=2.4s are not visibly animated: MAE={diff:.3}, changed_px={changed_px}"
        );
    }

    // 3. Tier-2 AI 2.5D Depth Engine: upload_depth_r8 + render_preview_ex with depth shader
    //    (`texture(1)` / `t1`, `depth_mode = 1.0`).
    let depth_r8 = compute_depth_map_r8(&rich_img, W, H).expect("compute 512x288 R8 depth map");
    assert_eq!(depth_r8.len(), (DEPTH_MAP_W * DEPTH_MAP_H) as usize);
    pres.upload_depth_r8(Some(&depth_r8), DEPTH_MAP_W, DEPTH_MAP_H)
        .expect("upload_depth_r8 succeeds");

    let mut depth_v2 = FxConfigV2::from(&FxConfig {
        mode: FxMode::LivingScene,
        scale: 1.0,
        density: 64.0,
        ..FxConfig::default()
    });
    depth_v2.speed = 1.4;
    depth_v2.depth_mode = 1.0;
    depth_v2.living_depth_strength = 0.90;
    let depth_params = pack_fx_params_v2(&depth_v2);

    let dl0 = pres
        .render_preview_ex(&PreviewRequest {
            shader_src: None,
            shader_params: &[],
            source_image_id: 1,
            fx_src: Some(&fx_depth_src),
            fx_params: &depth_params,
            width: W,
            height: H,
            time_sec: 0.2,
        })
        .expect("Tier-2 depth preview t=0.2");
    assert!(dl0.is_finite() && dl0 > 0.05);
    let depth_frame_a = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);

    let dl1 = pres
        .render_preview_ex(&PreviewRequest {
            shader_src: None,
            shader_params: &[],
            source_image_id: 1,
            fx_src: Some(&fx_depth_src),
            fx_params: &depth_params,
            width: W,
            height: H,
            time_sec: 2.4,
        })
        .expect("Tier-2 depth preview t=2.4");
    assert!(dl1.is_finite() && dl1 > 0.05);
    let depth_frame_b = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
    let (dm, ds) = image_stats(&depth_frame_b);
    assert!(dm > 0.04 && ds > 0.015, "Tier-2 depth frame black/flat: mean={dm:.3} std={ds:.3}");
    let depth_diff = mean_abs_diff(&depth_frame_a, &depth_frame_b);
    assert!(
        depth_diff > 0.35,
        "Tier-2 depth preview frames not animated: MAE={depth_diff:.3}"
    );

    // Clear depth texture back to 1x1 default fallback cleanly.
    pres.upload_depth_r8(None, 0, 0)
        .expect("clearing depth texture succeeds");

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn g_fx_live_v231_shader_with_static_modular_fx_animates_while_image_stays_static() {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    assert!(
        bp_ui::has_native_presenter(),
        "native GPU presenter must be available on macOS/Windows"
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    if !bp_ui::has_native_presenter() {
        return;
    }

    let is_windows = cfg!(target_os = "windows");
    let os_tag = if is_windows { "windows" } else { "macos" };
    let shader =
        compile_library_shader_for_os("aurora", os_tag, 1.0).expect("compile aurora shader");
    let shader_src = shader_source_for_os(os_tag, &shader);
    let speed = 1.45f32;
    let shader_params = pack_shader_params(speed, 1.0, 1.0, 0.0);

    let tmp_dir =
        std::env::temp_dir().join(format!("rastra-g-fx-live-v231-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("create tmp dir");
    let png_path = tmp_dir.join("frame_v231.png");

    let _clay_guard = CLAY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ui = UiContext::init(W as f32, H as f32).expect("clay init");
    let mut pres = Presenter::new_headless(W, H, 1.0).expect("headless presenter");

    let rich_img = build_rich_test_image(W, H);
    pres.upload_image(1, &rich_img, W, H)
        .expect("upload rich test image");

    for (name, mode) in [("lego", FxMode::Lego), ("oil_paint", FxMode::OilPaint)] {
        let fx_src = generate_fx_shader_for_mode(mode, is_windows, false);
        let mut static_fx_v2 = FxConfigV2::from(&FxConfig {
            mode,
            scale: 1.0,
            density: 56.0,
            ..FxConfig::default()
        });
        static_fx_v2.motion = 0.0;
        static_fx_v2.speed = speed;
        let fxp = pack_fx_params_v2(&static_fx_v2);

        // 1. Live WGSL shader + static modular FX (`motion == 0.0`) MUST animate smoothly over time
        //    controlled by `speed` (`SPEED` slider stays visible on shaders!).
        pres.render_preview_ex(&PreviewRequest {
            shader_src: Some(shader_src),
            shader_params: &shader_params,
            source_image_id: 0,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 0.2,
        })
        .unwrap_or_else(|rc| panic!("shader+{name} (motion=0) t=0.2 failed: {rc}"));
        let sh_a = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        let (mean_a, std_a) = image_stats(&sh_a);
        assert!(
            mean_a > 0.02 && std_a > 0.008,
            "shader+{name} t=0.2 black/flat: mean={mean_a:.3} std={std_a:.3}"
        );

        pres.render_preview_ex(&PreviewRequest {
            shader_src: Some(shader_src),
            shader_params: &shader_params,
            source_image_id: 0,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 2.6,
        })
        .unwrap_or_else(|rc| panic!("shader+{name} (motion=0) t=2.6 failed: {rc}"));
        let sh_b = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        let sh_diff = mean_abs_diff(&sh_a, &sh_b);
        let sh_changed_px = sh_a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(sh_b.as_chunks::<4>().0.iter())
            .filter(|(pa, pb)| pa[0] != pb[0] || pa[1] != pb[1] || pa[2] != pb[2])
            .count();
        assert!(
            sh_diff >= 0.40 && sh_changed_px >= 500,
            "shader+{name} with motion=0 must still animate via live shader time*speed: MAE={sh_diff:.3}, changed_px={sh_changed_px}"
        );

        // Verify `speed` actually changes the phase progression at the same `time_sec`.
        let slow_params = pack_shader_params(0.25, 1.0, 1.0, 0.0);
        let fast_params = pack_shader_params(2.50, 1.0, 1.0, 0.0);
        pres.render_preview_ex(&PreviewRequest {
            shader_src: Some(shader_src),
            shader_params: &slow_params,
            source_image_id: 0,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 2.6,
        })
        .unwrap_or_else(|rc| panic!("shader+{name} slow speed failed: {rc}"));
        let sh_slow = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        pres.render_preview_ex(&PreviewRequest {
            shader_src: Some(shader_src),
            shader_params: &fast_params,
            source_image_id: 0,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 2.6,
        })
        .unwrap_or_else(|rc| panic!("shader+{name} fast speed failed: {rc}"));
        let sh_fast = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        let speed_diff = mean_abs_diff(&sh_slow, &sh_fast);
        assert!(
            speed_diff >= 0.40,
            "shader+{name} must respond to speed slider (0.25 vs 2.50 at t=2.6): MAE={speed_diff:.3}"
        );

        // 2. Re-upload static image to slot 1 and verify static image + static modular FX (`motion == 0.0`)
        //    is bit-exact static across t=0.2s vs t=2.6s.
        pres.upload_image(1, &rich_img, W, H)
            .expect("re-upload rich test image");
        pres.render_preview_ex(&PreviewRequest {
            shader_src: None,
            shader_params: &[],
            source_image_id: 1,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 0.2,
        })
        .unwrap_or_else(|rc| panic!("image+{name} (motion=0) t=0.2 failed: {rc}"));
        let img_a = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);

        pres.render_preview_ex(&PreviewRequest {
            shader_src: None,
            shader_params: &[],
            source_image_id: 1,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 2.6,
        })
        .unwrap_or_else(|rc| panic!("image+{name} (motion=0) t=2.6 failed: {rc}"));
        let img_b = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        assert_eq!(
            img_a, img_b,
            "static image+{name} with motion=0 must remain bit-exact static across time"
        );
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}

const CORE_16_LIVE_SHADERS: [&str; 16] = [
    "alpine_mist",
    "aurora",
    "blueprint_flow",
    "celadon_dew",
    "cobalt_ripple",
    "glass_prism",
    "kinetic_grid",
    "limestone_silk_wave",
    "monolith_shaft",
    "nebula",
    "nordic_fjord",
    "obsidian_caustics",
    "solar_corona",
    "terracotta_dunes",
    "travertine_drift",
    "zen_ink",
];

#[test]
fn g_fx_live_v231_all_16_builtin_shaders_compile_animate_at_6h_and_survive_aspects() {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    assert!(
        bp_ui::has_native_presenter(),
        "native GPU presenter must be available on macOS/Windows"
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    if !bp_ui::has_native_presenter() {
        return;
    }

    let is_windows = cfg!(target_os = "windows");
    let os_tag = if is_windows { "windows" } else { "macos" };
    let shader_params = pack_shader_params(1.0, 1.0, 1.0, 0.0);

    let tmp_dir =
        std::env::temp_dir().join(format!("rastra-g-fx-live-16-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("create tmp dir");
    let png_path = tmp_dir.join("frame_16.png");

    let _clay_guard = CLAY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ui = UiContext::init(W as f32, H as f32).expect("clay init");
    let mut pres = Presenter::new_headless(W, H, 1.0).expect("headless presenter");

    for id in CORE_16_LIVE_SHADERS {
        let payload = compile_library_shader(id, 1.0)
            .unwrap_or_else(|e| panic!("failed MSL+HLSL compile for {id}: {e}"));
        assert!(payload.msl.contains("shader_fs"), "{id} missing MSL shader_fs");
        assert!(payload.hlsl.contains("shader_fs"), "{id} missing HLSL shader_fs");
        let src = shader_source_for_os(os_tag, &payload);

        let mut render_at = |w: u32, h: u32, t: f32| -> Vec<u8> {
            let luma = pres
                .render_preview_ex(&PreviewRequest {
                    shader_src: Some(src),
                    shader_params: &shader_params,
                    source_image_id: 0,
                    fx_src: None,
                    fx_params: &[],
                    width: w,
                    height: h,
                    time_sec: t,
                })
                .unwrap_or_else(|rc| panic!("{id} preview {w}x{h} t={t} failed: {rc}"));
            assert!(
                luma.is_finite() && luma > 0.005 && luma < 0.995,
                "{id} invalid luma={luma} at {w}x{h} t={t}"
            );
            let px = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
            let (mean, std) = image_stats(&px);
            assert!(
                mean > 0.015 && std > 0.006,
                "{id} black/flat at {w}x{h} t={t}: mean={mean:.4} std={std:.4}"
            );
            px
        };

        // 1. Standard 16:9 animation across t = 0.0 -> 2.5 -> 21600.0 -> 21602.5 (6 hours).
        let f_t0 = render_at(320, 180, 0.0);
        let f_t2 = render_at(320, 180, 2.5);
        let mae_early = mean_abs_diff(&f_t0, &f_t2);
        assert!(
            mae_early >= 0.05,
            "{id} did not animate visibly from t=0.0 to t=2.5: MAE={mae_early:.4}"
        );

        let f_6h = render_at(320, 180, 21600.0);
        let f_6h_next = render_at(320, 180, 21602.5);
        let mae_6h = mean_abs_diff(&f_6h, &f_6h_next);
        assert!(
            mae_6h >= 0.05,
            "{id} stalled at 6h (t=21600 -> 21602.5): MAE={mae_6h:.4}"
        );

        // 2. Smooth 60fps adjacent-frame step at 6 hours without float32 stutter/freeze.
        let f_6h_frame = render_at(320, 180, 21600.0 + (1.0 / 60.0));
        assert_ne!(
            f_6h, f_6h_frame,
            "{id} froze between adjacent 60fps frames at t=21600.0"
        );

        // 3. Portrait (9:16 = 1080x1920 aspect) and ultrawide (43:18 = 3440x1440 aspect).
        let _portrait = render_at(180, 320, 2.5);
        let _ultrawide = render_at(430, 180, 2.5);
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn g_fx_live_v231_modular_fx_suite_never_kills_live_shader_motion() {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    assert!(
        bp_ui::has_native_presenter(),
        "native GPU presenter must be available on macOS/Windows"
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    if !bp_ui::has_native_presenter() {
        return;
    }

    let is_windows = cfg!(target_os = "windows");
    let os_tag = if is_windows { "windows" } else { "macos" };
    let shader =
        compile_library_shader_for_os("cobalt_ripple", os_tag, 1.0).expect("compile cobalt_ripple");
    let shader_src = shader_source_for_os(os_tag, &shader);
    let params_normal = pack_shader_params(1.2, 1.0, 1.0, 0.0);
    let params_slow = pack_shader_params(0.35, 1.0, 1.0, 0.0);
    let params_fast = pack_shader_params(2.40, 1.0, 1.0, 0.0);

    let tmp_dir =
        std::env::temp_dir().join(format!("rastra-g-fx-live-mod7-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("create tmp dir");
    let png_path = tmp_dir.join("frame_mod7.png");

    let _clay_guard = CLAY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ui = UiContext::init(W as f32, H as f32).expect("clay init");
    let mut pres = Presenter::new_headless(W, H, 1.0).expect("headless presenter");

    // Static FX cases (`motion == 0.0`): pixel_art, engraving, halftone, crt, split.
    let static_cases: Vec<(&str, FxConfigV2)> = vec![
        ("pixel_art", {
            let mut v = FxConfigV2::from(&FxConfig {
                mode: FxMode::PixelArt,
                scale: 1.0,
                density: 48.0,
                ..FxConfig::default()
            });
            v.motion = 0.0;
            v
        }),
        ("engraving", {
            let mut v = FxConfigV2::from(&FxConfig {
                mode: FxMode::Engraving,
                scale: 1.0,
                density: 48.0,
                ..FxConfig::default()
            });
            v.motion = 0.0;
            v
        }),
        ("halftone", {
            let mut v = FxConfigV2::from(&FxConfig {
                mode: FxMode::Halftone,
                scale: 1.0,
                density: 48.0,
                ..FxConfig::default()
            });
            v.motion = 0.0;
            v
        }),
        ("crt", {
            let mut v = FxConfigV2::from(&FxConfig {
                crt: 0.65,
                ..FxConfig::default()
            });
            v.motion = 0.0;
            v
        }),
        ("split", {
            let mut v = FxConfigV2::from(&FxConfig {
                mode: FxMode::PixelArt,
                scale: 1.0,
                density: 48.0,
                split_enabled: true,
                split_pos: 0.5,
                ..FxConfig::default()
            });
            v.motion = 0.0;
            v
        }),
    ];

    for (label, cfg) in &static_cases {
        let fx_src = generate_fx_shader_for_mode(cfg.effective_mode(), is_windows, false);
        let fxp = pack_fx_params_v2(cfg);

        for (tag, t_a, t_b) in [("early", 0.2f32, 2.6f32), ("6h", 21600.0f32, 21602.4f32)] {
            pres.render_preview_ex(&PreviewRequest {
                shader_src: Some(shader_src),
                shader_params: &params_normal,
                source_image_id: 0,
                fx_src: Some(&fx_src),
                fx_params: &fxp,
                width: W,
                height: H,
                time_sec: t_a,
            })
            .unwrap_or_else(|rc| panic!("live+{label} ({tag}) t={t_a} failed: {rc}"));
            let frame_a = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
            let (mean_a, std_a) = image_stats(&frame_a);
            assert!(
                mean_a > 0.015 && std_a > 0.008,
                "live+{label} ({tag}) black/flat: mean={mean_a:.3} std={std_a:.3}"
            );

            pres.render_preview_ex(&PreviewRequest {
                shader_src: Some(shader_src),
                shader_params: &params_normal,
                source_image_id: 0,
                fx_src: Some(&fx_src),
                fx_params: &fxp,
                width: W,
                height: H,
                time_sec: t_b,
            })
            .unwrap_or_else(|rc| panic!("live+{label} ({tag}) t={t_b} failed: {rc}"));
            let frame_b = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
            let diff = mean_abs_diff(&frame_a, &frame_b);
            let changed = frame_a
                .as_chunks::<4>()
                .0
                .iter()
                .zip(frame_b.as_chunks::<4>().0.iter())
                .filter(|(a, b)| a[0] != b[0] || a[1] != b[1] || a[2] != b[2])
                .count();
            assert!(
                diff >= 0.20 && changed >= 200,
                "static FX `{label}` ({tag}) killed live shader motion: MAE={diff:.3}, changed_px={changed}"
            );
        }
    }

    // Animated modular FX (`motion == 0.65`): animated_ascii, flow_field.
    // Prove both time animation AND that the live shader's own speed visibly drives output at fixed FX time!
    for (label, mode) in [
        ("animated_ascii", FxMode::AnimatedAscii),
        ("flow_field", FxMode::FlowField),
    ] {
        let fx_src = generate_fx_shader_for_mode(mode, is_windows, false);
        let mut cfg = FxConfigV2::from(&FxConfig {
            mode,
            scale: 1.0,
            density: 48.0,
            ..FxConfig::default()
        });
        cfg.motion = 0.65;
        cfg.speed = 1.0;
        let fxp = pack_fx_params_v2(&cfg);

        // A. Animated across time (including 6h mark).
        pres.render_preview_ex(&PreviewRequest {
            shader_src: Some(shader_src),
            shader_params: &params_normal,
            source_image_id: 0,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 21600.0,
        })
        .unwrap_or_else(|rc| panic!("live+{label} t=21600 failed: {rc}"));
        let f6a = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        let (mean, std) = image_stats(&f6a);
        assert!(
            mean > 0.015 && std > 0.008,
            "live+{label} t=21600 black/flat: mean={mean:.3} std={std:.3}"
        );

        pres.render_preview_ex(&PreviewRequest {
            shader_src: Some(shader_src),
            shader_params: &params_normal,
            source_image_id: 0,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 21602.4,
        })
        .unwrap_or_else(|rc| panic!("live+{label} t=21602.4 failed: {rc}"));
        let f6b = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);
        let t_diff = mean_abs_diff(&f6a, &f6b);
        assert!(
            t_diff >= 0.20,
            "animated FX `{label}` stalled at 6h: MAE={t_diff:.3}"
        );

        // B. Fixed FX time (`t = 2.5`) with different live shader speed (`0.35` vs `2.40`):
        //    proves the underlying live shader motion is NOT frozen or masked by the animated FX!
        pres.render_preview_ex(&PreviewRequest {
            shader_src: Some(shader_src),
            shader_params: &params_slow,
            source_image_id: 0,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 2.5,
        })
        .unwrap_or_else(|rc| panic!("live+{label} slow shader failed: {rc}"));
        let slow_px = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);

        pres.render_preview_ex(&PreviewRequest {
            shader_src: Some(shader_src),
            shader_params: &params_fast,
            source_image_id: 0,
            fx_src: Some(&fx_src),
            fx_params: &fxp,
            width: W,
            height: H,
            time_sec: 2.5,
        })
        .unwrap_or_else(|rc| panic!("live+{label} fast shader failed: {rc}"));
        let fast_px = render_studio_canvas_rgba(&mut ui, &mut pres, &png_path);

        let phase_diff = mean_abs_diff(&slow_px, &fast_px);
        let phase_changed = slow_px
            .as_chunks::<4>()
            .0
            .iter()
            .zip(fast_px.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a[0] != b[0] || a[1] != b[1] || a[2] != b[2])
            .count();
        assert!(
            phase_diff >= 0.20 && phase_changed >= 200,
            "animated FX `{label}` masked underlying live shader phase: MAE={phase_diff:.3}, changed_px={phase_changed}"
        );
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}
