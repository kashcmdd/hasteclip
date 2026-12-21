//! Your own background picture. A copy is kept beside the settings (so moving
//! the original changes nothing) and only its file name is saved.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, Id};

use crate::theme;

/// The longest side kept in video memory.
const MAX_SIDE: usize = 2560;

#[derive(Clone)]
enum Loaded {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

fn folder() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("hasteclip").join("background"))
}

fn cache_id() -> Id {
    Id::new("custom_background")
}

fn shown_id() -> Id {
    Id::new("custom_background_shown")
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

fn decode(path: &Path, max_side: usize) -> Result<egui::ColorImage, image::ImageError> {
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
    Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

/// The texture for `name`, decoded off the UI thread the first time.
fn texture(ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
    match ctx.data(|d| d.get_temp::<(String, Loaded)>(cache_id())) {
        Some((n, Loaded::Ready(t))) if n == name => return Some(t),
        Some((n, _)) if n == name => return None,
        _ => {}
    }
    ctx.data_mut(|d| d.insert_temp(cache_id(), (name.to_owned(), Loaded::Loading)));
    let max_side = ctx.input(|i| i.max_texture_side).min(MAX_SIDE);
    let (ctx, name) = (ctx.clone(), name.to_owned());
    std::thread::spawn(move || {
        let result = folder().ok_or_else(|| "no settings folder".to_owned()).and_then(|d| decode(&d.join(&name), max_side).map_err(|e| e.to_string()));
        let loaded = match result {
            Ok(picture) => Loaded::Ready(ctx.load_texture("custom_background", picture, egui::TextureOptions::LINEAR)),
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

/// Cover `rect` with the picture, dimmed towards the theme's base colour by
/// `dim` percent. Returns whether it painted.
pub fn paint(ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect, name: &str, dim: u8, base: Color32) -> bool {
    let tex = if name.is_empty() {
        ctx.data_mut(|d| d.remove::<(String, Loaded)>(cache_id()));
        None
    } else {
        texture(ctx, name)
    };
    ctx.data_mut(|d| d.insert_temp(shown_id(), tex.is_some()));
    let Some(tex) = tex else { return false };
    let size = tex.size_vec2();
    let scale = (rect.width() / size.x).max(rect.height() / size.y);
    let visible = rect.size() / (size * scale);
    let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), visible);
    painter.image(tex.id(), rect, uv, Color32::WHITE);
    painter.rect_filled(rect, 0, theme::fade(base, f32::from(dim.min(95)) / 100.0));
    true
}
