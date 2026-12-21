//! The app's design tokens: the colours of each look, the typeface and its
//! weights, the icon font, and motion. Pages draw with these, never with
//! colours of their own, so every screen reads as the same app.
//!
//! - **Colour means one thing each.** The footage is the only colourful thing
//!   on screen. Everything you can click is grey, its brightness says how
//!   important it is, and the main action is near-white (black in the light
//!   look). Green is clipping, red is recording (and destructive
//!   confirmations), amber asks for attention, and meters go green, yellow
//!   from −12 dB, red from −3 dB.
//! - **Surfaces, darkest to lightest**: video, rail, page, group, control,
//!   hover. Depth comes from tone; hairlines only separate rows in a group.
//! - **Type**: Hanken Grotesk, whose digits are all the same width, so
//!   timecodes don't jitter as they count (egui can't turn on tabular figures).
//! - **Icons**: Phosphor. Outline in controls, filled for the rail's places.
//! - **Motion**: short and eased out. Things that change size slide to it,
//!   things that appear fade and rise a little, hover fades in.

use egui::{Color32, FontFamily, FontId, Id};

/// The colours of one look.
#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    /// The rail, behind everything.
    pub ground: Color32,
    /// Pages.
    pub base: Color32,
    /// Groups and cards on a page.
    pub raise: Color32,
    pub raise2: Color32,
    /// Buttons, fields, menus' triggers.
    pub control: Color32,
    pub control_h: Color32,
    /// A row under the pointer, a chosen item in a list.
    pub sel: Color32,
    /// The chosen option of a segmented control.
    pub seg_on: Color32,
    pub line: Color32,
    pub line2: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub text3: Color32,
    /// The screen's main action.
    pub primary: Color32,
    pub primary_fg: Color32,
    pub live: Color32,
    pub rec: Color32,
    /// Streaming: live for everyone watching.
    pub stream: Color32,
    pub warn: Color32,
    pub danger: Color32,
    /// Settings that open under a switch sit in this, recessed.
    pub well: Color32,
    /// Behind video, in both looks.
    pub stage: Color32,
    /// Menus, popovers, dialogs, toasts.
    pub pop: Color32,
    /// Over the parts of a timeline that are cut away.
    pub dim: Color32,
    pub meter_bg: Color32,
    pub meter_g: Color32,
    pub meter_y: Color32,
    pub meter_r: Color32,
    pub wave_hi: Color32,
    /// The library panel's chosen filter: a shade darker than its card.
    pub sb_sel: Color32,
    pub sb_hover: Color32,
    /// Behind a dialog.
    pub scrim: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// A colour at an opacity, as CSS writes it (`rgba(255,255,255,.075)`).
