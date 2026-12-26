//! Release gates use the shipping host and GUI, with no CPU fallback.
use crate::cli::GuiArgs;
use crate::commands::AppEnv;
use bp_core::shader::{
    builtin_shader_metas, builtin_wgsl_source, compile_custom_shader_for_os,
    compile_library_shader, shader_source_for_os,
};
use bp_host::WallpaperHost;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

fn render(id: &str, dir: &Path, host: &dyn WallpaperHost, env: &AppEnv) -> io::Result<Vec<u8>> {
    const WIDTH: u32 = 384;
    const HEIGHT: u32 = 216;
    let wgsl = builtin_wgsl_source(id).ok_or_else(|| io::Error::other("missing WGSL"))?;
    // Check IEEE exponent bits before conversion to UNORM would hide NaN/Inf.
    // Preserve RGB for the thumbnail, return zero alpha on non-finite output.
    let fragment = "return vec4<f32>(shade(uv, t), 1.0);";
    if !wgsl.contains(fragment) {
        return Err(io::Error::other("unknown fragment epilogue"));
    }
    let guarded = wgsl.replace(
        fragment,
        r#"
        let rgb = shade(uv, t);
        let bits = bitcast<vec3<u32>>(rgb) & vec3<u32>(0x7f800000u);
        let invalid = any(bits == vec3<u32>(0x7f800000u));
        return vec4<f32>(rgb, select(1.0, 0.0, invalid));"#,
    );
    let payload = compile_custom_shader_for_os(id, &guarded, env.os_shader_tag(), 1.0)
        .map_err(io::Error::other)?;
    let mut image = image::RgbaImage::new(WIDTH, HEIGHT);
    let written = host
        .render_preview_rgba(
            shader_source_for_os(env.os_shader_tag(), &payload),
            &payload.params_bytes,
            WIDTH as i32,
            HEIGHT as i32,
            2.5,
            0,
            image.as_mut(),
        )
        .map_err(|rc| io::Error::other(format!("GPU preview failed ({rc})")))?;
    if written != image.len() || image.pixels().any(|p| p[3] != 255) {
        return Err(io::Error::other("incomplete or non-finite GPU output"));
    }
    if image.pixels().all(|p| p.0[..3] == [0; 3]) {
        return Err(io::Error::other("all-black GPU output"));
    }
    let thumb = image::imageops::resize(&image, 17, 16, image::imageops::FilterType::Triangle);
    let luma = |x, y| {
        let p = thumb.get_pixel(x, y);
        3 * u32::from(p[0]) + 6 * u32::from(p[1]) + u32::from(p[2])
    };
    let mut dhash = Vec::with_capacity(256);
    for y in 0..16 {
        for x in 0..16 {
            dhash.push(u8::from(luma(x, y) > luma(x + 1, y)));
        }
    }
    bp_core::pkg::write_contained_file(dir, &format!("{id}.png"), |file| {
        image
            .write_to(file, image::ImageFormat::Png)
            .map_err(io::Error::other)
    })?;
    Ok(dhash)
}

pub fn shader_qa(
    dir: Option<&str>,
    json: bool,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
) -> io::Result<()> {
    let shaders = builtin_shader_metas();
    if shaders.len() != 100 {
        return Err(io::Error::other(format!(
            "expected 100 shaders, found {}",
            shaders.len()
        )));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    let mut hashes = HashSet::new();
    if let Some(dir) = dir {
        fs::create_dir_all(dir)?;
    }
    for meta in shaders {
        let id = meta.id;
        if id.trim().is_empty()
            || meta.name.trim().is_empty()
            || !ids.insert(id.to_lowercase())
            || !names.insert(meta.name.trim().to_lowercase())
        {
            return Err(io::Error::other(format!(
                "{id}: duplicate or empty shader id/title"
            )));
        }
        let payload =
            compile_library_shader(id, 1.0).map_err(|e| io::Error::other(format!("{id}: {e}")))?;
        if payload.msl.is_empty() || payload.hlsl.is_empty() {
            return Err(io::Error::other(format!("{id}: missing shader backend")));
        }
        if let Some(dir) = dir {
            let result = render(id, Path::new(dir), host, env);
            host.preview_release();
            let hash = result.map_err(|e| io::Error::other(format!("{id}: {e}")))?;
            if !hashes.insert(hash) {
                return Err(io::Error::other(format!("{id}: duplicate thumbnail dHash")));
            }
        }
    }
    if json {
        writeln!(
            out,
            "{}",
            serde_json::json!({"status":"PASS","total":shaders.len(),"passed":ids.len(),"rendered":hashes.len(),"msl":true,"hlsl":true})
        )
    } else {
        writeln!(
            out,
            "PASS {}/{} shaders (MSL + HLSL), {} GPU thumbnails",
            ids.len(),
            shaders.len(),
            hashes.len()
        )
    }
}

fn verify_edges(image: &image::RgbImage) -> io::Result<()> {
    let (w, h) = image.dimensions();
    // Check every outer row/column in each half, so a lit left/top quadrant
    // cannot conceal a blank right/bottom half of the swapchain.
    for (across, down, transpose) in [(w, h, false), (h, w, true)] {
        for y in down / 2..down {
            for start in [0, across / 2] {
                if (start..start + across / 2).all(|x| {
                    let p = if transpose {
                        image.get_pixel(y, x)
                    } else {
                        image.get_pixel(x, y)
                    };
                    p.0.iter().all(|v| *v <= 2)
                }) {
                    return Err(io::Error::other(format!(
                        "black {} band at {y}",
                        if transpose { "right" } else { "bottom" }
                    )));
                }
            }
        }
    }
    Ok(())
}

pub fn resize(
    dir: &str,
    host: &dyn WallpaperHost,
    env: &AppEnv,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    for (stage, width, height, scale, theme) in [
        ("window", 1280, 720, 1, "twilight_slate"),
        ("hidpi", 1440, 900, 2, "limestone_braun"),
        ("maximized", 2880, 1800, 2, "twilight_slate"),
        ("restore", 1280, 720, 1, "twilight_slate"),
    ] {
        let path = Path::new(dir).join(format!("{stage}.png"));
        if path.try_exists()? || path.is_symlink() {
            fs::remove_file(&path)?;
        }
        let args = GuiArgs {
            width,
            height,
            scale: scale as f32,
            theme: Some(theme.into()),
            headless_out: Some(
                path.to_str()
                    .ok_or_else(|| io::Error::other("invalid output path"))?
                    .into(),
            ),
            ..GuiArgs::default()
        };
        if crate::gui::run_gui(&args, host, env, out, err) != 0 || path.metadata()?.len() == 0 {
            return Err(io::Error::other(format!("{stage}: no GUI render")));
        }
        let expected = (width * scale, height * scale);
        let image = image::open(&path).map_err(io::Error::other)?.into_rgb8();
        if image.dimensions() != expected {
            return Err(io::Error::other(format!(
                "{stage}: expected {expected:?}, got {:?}",
                image.dimensions()
            )));
        }
        verify_edges(&image)?;
        writeln!(out, "PASS {stage} {}x{} px", expected.0, expected.1)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_missing_bottom_or_right_quadrants() {
        let full = image::RgbImage::from_pixel(100, 80, image::Rgb([30; 3]));
        verify_edges(&full).unwrap();
        for (x0, y0) in [(50, 40), (0, 79), (99, 0)] {
            let mut broken = full.clone();
            for (x, y, p) in broken.enumerate_pixels_mut() {
                if x >= x0 && y >= y0 {
                    *p = image::Rgb([0; 3]);
                }
            }
            assert!(verify_edges(&broken).is_err());
        }
    }
}
