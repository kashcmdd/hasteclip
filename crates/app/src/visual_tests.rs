//! Golden/UI screenshot tests.
//!
//! Renders real NitroClip UI with egui into a software-rasterised RGBA image
//! (no window, GPU or display server needed, so it runs identically on Linux,
//! macOS and Windows CI) and compares it with a checked-in baseline PNG.
//! Differences fail the test and write `target/visual-diffs/<name>.png` (and
//! `<name>.actual.png`) for CI to upload as an artifact.
//!
//! Update baselines after an intentional visual change with:
//! `UPDATE_VISUAL_BASELINES=1 cargo test -p nitroclip visual_tests`

use std::collections::HashMap;
use std::path::PathBuf;

use egui::{Color32, Context, Pos2, RawInput, Rect, TextureId, vec2};
use egui::epaint::{ClippedPrimitive, ImageData, Primitive};

const WIDTH: usize = 960;
const HEIGHT: usize = 680;

struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
}

fn baseline_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/visual/baseline")
}

/// Use an OS-specific baseline (`baseline/<os>/<name>.png`) when present,
/// else the shared `baseline/<name>.png`. This lets CI add a per-OS baseline
/// only for the platform whose font rasterisation differs.
fn baseline_path(name: &str, for_write: bool) -> PathBuf {
    let shared = baseline_dir().join(format!("{name}.png"));
    let per_os = baseline_dir().join(std::env::consts::OS).join(format!("{name}.png"));
    if per_os.exists() || (for_write && baseline_dir().join(std::env::consts::OS).is_dir()) {
        per_os
    } else {
        shared
    }
}

fn diff_dir() -> PathBuf {
    // `target/visual-diffs` under the workspace target dir, where CI uploads.
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/visual-diffs")
}

/// A fresh context with the app's real fonts, theme and display preferences.
fn test_ctx() -> Context {
    let ctx = Context::default();
    crate::theme::install_fonts(&ctx);
    crate::ui_kit::apply(&ctx);
    crate::ui_kit::apply_display_prefs(&ctx, 100, 100, false, true);
    crate::i18n::set_language(crate::i18n::Language::English);
    ctx
}

/// Run `build` for a few frames so layout and animation state settle, then
/// rasterise the last frame.
fn render(build: &mut dyn FnMut(&mut egui::Ui)) -> Vec<u8> {
    let ctx = test_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(WIDTH as f32, HEIGHT as f32));
    let mut textures: HashMap<TextureId, Texture> = HashMap::new();
    let mut last = None;
    for frame in 0..4 {
        let raw = RawInput {
            screen_rect: Some(screen),
            max_texture_side: Some(8192),
            time: Some(10.0 + frame as f64 * 0.25),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            let p = crate::theme::pal(ui);
            ui.painter().rect_filled(ui.max_rect(), 0, p.base);
            build(ui);
        });
        apply_textures(&mut textures, &output.textures_delta);
        output.textures_delta.clear();
        last = Some(output);
    }
    let output = last.unwrap();
    let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
    rasterize(&primitives, &textures, output.pixels_per_point)
}

