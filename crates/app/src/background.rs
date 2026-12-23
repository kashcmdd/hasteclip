//! Your own background picture. A copy is kept beside the settings (so moving
//! the original changes nothing) and only its file name is saved.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, Id};

use crate::theme;

/// The longest side kept in video memory.
const MAX_SIDE: usize = 2560;

#[derive(Clone)]
struct Ready {
    sharp: egui::TextureHandle,
    blurred: egui::TextureHandle,
    /// The dimming level (25–90%) chosen from the picture's bright areas.
    suggested_dim: u8,
}

#[derive(Clone)]
enum Loaded {
    Loading,
    Ready(Ready),
    Failed,
}

fn folder() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("nitroclip").join("background"))
}

fn cache_id() -> Id {
    Id::new("custom_background")
}

fn shown_id() -> Id {
    Id::new("custom_background_shown")
}

fn map_id() -> Id {
    Id::new("custom_background_map")
}

/// Whether a custom picture was painted this frame (so panels go see-through).
pub fn shown(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(shown_id())).unwrap_or(false)
}

pub fn failed(ctx: &egui::Context) -> bool {
    ctx.data(|d| matches!(d.get_temp::<(String, Loaded)>(cache_id()), Some((_, Loaded::Failed))))
}

/// Copy `source` into the app's folder; returns the name to save.
pub fn import(source: &Path) -> Result<String, String> {
    image::ImageReader::open(source)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?
        .into_dimensions()
        .map_err(|e| e.to_string())?;
    let dir = folder().ok_or("no settings folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // A new name each time, so a new picture is never mistaken for the old.
    let name = uuid::Uuid::new_v4().to_string();
    std::fs::copy(source, dir.join(&name)).map_err(|e| e.to_string())?;
    Ok(name)
}

pub fn delete(name: &str) {
    if !name.is_empty()
        && let Some(dir) = folder()
    {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// Dimming (percent towards the theme's base) from a picture's bright-area
/// luma (the 90th percentile, 0–255). Continuous: bright patches get stronger
/// dimming instead of falling into three coarse buckets.
pub fn dim_for_percentile(p90: f32) -> u8 {
    (25.0 + (p90.clamp(0.0, 255.0) / 255.0) * 65.0).round().clamp(20.0, 90.0) as u8
}

/// A percentile of the decoded picture's luminance (sampled, 0–255).
fn percentile_luma(rgba: &image::RgbaImage, fraction: f32) -> f32 {
    let raw = rgba.as_raw();
    let mut values: Vec<f32> = raw
        .as_chunks::<4>()
        .0
        .iter()
        .step_by(13)
        .map(|px| 0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]))
        .collect();
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f32::total_cmp);
    let at = ((values.len() - 1) as f32 * fraction.clamp(0.0, 1.0)).round() as usize;
    values[at.min(values.len() - 1)]
}

/// Decode the picture into the sharp backdrop and a small, heavily blurred
/// copy for frosted-glass panels, and choose a dimming suggestion from its
/// bright areas (90th-percentile luma).
fn decode(path: &Path, max_side: usize) -> Result<(egui::ColorImage, egui::ColorImage, u8), image::ImageError> {
    use image::ImageDecoder as _;
    let mut decoder = image::ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    // Phone photos are often stored sideways.
    let turn = decoder.orientation()?;
    let mut picture = image::DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(turn);
    let max = max_side as u32;
    if picture.width() > max || picture.height() > max {
        picture = picture.thumbnail(max, max);
    }
    let rgba = picture.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let sharp = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
    let suggested = dim_for_percentile(percentile_luma(&rgba, 0.90));
    // A small, heavily blurred copy for frosted-glass panels. Keeping it
    // coarse also keeps the paint cheap and makes the blur silky when scaled
    // across the window.
    let scale = (420.0 / w.max(h) as f32).min(1.0);
    let bw = ((w as f32 * scale).round() as u32).max(2);
    let bh = ((h as f32 * scale).round() as u32).max(2);
    let small = image::imageops::resize(&rgba, bw, bh, image::imageops::FilterType::Triangle);
    let blurred = image::imageops::blur(&small, 7.0);
    let blurred = egui::ColorImage::from_rgba_unmultiplied([bw as usize, bh as usize], blurred.as_raw());
    Ok((sharp, blurred, suggested))
}