const fn rgba(hex: u32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied_const((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, (alpha * 255.0 + 0.5) as u8)
}

pub const DARK: Pal = Pal {
    dark: true,
    // Nitro Night Chart: ink-navy ground, meridian accent, amber measurement.
    ground: rgb(0x070A10),
    base: rgb(0x0B111B),
    raise: rgb(0x0E1623),
    raise2: rgb(0x121D2E),
    control: rgb(0x162338),
    control_h: rgb(0x1E2F48),
    sel: rgba(0x86D8C6, 0.10),
    seg_on: rgb(0x243A52),
    line: rgba(0xC8E4FF, 0.07),
    line2: rgba(0xC8E4FF, 0.14),
    text: rgb(0xE9EEF5),
    text2: rgb(0xA7B8CA),
    text3: rgb(0x6E8198),
    primary: rgb(0x86D8C6),
    primary_fg: rgb(0x041512),
    live: rgb(0x86D8C6),
    rec: rgb(0xF07167),
    stream: rgb(0x9B8CFF),
    warn: rgb(0xD9A45C),
    danger: rgb(0xF07167),
    well: rgba(0x000000, 0.26),
    stage: rgb(0x03060B),
    pop: rgb(0x101A2A),
    dim: rgba(0x03060B, 0.64),
    meter_bg: rgba(0xFFFFFF, 0.07),
    meter_g: rgb(0x86D8C6),
    meter_y: rgb(0xD9A45C),
    meter_r: rgb(0xF07167),
    wave_hi: rgb(0xA8C8E8),
    sb_sel: rgba(0x000000, 0.16),
    sb_hover: rgba(0x86D8C6, 0.07),
    scrim: rgba(0x02050A, 0.58),
};

pub const LIGHT: Pal = Pal {
    dark: false,
    // Nitro's daylight paper: warm chalk ground with deep meridian ink.
    ground: rgb(0xF1EDE3),
    base: rgb(0xF7F3EA),
    raise: rgb(0xFBF8F1),
    raise2: rgb(0xEDE6D8),
    control: rgb(0xE8E0D0),
    control_h: rgb(0xDDD4C2),
    sel: rgb(0xFFFFFF),
    seg_on: rgb(0xFFFFFF),
    line: rgba(0x121820, 0.09),
    line2: rgba(0x121820, 0.16),
    text: rgb(0x121820),
    text2: rgb(0x4B5866),
    text3: rgb(0x7B848F),
    primary: rgb(0x0D6B5B),
    primary_fg: rgb(0xFFFFFF),
    live: rgb(0x0D6B5B),
    rec: rgb(0xA9352D),
    stream: rgb(0x6D5BD0),
    warn: rgb(0x8A5A1A),
    danger: rgb(0xA9352D),
    well: rgb(0xF0EADD),
    stage: rgb(0x070A10),
    pop: rgb(0xFFFDF8),
    dim: rgba(0xF7F3EA, 0.7),
    meter_bg: rgba(0x121820, 0.08),
    meter_g: rgb(0x0D6B5B),
    meter_y: rgb(0xA87B1F),
    meter_r: rgb(0xA9352D),
    wave_hi: rgb(0x2F5D6B),
    sb_sel: rgba(0x121820, 0.05),
    sb_hover: rgba(0xFFFFFF, 0.45),
    scrim: rgba(0x121820, 0.24),
};

/// LE SSERAFIM: a Y2K "CRAZY" dark look — midnight plum, hot pink, electric
/// cyan and lavender chrome. Selectable in Settings → App → Appearance.
pub const LE_SSERAFIM: Pal = Pal {
    dark: true,
    ground: rgb(0x0D0710),
    base: rgb(0x140A16),
    raise: rgb(0x1C0F20),
    raise2: rgb(0x26132B),
    control: rgb(0x321838),
    control_h: rgb(0x41204A),
    sel: rgba(0xFF4FB8, 0.14),
    seg_on: rgb(0x4A2454),
    line: rgba(0xF5C8FF, 0.08),
    line2: rgba(0xF5C8FF, 0.16),
    text: rgb(0xFDF4FF),
    text2: rgb(0xD4B8DD),
    text3: rgb(0x9A7CA4),
    primary: rgb(0xFF4FB8),
    primary_fg: rgb(0x1A0612),
    live: rgb(0x5CE1E6),
    rec: rgb(0xFF5C7A),
    stream: rgb(0xC084FC),
    warn: rgb(0xFFC857),
    danger: rgb(0xFF6B8B),
    well: rgba(0x000000, 0.28),
    stage: rgb(0x08030A),
    pop: rgb(0x1F1024),
    dim: rgba(0x08030A, 0.66),
    meter_bg: rgba(0xFFFFFF, 0.07),
    meter_g: rgb(0x5CE1E6),
    meter_y: rgb(0xFFC857),
    meter_r: rgb(0xFF5C7A),
    wave_hi: rgb(0xC9A7FF),
    sb_sel: rgba(0x000000, 0.18),
    sb_hover: rgba(0xFF4FB8, 0.08),
    scrim: rgba(0x0A030C, 0.60),
};

/// Which palette the app is drawing with (stored in egui's temp data).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PalId {
    /// Follows egui's dark/light look (the System setting).
    System,
    Dark,
    Light,
    LeSserafim,
}

impl PalId {
    pub fn pal(self, dark_fallback: bool) -> &'static Pal {
        match self {
            PalId::System => if dark_fallback { &DARK } else { &LIGHT },
            PalId::Dark => &DARK,
            PalId::Light => &LIGHT,
            PalId::LeSserafim => &LE_SSERAFIM,
        }
    }
}