fn apply_textures(textures: &mut HashMap<TextureId, Texture>, delta: &egui::epaint::textures::TexturesDelta) {
    for (id, deltas) in &delta.set {
        for set in deltas {
            let ImageData::Color(image) = &set.image;
            let patch: Vec<[u8; 4]> = image.pixels.iter().map(|c| c.to_array()).collect();
            let [pw, ph] = image.size;
            match set.pos {
                None => {
                    textures.insert(*id, Texture { width: pw, height: ph, pixels: patch });
                }
                Some([x0, y0]) => {
                    if let Some(tex) = textures.get_mut(id) {
                        for y in 0..ph {
                            for x in 0..pw {
                                let dx = x0 + x;
                                let dy = y0 + y;
                                if dx < tex.width && dy < tex.height {
                                    tex.pixels[dy * tex.width + dx] = patch[y * pw + x];
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for id in &delta.free {
        textures.remove(id);
    }
}

fn rasterize(primitives: &[ClippedPrimitive], textures: &HashMap<TextureId, Texture>, ppp: f32) -> Vec<u8> {
    let mut pixels = vec![0u8; WIDTH * HEIGHT * 4];
    // Opaque background (the scene paints its own page over this too).
    for px in pixels.as_chunks_mut::<4>().0 {
        *px = [18, 18, 22, 255];
    }
    for prim in primitives {
        let Primitive::Mesh(mesh) = &prim.primitive else { continue };
        let clip = prim.clip_rect;
        let x0 = ((clip.min.x * ppp).floor().max(0.0) as usize).min(WIDTH);
        let y0 = ((clip.min.y * ppp).floor().max(0.0) as usize).min(HEIGHT);
        let x1 = ((clip.max.x * ppp).ceil().max(0.0) as usize).min(WIDTH);
        let y1 = ((clip.max.y * ppp).ceil().max(0.0) as usize).min(HEIGHT);
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let texture = textures.get(&mesh.texture_id);
        for tri in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (&mesh.vertices[tri[0] as usize], &mesh.vertices[tri[1] as usize], &mesh.vertices[tri[2] as usize]);
            let p0 = a.pos * ppp;
            let p1 = b.pos * ppp;
            let p2 = c.pos * ppp;
            let area = edge(p0, p1, p2);
            if area.abs() < 1e-6 {
                continue;
            }
            let bx0 = p0.x.min(p1.x).min(p2.x).floor().max(x0 as f32) as usize;
            let by0 = p0.y.min(p1.y).min(p2.y).floor().max(y0 as f32) as usize;
            let bx1 = (p0.x.max(p1.x).max(p2.x).ceil() as usize).min(x1);
            let by1 = (p0.y.max(p1.y).max(p2.y).ceil() as usize).min(y1);
            if bx0 >= bx1 || by0 >= by1 {
                continue;
            }
            for py in by0..by1 {
                for px in bx0..bx1 {
                    let point = Pos2::new(px as f32 + 0.5, py as f32 + 0.5);
                    let w0 = edge(p1, p2, point) / area;
                    let w1 = edge(p2, p0, point) / area;
                    let w2 = edge(p0, p1, point) / area;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }
                    let uv = Pos2::new(
                        a.uv.x * w0 + b.uv.x * w1 + c.uv.x * w2,
                        a.uv.y * w0 + b.uv.y * w1 + c.uv.y * w2,
                    );
                    let vc = interpolate_color([a.color, b.color, c.color], [w0, w1, w2]);
                    let tc = texture.map_or([255, 255, 255, 255], |t| sample(t, uv));
                    let src = [
                        (vc[0] as f32 * tc[0] as f32 / 255.0) as u8,
                        (vc[1] as f32 * tc[1] as f32 / 255.0) as u8,
                        (vc[2] as f32 * tc[2] as f32 / 255.0) as u8,
                        (vc[3] as f32 * tc[3] as f32 / 255.0) as u8,
                    ];
                    let inv = 1.0 - src[3] as f32 / 255.0;
                    let at = (py * WIDTH + px) * 4;
                    for ch in 0..4 {
                        let dst = pixels[at + ch] as f32;
                        let out = src[ch] as f32 + dst * inv;
                        pixels[at + ch] = out.round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    pixels
}

fn edge(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn interpolate_color(colors: [Color32; 3], weights: [f32; 3]) -> [u8; 4] {
    let mut out = [0u8; 4];
    for (ch, slot) in out.iter_mut().enumerate() {
        let v = colors[0][ch] as f32 * weights[0] + colors[1][ch] as f32 * weights[1] + colors[2][ch] as f32 * weights[2];
        *slot = v.round().clamp(0.0, 255.0) as u8;
    }
    out
}

fn sample(tex: &Texture, uv: Pos2) -> [u8; 4] {
    let x = ((uv.x * tex.width as f32).floor() as isize).clamp(0, tex.width as isize - 1) as usize;
    let y = ((uv.y * tex.height as f32).floor() as isize).clamp(0, tex.height as isize - 1) as usize;
    tex.pixels[y * tex.width + x]
}

fn compare_png(name: &str, actual: &[u8]) {
    if std::env::var_os("UPDATE_VISUAL_BASELINES").is_some() {
        let baseline = baseline_path(name, true);
        if let Some(parent) = baseline.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        write_png(&baseline, actual).unwrap();
        return;
    }
    let baseline = baseline_path(name, false);
    let expected = std::fs::read(&baseline).unwrap_or_else(|e| {
        panic!(
            "missing visual baseline {}: {e}. Generate it with UPDATE_VISUAL_BASELINES=1 cargo test -p nitroclip visual_tests",
            baseline.display()
        )
    });
    let expected_img = image::load_from_memory(&expected).unwrap().to_rgba8();
    assert_eq!((expected_img.width() as usize, expected_img.height() as usize), (WIDTH, HEIGHT), "baseline {name} has the wrong size");
    let exp = expected_img.as_raw();
    assert_eq!(exp.len(), actual.len());
    let mut diff_pixels = 0usize;
    let mut diff = vec![0u8; actual.len()];
    for i in 0..(WIDTH * HEIGHT) {
        let at = i * 4;
        let mut changed = false;
        for c in 0..3 {
            let d = (actual[at + c] as i32 - exp[at + c] as i32).abs();
            if d > 12 {
                changed = true;
            }
        }
        if changed {
            diff_pixels += 1;
            diff[at..at + 4].copy_from_slice(&[255, 32, 32, 255]);
        } else {
            diff[at..at + 4].copy_from_slice(&[exp[at], exp[at + 1], exp[at + 2], 255]);
        }
    }
    let ratio = diff_pixels as f32 / (WIDTH * HEIGHT) as f32;
    if ratio > 0.002 {
        let dir = diff_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = write_png(&dir.join(format!("{name}.actual.png")), actual);
        let _ = write_png(&dir.join(format!("{name}.diff.png")), &diff);
        panic!(
            "visual snapshot '{name}' changed: {diff_pixels} pixels ({:.2}%) differ from {}; see {}",
            ratio * 100.0,
            baseline.display(),
            dir.join(format!("{name}.diff.png")).display()
        );
    }
}

fn write_png(path: &std::path::Path, rgba: &[u8]) -> Result<(), String> {
    let img = image::RgbaImage::from_raw(WIDTH as u32, HEIGHT as u32, rgba.to_vec()).ok_or("bad image size")?;
    img.save(path).map_err(|e| e.to_string())
}

#[test]
fn onboarding_wizard_snapshot() {
    let mut settings = crate::settings::RecordSettings::default();
    settings.output_dir = PathBuf::from("/home/alex/Videos/nitroclip");
    let mut state = crate::onboarding::State::default();
    let rgba = render(&mut |ui| {
        let _ = crate::onboarding::dialog(ui.ctx(), &mut state, &mut settings);
    });
    compare_png("onboarding-1-clips", &rgba);
}

#[test]
fn onboarding_sound_step_snapshot() {
    let mut settings = crate::settings::RecordSettings::default();
    settings.output_dir = PathBuf::from("/home/alex/Videos/nitroclip");
    let mut state = crate::onboarding::State { step: 1, ..Default::default() };
    let rgba = render(&mut |ui| {
        let _ = crate::onboarding::dialog(ui.ctx(), &mut state, &mut settings);
    });
    compare_png("onboarding-2-sound", &rgba);
}

#[test]
fn controls_gallery_snapshot() {
    use crate::settings::{Encoder, OutputResolution};
    use crate::ui_kit::{Btn, Choice, ChoiceField, Item, List, Preset, Row, Seg, ValueField};
    let mut on = true;
    let mut off = false;
    let mut text = String::from("Pixel Perfect");
    let mut pick = 1usize;
    let mut segment = 1usize;
    let mut number = 60u32;
    let rgba = render(&mut |ui| {
        let p = crate::theme::pal(ui);
        ui.painter().rect_filled(ui.max_rect(), 0, p.base);
        let rect = Rect::from_min_size(Pos2::new(28.0, 24.0), vec2(720.0, 620.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
        {
            let ui = &mut child;
            ui.label(crate::theme::text("NitroClip controls", 20.0, crate::theme::W::Semibold).color(p.text));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add(Btn::primary("Save clip"));
                ui.add(Btn::normal("Settings"));
                ui.add(Btn::ghost("Cancel"));
                ui.add(Btn::new(crate::ui_kit::Kind::DangerText, "Reset…"));
                ui.add(Btn::icon(crate::ui_kit::Kind::Ghost, crate::theme::icon::GEAR_SIX));
            });
            ui.add_space(10.0);
            crate::ui_kit::list(ui, "gallery", |l: &mut List| {
                l.row(Row::new("Auto-start clipping").note("Keep the replay buffer running so Save clip never misses a moment.").tip("Auto-start clipping", "Helpful tip text."), |ui| crate::ui_kit::switch(ui, &mut on));
                l.row(Row::new("On-screen notifications").note("Top-left indicator for saves and clipping/recording"), |ui| crate::ui_kit::switch(ui, &mut off));
                l.row(Row::new("Interface scale"), |ui| {
                    let opts = [Seg::from("90%"), Seg::from("100%"), Seg::from("110%")];
                    if let Some(i) = crate::ui_kit::segmented_opts(ui, "gallery_scale", &opts, segment, None, true) {
                        segment = i;
                    }
                });
                l.row(Row::new("Codec").note(Encoder::Auto.label()), |ui| {
                    let field = ChoiceField {
                        id: "gallery_codec",
                        choices: vec![Choice::new("Automatic").note("Best hardware encoder"), Choice::new("H.264").note("Plays everywhere"), Choice::new("AV1").note("Smaller files")],
                        custom: None,
                        width: 160.0,
                    };
                    if let Some(crate::ui_kit::Chosen::Choice(i)) = field.show(ui, Some(pick), 0) {
                        pick = i;
                    }
                });
                l.row(Row::new("Frame rate").note(OutputResolution::Native.label()), |ui| {
                    let field = ValueField {
                        id: egui::Id::new("gallery_fps"),
                        value: f64::from(number),
                        decimals: 0,
                        range: 10.0..=240.0,
                        unit: "fps",
                        width: 104.0,
                        hint: "Any frame rate from 10 to 240",
                        presets: [30.0, 60.0, 120.0].into_iter().map(|v| Preset::new(format!("{v:.0} fps"), v)).collect(),
                    };
                    if let Some(v) = field.show(ui) {
                        number = v as u32;
                    }
                });
                l.row(Row::new("Clip name"), |ui| {
                    crate::ui_kit::text_field(ui, &mut text, "Name");
                });
            });
            ui.add_space(14.0);
            crate::ui_kit::menu_head(ui, "Menu heading");
            ui.horizontal(|ui| {
                Item::new("Save clip").value("Ctrl+S").check(true).show(ui).clicked();
                Item::new("Mark moment").value("M").show(ui).clicked();
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let keys = vec!["Ctrl".to_owned(), "S".to_owned()];
                let _ = crate::ui_kit::keycaps(ui, &keys, false);
            });
        }
    });
    compare_png("controls-gallery", &rgba);
}

/// Keyboard users can Tab to the app's custom-painted controls and activate
/// them with Enter (and Space), not only click them with a mouse.
#[test]
fn custom_controls_are_keyboard_operable() {
    use crate::ui_kit::Btn;
    let ctx = test_ctx();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0));
    let clicks = std::cell::Cell::new(0u32);
    let switched = std::cell::Cell::new(0u32);
    let mut on = false;
    let key = |key, pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
    let mut frame = |events: Vec<egui::Event>, time: f64| {
        let raw = RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
        let mut output = ctx.run_ui(raw, |ui| {
            ui.vertical(|ui| {
                if Btn::normal("First").id("first").show(ui).clicked() {
                    clicks.set(clicks.get() + 1);
                }
                if Btn::normal("Second").id("second").show(ui).clicked() {
                    clicks.set(clicks.get() + 1);
                }
                if crate::ui_kit::switch(ui, &mut on).changed() {
                    switched.set(switched.get() + 1);
                }
            });
        });
        output.textures_delta.clear();
    };
    frame(vec![], 0.0);
    frame(vec![key(egui::Key::Tab, true), key(egui::Key::Tab, false)], 0.1);
    frame(vec![], 0.2);
    assert!(ctx.memory(|m| m.focused()).is_some(), "Tab focused a custom control");
    frame(vec![key(egui::Key::Enter, true), key(egui::Key::Enter, false)], 0.3);
    frame(vec![], 0.4);
    assert_eq!(clicks.get() + switched.get(), 1, "Enter activated the focused control");
    // And the next control is reachable too.
    frame(vec![key(egui::Key::Tab, true), key(egui::Key::Tab, false)], 0.5);
    frame(vec![], 0.6);
    frame(vec![key(egui::Key::Enter, true), key(egui::Key::Enter, false)], 0.7);
    frame(vec![], 0.8);
    assert_eq!(clicks.get() + switched.get(), 2, "Tab moved to the next control");
}