/// The textures for `name`, decoded off the UI thread the first time.
fn texture(ctx: &egui::Context, name: &str) -> Option<Ready> {
    match ctx.data(|d| d.get_temp::<(String, Loaded)>(cache_id())) {
        Some((n, Loaded::Ready(r))) if n == name => return Some(r),
        Some((n, _)) if n == name => return None,
        _ => {}
    }
    ctx.data_mut(|d| d.insert_temp(cache_id(), (name.to_owned(), Loaded::Loading)));
    let max_side = ctx.input(|i| i.max_texture_side).min(MAX_SIDE);
    let (ctx, name) = (ctx.clone(), name.to_owned());
    std::thread::spawn(move || {
        let result = folder().ok_or_else(|| "no settings folder".to_owned()).and_then(|d| decode(&d.join(&name), max_side).map_err(|e| e.to_string()));
        let loaded = match result {
            Ok((sharp, blurred, suggested_dim)) => Loaded::Ready(Ready {
                sharp: ctx.load_texture("custom_background", sharp, egui::TextureOptions::LINEAR),
                blurred: ctx.load_texture("custom_background_blur", blurred, egui::TextureOptions::LINEAR),
                suggested_dim,
            }),
            Err(e) => {
                log::warn!("background: couldn't load the picture: {e}");
                Loaded::Failed
            }
        };
        ctx.data_mut(|d| {
            // Not if another picture was picked meanwhile.
            if d.get_temp::<(String, Loaded)>(cache_id()).is_some_and(|(n, _)| n == name) {
                d.insert_temp(cache_id(), (name, loaded));
            }
        });
        ctx.request_repaint();
    });
    None
}

/// The dimming level that suits the loaded picture, once it has loaded.
pub fn suggested_dim(ctx: &egui::Context, name: &str) -> Option<u8> {
    if name.is_empty() {
        return None;
    }
    match ctx.data(|d| d.get_temp::<(String, Loaded)>(cache_id())) {
        Some((n, Loaded::Ready(r))) if n == name => Some(r.suggested_dim),
        _ => None,
    }
}

/// Cover `rect` with the picture, dimmed towards the theme's base colour by
/// `dim` percent. Returns whether it painted.
pub fn paint(ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect, name: &str, dim: u8, base: Color32) -> bool {
    let ready = if name.is_empty() {
        ctx.data_mut(|d| d.remove::<(String, Loaded)>(cache_id()));
        ctx.data_mut(|d| d.remove::<(egui::Rect, egui::Rect)>(map_id()));
        None
    } else {
        texture(ctx, name)
    };
    ctx.data_mut(|d| d.insert_temp(shown_id(), ready.is_some()));
    let Some(ready) = ready else { return false };
    let size = ready.sharp.size_vec2();
    let scale = (rect.width() / size.x).max(rect.height() / size.y);
    let visible = rect.size() / (size * scale);
    let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), visible);
    painter.image(ready.sharp.id(), rect, uv, Color32::WHITE);
    painter.rect_filled(rect, 0, theme::fade(base, f32::from(dim.min(95)) / 100.0));
    ctx.data_mut(|d| d.insert_temp(map_id(), (rect, uv)));
    true
}

/// Paint `rect` as frosted glass: the same place of the custom background,
/// blurred, clipped to the rounded rectangle, then tinted. Aligning the blur
/// to the backdrop makes the panes read as real glass over the picture rather
/// than flat coloured blocks. False when no custom background is shown, so the
/// caller paints its ordinary fill instead.
pub fn paint_surface(ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect, radius: f32, tint: Color32) -> bool {
    if !shown(ctx) || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return false;
    }
    let Some((screen, full_uv)) = ctx.data(|d| d.get_temp::<(egui::Rect, egui::Rect)>(map_id())) else {
        return false;
    };
    let Some(tex) = ctx.data(|d| match d.get_temp::<(String, Loaded)>(cache_id()) {
        Some((_, Loaded::Ready(r))) => Some(r.blurred.clone()),
        _ => None,
    }) else {
        return false;
    };
    if screen.width() <= 0.0 || screen.height() <= 0.0 {
        return false;
    }
    let u = |x: f32| full_uv.left() + (x - screen.left()) / screen.width() * full_uv.width();
    let v = |y: f32| full_uv.top() + (y - screen.top()) / screen.height() * full_uv.height();
    let uv = egui::Rect::from_min_max(
        egui::pos2(u(rect.left()), v(rect.top())),
        egui::pos2(u(rect.right()), v(rect.bottom())),
    );
    if radius > 0.5 {
        painter.add(egui::Shape::mesh(rounded_mesh(tex.id(), rect, radius, uv)));
    } else {
        painter.image(tex.id(), rect, uv, Color32::WHITE);
    }
    painter.rect_filled(rect, radius, tint);
    // Soft top light and a hairline rim: the lip of a glass pane.
    painter.rect_stroke(rect, radius, egui::Stroke::new(1.0, Color32::from_white_alpha(26)), egui::StrokeKind::Inside);
    true
}

