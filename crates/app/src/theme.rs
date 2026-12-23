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


/// Nitro Night Chart over a custom background: same ink-navy colours with
/// translucent surfaces so the picture shows through like liquid glass.
pub const DARK_GLASS: Pal = Pal {
    dark: true,
    ground: rgba(0x070A10, 0.10),
    base: rgba(0x0B111B, 0.12),
    raise: rgba(0x0E1623, 0.16),
    raise2: rgba(0x121D2E, 0.24),
    control: rgba(0x162338, 0.22),
    control_h: rgba(0x1E2F48, 0.34),
    sel: rgba(0x86D8C6, 0.18),
    seg_on: rgba(0x243A52, 0.30),
    line: rgba(0xC8E4FF, 0.16),
    line2: rgba(0xC8E4FF, 0.26),
    text: rgb(0xF2F6FB),
    text2: rgb(0xB4C5D8),
    text3: rgb(0x8397B0),
    primary: rgb(0x86D8C6),
    primary_fg: rgb(0x041512),
    live: rgb(0x86D8C6),
    rec: rgb(0xF07167),
    stream: rgb(0x9B8CFF),
    warn: rgb(0xD9A45C),
    danger: rgb(0xF07167),
    well: rgba(0x000000, 0.12),
    stage: rgb(0x03060B),
    pop: rgba(0x101A2A, 0.78),
    dim: rgba(0x03060B, 0.42),
    meter_bg: rgba(0xFFFFFF, 0.10),
    meter_g: rgb(0x86D8C6),
    meter_y: rgb(0xD9A45C),
    meter_r: rgb(0xF07167),
    wave_hi: rgb(0xA8C8E8),
    sb_sel: rgba(0x000000, 0.12),
    sb_hover: rgba(0x86D8C6, 0.12),
    scrim: rgba(0x02050A, 0.40),
};

/// High-contrast variant of Nitro Night Chart: opaque surfaces and brighter
/// secondary text, for anyone who asks for maximum legibility.
pub const DARK_HIGH: Pal = Pal {
    dark: true,
    ground: rgb(0x04070C),
    base: rgb(0x060A11),
    raise: rgb(0x0C1320),
    raise2: rgb(0x162135),
    control: rgb(0x1A2940),
    control_h: rgb(0x293E5C),
    sel: rgba(0x86D8C6, 0.28),
    seg_on: rgb(0x28606B),
    line: rgba(0xC8E4FF, 0.26),
    line2: rgba(0xC8E4FF, 0.46),
    text: rgb(0xFFFFFF),
    text2: rgb(0xE2ECF7),
    text3: rgb(0xC2D0E0),
    primary: rgb(0x9AF2E0),
    primary_fg: rgb(0x041512),
    live: rgb(0x9AF2E0),
    rec: rgb(0xFF8A80),
    stream: rgb(0xB4A8FF),
    warn: rgb(0xFFC66F),
    danger: rgb(0xFF8A80),
    well: rgb(0x000000),
    stage: rgb(0x000000),
    pop: rgb(0x101A2A),
    dim: rgba(0x000000, 0.72),
    meter_bg: rgba(0xFFFFFF, 0.22),
    meter_g: rgb(0x9AF2E0),
    meter_y: rgb(0xFFC66F),
    meter_r: rgb(0xFF8A80),
    wave_hi: rgb(0xBAD8F5),
    sb_sel: rgba(0x86D8C6, 0.28),
    sb_hover: rgba(0x86D8C6, 0.20),
    scrim: rgba(0x000000, 0.75),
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

/// Which palette the app is drawing with (stored in egui's temp data).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum PalId {
    /// Follows egui's dark/light look (the System setting).
    System,
    Dark,
    Light,
}

impl PalId {
    pub fn pal(self, dark_fallback: bool) -> &'static Pal {
        match self {
            PalId::System => if dark_fallback { &DARK } else { &LIGHT },
            PalId::Dark => &DARK,
            PalId::Light => &LIGHT,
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

/// The colours of the look this `Ui` is drawn in.
pub fn pal(ui: &egui::Ui) -> &'static Pal {
    if high_contrast() {
        return &DARK_HIGH;
    }
    let id = active(ui.ctx());
    let dark = matches!(id, PalId::Dark) || (matches!(id, PalId::System) && ui.visuals().dark_mode);
    if dark && crate::background::shown(ui.ctx()) {
        &DARK_GLASS
    } else {
        id.pal(ui.visuals().dark_mode)
    }
}

pub fn of(v: &egui::Visuals) -> &'static Pal {
    if high_contrast() {
        return &DARK_HIGH;
    }
    if v.dark_mode { &DARK } else { &LIGHT }
}

pub fn ctx_pal(ctx: &egui::Context) -> &'static Pal {
    if high_contrast() {
        return &DARK_HIGH;
    }
    let id = active(ctx);
    let dark = matches!(id, PalId::Dark) || (matches!(id, PalId::System) && ctx.global_style().visuals.dark_mode);
    if dark && crate::background::shown(ctx) {
        &DARK_GLASS
    } else {
        id.pal(ctx.global_style().visuals.dark_mode)
    }
}

// --- Accessibility / appearance preferences (app-wide) ---

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static HIGH_CONTRAST: AtomicBool = AtomicBool::new(false);
static REDUCE_MOTION: AtomicBool = AtomicBool::new(false);
static FONT_SCALE_BITS: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0f32

pub fn set_high_contrast(on: bool) {
    HIGH_CONTRAST.store(on, Ordering::Relaxed);
}