fn active_id() -> Id {
    Id::new("nitroclip_active_palette")
}

pub fn set_active(ctx: &egui::Context, id: PalId) {
    ctx.data_mut(|d| d.insert_temp(active_id(), id));
}

pub fn active(ctx: &egui::Context) -> PalId {
    ctx.data(|d| d.get_temp::<PalId>(active_id())).unwrap_or(PalId::System)
}

/// Paint the LE SSERAFIM (CRAZY era) backdrop across `rect`: the bundled
/// photo cover-fitted without stretching, a pink/cyan/plum tint, sheen and
/// vignette from a cached overlay texture, then a responsive chrome
/// "LE SSERAFIM" wordmark and "CRAZY ERA" tag kept inside safe margins.
/// Textures are generated/cached once; other themes draw nothing. Returns
/// whether it painted.
pub fn paint_backdrop(ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect) -> bool {
    if active(ctx) != PalId::LeSserafim {
        return false;
    }
    painter.rect_filled(rect, 0, LE_SSERAFIM.base);
    if let Some(photo) = le_sserafim_photo(ctx) {
        // Cover-fit 16:9 into `rect` without stretching: crop only the axis
        // that has spare room, centred horizontally and slightly above
        // centre vertically so the group stays in frame.
        let src_aspect = 16.0 / 9.0;
        let target = (rect.width() / rect.height().max(1.0)).max(0.01);
        let uv = if target > src_aspect {
            let vis = src_aspect / target;
            let top = (1.0 - vis) * 0.36;
            egui::Rect::from_min_max(egui::pos2(0.0, top), egui::pos2(1.0, top + vis))
        } else {
            let vis = target / src_aspect;
            let left = (1.0 - vis) * 0.5;
            egui::Rect::from_min_max(egui::pos2(left, 0.0), egui::pos2(left + vis, 1.0))
        };
        painter.image(photo.id(), rect, uv, Color32::WHITE);
    }
    if let Some(tint) = le_sserafim_tint(ctx) {
        painter.image(tint.id(), rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
    }
    paint_le_sserafim_wordmark(painter, rect);
    true
}

/// The bundled CRAZY era photo texture, decoded and uploaded once.
fn le_sserafim_photo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = Id::new("le_sserafim_crazy_photo_tex");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let bytes = include_bytes!("../assets/le-sserafim-crazy.png");
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?.to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    let tex = ctx.load_texture("le_sserafim_crazy_photo", ci, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// The transparent pink/cyan/plum tint, sheen and vignette painted over the
/// photo. Generated once at 480x270.
fn le_sserafim_tint(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = Id::new("le_sserafim_crazy_tint_tex");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let tex = ctx.load_texture("le_sserafim_crazy_tint", backdrop_tint_image(), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Tint/vignette overlay pixels for the LE SSERAFIM photo: straight-alpha RGBA
/// matching the theme preview (dark plum gradient, hot-pink top-right glow,
/// cyan bottom-left glow, diagonal sheen, soft vignette).
fn backdrop_tint_image() -> egui::ColorImage {
    const W: usize = 480;
    const H: usize = 300;
    let mut px = vec![0u8; W * H * 4];
    let over = |dst: &mut [f32; 4], rgb: [f32; 3], a: f32| {
        let a = a.clamp(0.0, 1.0);
        let out_a = a + dst[3] * (1.0 - a);
        if out_a > 1e-6 {
            for i in 0..3 {
                dst[i] = (rgb[i] * a + dst[i] * dst[3] * (1.0 - a)) / out_a;
            }
        }
        dst[3] = out_a;
    };
    for y in 0..H {
        let v = y as f32 / (H - 1) as f32;
        for x in 0..W {
            let u = x as f32 / (W - 1) as f32;
            let mut acc = [0.0f32; 4];
            // Dark plum linear tint (112deg), stronger at left and right.
            let t = (u + (v - 0.5) * 0.35).clamp(0.0, 1.0);
            let (dr, dg, db, da) = if t < 0.42 {
                let k = t / 0.42;
                (13.0, 7.0, 16.0, 0.58 + (0.10 - 0.58) * k)
            } else if t < 0.64 {
                let k = (t - 0.42) / 0.22;
                (13.0 + 7.0 * k, 7.0 + 1.0 * k, 16.0 + 8.0 * k, 0.10 + (0.18 - 0.10) * k)
            } else {
                let k = ((t - 0.64) / 0.36).min(1.0);
                (20.0 + (13.0 - 20.0) * k, 8.0 + (7.0 - 8.0) * k, 24.0 + (16.0 - 24.0) * k, 0.18 + (0.44 - 0.18) * k)
            };
            over(&mut acc, [dr, dg, db], da);
            // Hot-pink glow upper right.
            let dp = (((u - 0.91) / 0.62).powi(2) + ((v - 0.04) / 0.80).powi(2)).sqrt();
            over(&mut acc, [255.0, 79.0, 184.0], 0.44 * (1.0 - dp / 0.62).clamp(0.0, 1.0));
            // Electric-cyan glow lower left.
            let dc = (((u - 0.0) / 0.46).powi(2) + ((v - 1.0) / 0.58).powi(2)).sqrt();
            over(&mut acc, [92.0, 225.0, 230.0], 0.24 * (1.0 - dc / 0.64).clamp(0.0, 1.0));
            // Diagonal sheen band.
            let ts = 0.5 + (u - 0.5) * 0.78 + (v - 0.5) * 0.60;
            let sheen = (1.0 - ((ts - 0.5) / 0.08).abs()).clamp(0.0, 1.0) * 0.12;
            over(&mut acc, [255.0, 200.0, 244.0], sheen);
            // Soft vignette toward corners.
            let dv = (((u - 0.5) / 0.5).powi(2) + ((v - 0.5) / 0.5).powi(2)).sqrt() / 1.414;
            over(&mut acc, [7.0, 3.0, 10.0], 0.50 * ((dv - 0.48) / 0.52).clamp(0.0, 1.0));
            let i = (y * W + x) * 4;
            px[i] = acc[0].clamp(0.0, 255.0) as u8;
            px[i + 1] = acc[1].clamp(0.0, 255.0) as u8;
            px[i + 2] = acc[2].clamp(0.0, 255.0) as u8;
            px[i + 3] = (acc[3] * 255.0).clamp(0.0, 255.0) as u8;
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([W, H], &px)
}

/// The responsive chrome "LE SSERAFIM" wordmark and "CRAZY ERA" tag, anchored
/// to the bottom-right inside safe margins so they never crop or sit behind
/// the system edge.
fn paint_le_sserafim_wordmark(painter: &egui::Painter, rect: egui::Rect) {
    use egui::{Align2, Pos2, vec2};
    let fs = (rect.width() * 0.074).clamp(26.0, 104.0);
    let line_h = fs * 0.80;
    let right = rect.max.x - (rect.width() * 0.025).max(16.0);
    let bottom = rect.max.y - (rect.height() * 0.035).max(12.0);
    let font = font(fs, W::Bold);
    let shadow = Color32::from_rgba_unmultiplied(26, 6, 18, 170);
    let glow = Color32::from_rgba_unmultiplied(255, 79, 184, 190);
    let main = Color32::from_rgb(0xFF, 0xE6, 0xF8);
    let draw_line = |text: &str, y: f32| {
        let pos = Pos2::new(right, y);
        painter.text(pos + vec2(0.0, fs * 0.055), Align2::RIGHT_BOTTOM, text, font.clone(), shadow);
        painter.text(pos + vec2(1.5, fs * 0.025), Align2::RIGHT_BOTTOM, text, font.clone(), glow);
        painter.text(pos, Align2::RIGHT_BOTTOM, text, font.clone(), main);
    };
    draw_line("SSERAFIM", bottom);
    draw_line("LE", bottom - line_h);
    if rect.width() >= 540.0 {
        let pill_fs = (fs * 0.27).clamp(11.0, 24.0);
        let pill_font = font(pill_fs, W::Bold);
        let label = "CRAZY ERA";
        let galley = painter.layout_no_wrap(label.to_owned(), pill_font.clone(), Color32::from_rgb(0x1A, 0x06, 0x12));
        let star_size = pill_fs * 0.95;
        let star_w = star_size + 6.0;
        let pad_x = pill_fs * 0.75;
        let pad_y = pill_fs * 0.36;
        let w = galley.size().x + star_w + pad_x * 2.0;
        let h = galley.size().y + pad_y * 2.0;
        let top = bottom - line_h - line_h - h - fs * 0.16;
        let pill = egui::Rect::from_min_size(Pos2::new(right - w, top), vec2(w, h));
        painter.rect_filled(pill, (h * 0.28) as u8, Color32::from_rgb(0xFF, 0x4F, 0xB8));
        let star_font = FontId::new(star_size, fill_family());
        painter.text(Pos2::new(pill.min.x + pad_x + star_size * 0.5, pill.center().y), Align2::CENTER_CENTER, egui_phosphor::fill::STAR, star_font, Color32::from_rgb(0xFF, 0xFF, 0xFF));
        painter.text(Pos2::new(pill.min.x + pad_x + star_w, pill.center().y), Align2::LEFT_CENTER, label, pill_font, Color32::from_rgb(0x1A, 0x06, 0x12));
    }
}

/// The colours of the look this `Ui` is drawn in.
pub fn pal(ui: &egui::Ui) -> &'static Pal {/// The colours of the look this `Ui` is drawn in.
pub fn pal(ui: &egui::Ui) -> &'static Pal {
    active(ui.ctx()).pal(ui.visuals().dark_mode)
}

pub fn of(v: &egui::Visuals) -> &'static Pal {
    if v.dark_mode { &DARK } else { &LIGHT }
}

pub fn ctx_pal(ctx: &egui::Context) -> &'static Pal {
    active(ctx).pal(ctx.global_style().visuals.dark_mode)
}

// --- Type ---

/// Hanken Grotesk's weights, each its own family (the font is variable: one
/// file, set to a weight per family).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum W {
    Regular,
    Medium,
    Semibold,
    Bold,
}

const MEDIUM: &str = "hanken-500";
const SEMIBOLD: &str = "hanken-600";
const BOLD: &str = "hanken-700";
/// Phosphor's filled icons (the outline ones are in every family).
const FILL: &str = "phosphor-fill";

pub fn family(w: W) -> FontFamily {
    match w {
        W::Regular => FontFamily::Proportional,
        W::Medium => FontFamily::Name(MEDIUM.into()),
        W::Semibold => FontFamily::Name(SEMIBOLD.into()),
        W::Bold => FontFamily::Name(BOLD.into()),
    }
}

pub fn font(size: f32, w: W) -> FontId {
    FontId::new(size, family(w))
}

/// Text at a size and weight.
pub fn text(s: impl Into<String>, size: f32, w: W) -> egui::RichText {
    egui::RichText::new(s).font(font(size, w))
}

/// The family of filled icons, for [`fill`] icons in a painter or `RichText`.
pub fn fill_family() -> FontFamily {
    FontFamily::Name(FILL.into())
}

/// Outline icons: `icon::SCISSORS`. They're in every text family, so they mix
/// into labels ("✂ Edit").
pub use egui_phosphor::regular as icon;

/// An icon as text at a size.
pub fn ic(name: &str, size: f32) -> egui::RichText {
    egui::RichText::new(name).font(FontId::proportional(size))
}


/// The app's typeface, Hanken Grotesk (variable: its weight's an axis).
pub(crate) static HANKEN: &[u8] = include_bytes!("../assets/fonts/HankenGrotesk.ttf");

/// Install the typeface and icon fonts. egui's own fonts and the system's
/// symbol font stay as fallbacks for characters Hanken Grotesk lacks.
pub fn install_fonts(ctx: &egui::Context) {
    use egui::epaint::text::{FontTweak, VariationCoords};
    let mut fonts = egui::FontDefinitions::default();
    let weight = |w: f32| egui::FontData::from_static(HANKEN).tweak(FontTweak { coords: VariationCoords::new([(b"wght", w)]), ..Default::default() });
    fonts.font_data.insert("hanken-400".into(), weight(400.0).into());
    fonts.font_data.insert(MEDIUM.into(), weight(500.0).into());
    fonts.font_data.insert(SEMIBOLD.into(), weight(600.0).into());
    fonts.font_data.insert(BOLD.into(), weight(700.0).into());
    fonts.font_data.insert("phosphor".into(), egui::FontData::from_static(egui_phosphor::Variant::Regular.font_bytes()).into());
    fonts.font_data.insert(FILL.into(), egui::FontData::from_static(egui_phosphor::Variant::Fill.font_bytes()).into());
    let fallbacks = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let with = |first: &str, icons: &str| {
        let mut f = vec![first.to_owned(), icons.to_owned()];
        f.extend(fallbacks.iter().cloned());
        f
    };
    fonts.families.insert(FontFamily::Proportional, with("hanken-400", "phosphor"));
    fonts.families.insert(FontFamily::Name(MEDIUM.into()), with(MEDIUM, "phosphor"));
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), with(SEMIBOLD, "phosphor"));
    fonts.families.insert(FontFamily::Name(BOLD.into()), with(BOLD, "phosphor"));
    fonts.families.insert(FontFamily::Name(FILL.into()), with("hanken-400", FILL));
    ctx.set_fonts(fonts);
}

