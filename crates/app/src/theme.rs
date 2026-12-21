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

/// Paint the LE SSERAFIM theme's original Y2K backdrop across `rect`: a
/// midnight-plum gradient with hot-pink and electric-cyan light leaks, a
/// faint chrome ring, diagonal sheen and a handful of four-point sparkles.
/// Generated once at 480x300 and cached as a texture; other themes draw
/// nothing. Returns whether it painted.
pub fn paint_backdrop(ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect) -> bool {
    if active(ctx) != PalId::LeSserafim {
        return false;
    }
    let id = Id::new("le_sserafim_backdrop_tex");
    let cached = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id));
    let tex = match cached {
        Some(t) => t,
        None => {
            let tex = ctx.load_texture("le_sserafim_backdrop", backdrop_image(), egui::TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
            tex
        }
    };
    painter.image(tex.id(), rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
    true
}

/// The LE SSERAFIM backdrop pixels: original abstract Y2K art, no logos or
/// photos. Opaque RGBA8.
fn backdrop_image() -> egui::ColorImage {
    const W: usize = 480;
    const H: usize = 300;
    let mut px = vec![0u8; W * H * 4];
    // Deterministic sparkle positions (x, y, size, tint): pink, cyan or white.
    let stars: [(f32, f32, f32, [f32; 3]); 18] = [
        (0.08, 0.16, 0.022, [1.0, 0.55, 0.85]),
        (0.19, 0.08, 0.014, [1.0, 1.0, 1.0]),
        (0.29, 0.24, 0.011, [0.55, 0.95, 1.0]),
        (0.41, 0.09, 0.012, [0.85, 0.72, 1.0]),
        (0.55, 0.19, 0.015, [1.0, 1.0, 1.0]),
        (0.67, 0.07, 0.019, [1.0, 0.55, 0.85]),
        (0.78, 0.22, 0.012, [0.55, 0.95, 1.0]),
        (0.91, 0.11, 0.017, [1.0, 1.0, 1.0]),
        (0.95, 0.30, 0.010, [1.0, 0.6, 0.88]),
        (0.05, 0.52, 0.013, [0.6, 0.95, 1.0]),
        (0.14, 0.74, 0.020, [1.0, 0.55, 0.85]),
        (0.27, 0.90, 0.012, [1.0, 1.0, 1.0]),
        (0.42, 0.82, 0.010, [0.85, 0.72, 1.0]),
        (0.58, 0.93, 0.016, [0.55, 0.95, 1.0]),
        (0.71, 0.78, 0.012, [1.0, 0.55, 0.85]),
        (0.84, 0.88, 0.018, [1.0, 1.0, 1.0]),
        (0.93, 0.66, 0.011, [1.0, 0.7, 0.9]),
        (0.36, 0.56, 0.009, [1.0, 1.0, 1.0]),
    ];
    let gauss = |x: f32, c: f32, s: f32| -> f32 { let t = (x - c) / s; (-t * t * 0.5).exp() };
    for y in 0..H {
        let v = y as f32 / (H - 1) as f32;
        for x in 0..W {
            let u = x as f32 / (W - 1) as f32;
            // Ink-plum diagonal base, darker toward the bottom-right.
            let mix = (0.62 * u + 0.38 * v).clamp(0.0, 1.0);
            let mut r = 24.0 + (10.0 - 24.0) * mix;
            let mut g = 10.0 + (4.0 - 10.0) * mix;
            let mut b = 31.0 + (15.0 - 31.0) * mix;
            // Hot-pink glow upper right, electric-cyan glow lower left.
            let dp = ((u - 0.83) / 0.55).powi(2) + ((v - 0.12) / 0.62).powi(2);
            let p = (-dp * 2.6).exp() * 0.72;
            r += 255.0 * p * 0.85;
            g += 79.0 * p * 0.85;
            b += 184.0 * p * 0.85;
            let dc = ((u - 0.08) / 0.52).powi(2) + ((v - 0.94) / 0.58).powi(2);
            let c = (-dc * 2.8).exp() * 0.52;
            r += 92.0 * c * 0.72;
            g += 225.0 * c * 0.72;
            b += 230.0 * c * 0.72;
            // Lavender sheen through the middle.
            let dl = ((u - 0.48) / 0.7).powi(2) + ((v - 0.42) / 0.45).powi(2);
            let l = (-dl * 3.2).exp() * 0.16;
            r += 192.0 * l;
            g += 132.0 * l;
            b += 252.0 * l;
            // Diagonal chrome band, low contrast.
            let band = gauss(u * 0.82 + v * 0.57, 0.80, 0.045) * 0.10;
            r += 255.0 * band;
            g += 160.0 * band;
            b += 225.0 * band;
            // Faint concentric chrome ring at upper right.
            let dx = (u - 0.86) * 1.6;
            let dy = v - 0.20;
            let rad = (dx * dx + dy * dy).sqrt();
            let ring = gauss(rad, 0.235, 0.0055) + 0.55 * gauss(rad, 0.29, 0.004);
            r += 235.0 * ring * 0.30;
            g += 190.0 * ring * 0.30;
            b += 255.0 * ring * 0.30;
            // Sparkles: thin cross flares plus soft core.
            for &(sx, sy, size, tint) in &stars {
                let dx = (u - sx) * 1.6;
                let dy = v - sy;
                let ax = dx.abs();
                let ay = dy.abs();
                let core_r = size * 0.35;
                let flare = (1.0 - (ax / size).min(1.0)) * (-(ay / (size * 0.16)).powi(2)).exp()
                    + (1.0 - (ay / size).min(1.0)) * (-(ax / (size * 0.16)).powi(2)).exp()
                    + (-((dx * dx + dy * dy) / (core_r * core_r)).min(8.0)).exp();
                let a = (flare * 0.55).clamp(0.0, 1.0);
                r += tint[0] * 255.0 * a;
                g += tint[1] * 255.0 * a;
                b += tint[2] * 255.0 * a;
            }
            // Soft vignette so edges stay calm behind the rail and title bar.
            let vig_x = (u - 0.5).abs() * 2.0;
            let vig_y = (v - 0.5).abs() * 2.0;
            let vig = 1.0 - 0.16 * vig_x.powi(2) - 0.10 * vig_y.powi(2);
            let i = (y * W + x) * 4;
            px[i] = (r * vig).clamp(0.0, 255.0) as u8;
            px[i + 1] = (g * vig).clamp(0.0, 255.0) as u8;
            px[i + 2] = (b * vig).clamp(0.0, 255.0) as u8;
            px[i + 3] = 255;
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([W, H], &px)
}

/// The colours of the look this `Ui` is drawn in.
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