pub fn high_contrast() -> bool {
    HIGH_CONTRAST.load(Ordering::Relaxed)
}

pub fn set_reduce_motion(on: bool) {
    REDUCE_MOTION.store(on, Ordering::Relaxed);
}

pub fn reduce_motion() -> bool {
    REDUCE_MOTION.load(Ordering::Relaxed)
}

/// Scale every font size (Settings → App → Text size). 1.0 is default.
pub fn set_font_scale(scale: f32) {
    FONT_SCALE_BITS.store(scale.clamp(0.7, 1.6).to_bits(), Ordering::Relaxed);
}

pub fn font_scale() -> f32 {
    f32::from_bits(FONT_SCALE_BITS.load(Ordering::Relaxed))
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
    let scaled = (size * font_scale() * 2.0).round() / 2.0;
    FontId::new(scaled, family(w))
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
    // No time, or reduce motion: there at once (a drag follows the pointer exactly).
    let tween = ctx.data(|d| d.get_temp::<Tween>(id));
    if secs <= 0.0 || reduce_motion() {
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
    if reduce_motion() {
        return 1.0;
    }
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


#[cfg(test)]
mod tests {
    use super::*;

    fn blend(fg: Color32, bg: [f32; 3]) -> [f32; 3] {
        let [r, g, b, a] = fg.to_srgba_unmultiplied();
        let a = f32::from(a) / 255.0;
        [
            f32::from(r) / 255.0 * a + bg[0] * (1.0 - a),
            f32::from(g) / 255.0 * a + bg[1] * (1.0 - a),
            f32::from(b) / 255.0 * a + bg[2] * (1.0 - a),
        ]
    }

    fn solid(c: Color32) -> [f32; 3] {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0]
    }

    fn luminance(c: [f32; 3]) -> f32 {
        fn lin(v: f32) -> f32 {
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        }
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }

    fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
        let (l1, l2) = (luminance(a), luminance(b));
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    /// The glass palette is translucent: judge it over the solid dark base it
    /// sits on when no picture is behind it.
    fn backdrop(p: &Pal) -> [f32; 3] {
        if p.base.a() < 255 { solid(DARK.base) } else { solid(p.base) }
    }

    fn ratio(p: &Pal, fg: Color32, surface: Color32) -> f32 {
        let bg = blend(surface, backdrop(p));
        let fg = blend(fg, bg);
        contrast(fg, bg)
    }

    const PALETTES: &[(&str, &Pal)] = &[
        ("DARK", &DARK),
        ("DARK_GLASS", &DARK_GLASS),
        ("DARK_HIGH", &DARK_HIGH),
        ("LIGHT", &LIGHT),
    ];

    /// Primary copy is comfortably above WCAG AAA (7:1).
    #[test]
    fn primary_text_meets_aaa_on_every_surface() {
        for (name, p) in PALETTES {
            for (sname, s) in [
                ("base", p.base),
                ("raise", p.raise),
                ("raise2", p.raise2),
                ("control", p.control),
                ("control_h", p.control_h),
                ("sel", p.sel),
                ("seg_on", p.seg_on),
                ("well", p.well),
                ("pop", p.pop),
            ] {
                let r = ratio(p, p.text, s);
                assert!(r >= 7.0, "{name}.text on {sname} is {r:.2}:1 (need 7:1)");
            }
        }
    }

    /// Secondary copy meets WCAG AA (4.5:1) on every surface.
    #[test]
    fn secondary_text_meets_aa_on_every_surface() {
        for (name, p) in PALETTES {
            for (sname, s) in [
                ("base", p.base),
                ("raise", p.raise),
                ("raise2", p.raise2),
                ("control", p.control),
                ("control_h", p.control_h),
                ("sel", p.sel),
                ("seg_on", p.seg_on),
                ("well", p.well),
                ("pop", p.pop),
            ] {
                let r = ratio(p, p.text2, s);
                assert!(r >= 4.5, "{name}.text2 on {sname} is {r:.2}:1 (need 4.5:1)");
            }
        }
    }

    /// Tertiary hints/icons keep at least 3:1 on the main reading surfaces.
    #[test]
    fn tertiary_text_meets_ui_contrast_on_reading_surfaces() {
        for (name, p) in PALETTES {
            for (sname, s) in [
                ("base", p.base),
                ("raise", p.raise),
                ("well", p.well),
                ("pop", p.pop),
            ] {
                let r = ratio(p, p.text3, s);
                assert!(r >= 3.0, "{name}.text3 on {sname} is {r:.2}:1 (need 3:1)");
            }
        }
    }

    /// Accents and status colours stay readable as text.
    #[test]
    fn accent_and_status_text_meets_aa() {
        for (name, p) in PALETTES {
            for (tname, fg) in [
                ("primary", p.primary),
                ("warn", p.warn),
                ("danger", p.danger),
            ] {
                for (sname, s) in [("base", p.base), ("raise", p.raise), ("pop", p.pop)] {
                    let r = ratio(p, fg, s);
                    assert!(r >= 4.5, "{name}.{tname} on {sname} is {r:.2}:1 (need 4.5:1)");
                }
            }
        }
    }

    /// Text on a primary-coloured button.
    #[test]
    fn primary_button_text_is_readable() {
        for (name, p) in PALETTES {
            let bg = solid(p.primary);
            let fg = blend(p.primary_fg, bg);
            let r = contrast(fg, bg);
            assert!(r >= 4.5, "{name}.primary_fg on primary is {r:.2}:1 (need 4.5:1)");
        }
    }
}