fn rounded_mesh(texture: egui::TextureId, rect: egui::Rect, radius: f32, uv: egui::Rect) -> egui::Mesh {
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let mut outline = Vec::new();
    let corners = [
        (egui::pos2(rect.left() + radius, rect.top() + radius), 180.0f32),
        (egui::pos2(rect.right() - radius, rect.top() + radius), 270.0),
        (egui::pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (egui::pos2(rect.left() + radius, rect.bottom() - radius), 90.0),
    ];
    const STEPS: usize = 6;
    for (c, start) in corners {
        for k in 0..=STEPS {
            let a = (start + 90.0 * k as f32 / STEPS as f32).to_radians();
            outline.push(c + egui::vec2(a.cos(), a.sin()) * radius);
        }
    }
    let map_uv = |p: egui::Pos2| egui::pos2(
        uv.left() + (p.x - rect.left()) / rect.width().max(1.0) * uv.width(),
        uv.top() + (p.y - rect.top()) / rect.height().max(1.0) * uv.height(),
    );
    let mut mesh = egui::Mesh::with_texture(texture);
    let centre = outline.iter().fold(egui::Pos2::ZERO, |a, p| a + p.to_vec2()) / outline.len() as f32;
    mesh.vertices.push(egui::epaint::Vertex { pos: centre, uv: map_uv(centre), color: Color32::WHITE });
    for p in &outline {
        mesh.vertices.push(egui::epaint::Vertex { pos: *p, uv: map_uv(*p), color: Color32::WHITE });
    }
    let n = outline.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::{dim_for_percentile, percentile_luma};

    #[test]
    fn bright_pictures_get_stronger_default_dimming() {
        assert!(dim_for_percentile(20.0) < dim_for_percentile(120.0));
        assert!(dim_for_percentile(120.0) < dim_for_percentile(220.0));
        assert_eq!(dim_for_percentile(0.0), 25);
        assert_eq!(dim_for_percentile(255.0), 90);
    }

    #[test]
    fn dimming_is_continuous_not_three_buckets() {
        let mut previous = -1;
        for p in (0..=250).step_by(5) {
            let d = i32::from(dim_for_percentile(p as f32));
            assert!(d > previous, "dimming did not rise from {previous} at {p}");
            previous = d;
        }
        assert!(dim_for_percentile(90.0) < dim_for_percentile(150.0));
        assert!(dim_for_percentile(150.0) < dim_for_percentile(200.0));
        // Fractional brightness moves the result in between integer steps.
        assert_ne!(dim_for_percentile(100.0), dim_for_percentile(110.0));
    }

    #[test]
    fn percentile_luma_uses_bright_areas() {
        let mut dark = image::RgbaImage::new(20, 10);
        for px in dark.pixels_mut() {
            *px = image::Rgba([0, 0, 0, 255]);
        }
        assert_eq!(percentile_luma(&dark, 0.90), 0.0);
        let white = image::RgbaImage::from_pixel(20, 10, image::Rgba([255, 255, 255, 255]));
        assert!((percentile_luma(&white, 0.90) - 255.0).abs() < 0.01);
        // A small very bright area barely changes the average but dominates
        // the 90th percentile; a bright picture dims by the 90th percentile,
        // not by its darker majority.
        let mut mostly_dark = image::RgbaImage::new(20, 10);
        for (i, px) in mostly_dark.pixels_mut().enumerate() {
            let v = if i % 4 == 0 { 255 } else { 0 };
            *px = image::Rgba([v, v, v, 255]);
        }
        let p90 = percentile_luma(&mostly_dark, 0.90);
        assert!(p90 > 200.0, "{p90}");
        assert!(dim_for_percentile(p90) > dim_for_percentile(40.0));
    }
}