// --- Motion ---

/// Hover and press feedback.
pub const FAST: f32 = 0.12;
/// Things moving or changing size.
pub const NORMAL: f32 = 0.2;
/// Things appearing: dialogs, toasts, panels opening.
pub const SLOW: f32 = 0.28;

/// Fast at first, settling gently: how everything in the app moves.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[derive(Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    start: f64,
    secs: f32,
}

/// `target`, reached in `secs` with [`ease_out`] whenever it changes: from
/// wherever it was, so a change mid-way carries on smoothly. The first time
/// an id is seen it's simply the target.
pub fn value(ctx: &egui::Context, id: Id, target: f32, secs: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let id = id.with("tween");
    // No time: there at once (a drag follows the pointer exactly).
    let tween = ctx.data(|d| d.get_temp::<Tween>(id));
    if secs <= 0.0 {
        if !tween.is_some_and(|tw| tw.from == target && tw.to == target) {
            ctx.data_mut(|d| d.insert_temp(id, Tween { from: target, to: target, start: now, secs: 1.0 }));
        }
        return target;
    }
    let current = |tw: &Tween| {
        let t = ((now - tw.start) as f32 / tw.secs.max(1e-3)).clamp(0.0, 1.0);
        tw.from + (tw.to - tw.from) * ease_out(t)
    };
    let tw = match tween {
        None => Tween { from: target, to: target, start: now, secs },
        Some(tw) if tw.to != target => Tween { from: current(&tw), to: target, start: now, secs },
        Some(tw) => tw,
    };
    ctx.data_mut(|d| d.insert_temp(id, tw));
    let v = current(&tw);
    if (now - tw.start) < f64::from(tw.secs) {
        ctx.request_repaint();
    }
    v
}

/// Forget `id`'s [`value`]: asked about again, it's simply its target.
pub fn forget_value(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.remove::<Tween>(id.with("tween")));
}

/// 0 to 1 as `on` turns on, back as it turns off, eased.
pub fn toggle(ctx: &egui::Context, id: Id, on: bool, secs: f32) -> f32 {
    value(ctx, id, if on { 1.0 } else { 0.0 }, secs)
}

/// How far along something is that started `since` (seconds, egui time),
/// eased: for things that appear.
pub fn since(ctx: &egui::Context, start: f64, secs: f32) -> f32 {
    let t = ((ctx.input(|i| i.time) - start) as f32 / secs).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    ease_out(t)
}

/// When `id` was first asked about (egui time): for things that appear.
/// Forget it with [`unborn`] once the thing is gone, so it appears again next
/// time. (Reads the time before touching the store: egui's locks don't nest.)
pub fn born(ctx: &egui::Context, id: Id) -> f64 {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id.with("born"), || now))
}

pub fn unborn(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.remove::<f64>(id.with("born")));
}

/// Between two colours.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// A colour at a fraction of its opacity.
pub fn fade(c: Color32, opacity: f32) -> Color32 {
    c.gamma_multiply(opacity.clamp(0.0, 1.0))
}
