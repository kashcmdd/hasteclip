//! A small always-on-top click-through indicator for things that happen while
//! NitroClip is out of the way: clip saved, clipping/recording started, and
//! share uploads. It is a separate transparent deferred egui viewport, placed
//! top-left of the monitor so it shows over games and other apps whether or
//! not NitroClip's main window is focused (and, once the overlay window exists,
//! while the main window is hidden in the tray).
//!
//! Wayland does not let apps place always-on-top click-through windows, so the
//! feature is disabled there (the Setting says why).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, StrokeKind, ViewportBuilder, ViewportId, vec2};

use crate::theme::{self, W};

fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of("nitroclip_overlay")
}

/// Size of the little overlay window (top-left placement margin included).
const WIDTH: f32 = 388.0;
const HEIGHT: f32 = 76.0;
const MARGIN: f32 = 22.0;

/// Whether this desktop can place click-through always-on-top windows.
pub fn supported() -> bool {
    if cfg!(target_os = "linux") {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland"));
        !wayland
    } else {
        true
    }
}

#[derive(Clone)]
struct Notice {
    icon: &'static str,
    title: String,
    detail: Option<String>,
    at: Instant,
    duration: Duration,
}

struct Shared {
    notice: Option<Notice>,
}

pub struct Overlay {
    shared: Arc<Mutex<Shared>>,
}

impl Default for Overlay {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared { notice: None })),
        }
    }
}

fn shorten(text: impl Into<String>, max: usize) -> String {
    let text = text.into().replace(['\n', '\r', '\t'], " ");
    let text = text.trim();
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
        cut.push('…');
        cut
    }
}

impl Overlay {
    /// Show a short status indicator (ignored when the Setting is off or the
    /// desktop can't do overlays).
    pub fn note(&mut self, ctx: &egui::Context, icon: &'static str, title: impl Into<String>, detail: Option<String>, keep: Duration) {
        if !supported() {
            return;
        }
        let title = shorten(title, 34);
        let detail = detail.map(|d| shorten(d, 48)).filter(|d| !d.is_empty());
        let mut s = self.shared.lock().unwrap();
        s.notice = Some(Notice { icon, title, detail, at: Instant::now(), duration: keep });
        drop(s);
        ctx.send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Visible(true));
        ctx.request_repaint_of(viewport_id());
        ctx.request_repaint();
    }

    /// Register the overlay viewport while the app's main UI runs. Kept
    /// registered even when idle so its transparent window stays available
    /// when the main window is hidden in the tray and a new notice arrives.
    pub fn root_ui(&mut self, ctx: &egui::Context, enabled: bool) {
        if !enabled || !supported() {
            let had = self.shared.lock().unwrap().notice.take().is_some();
            if had {
                ctx.send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Visible(false));
            }
            return;
        }
        let active = {
            let mut s = self.shared.lock().unwrap();
            let now = Instant::now();
            if let Some(n) = &s.notice
                && now.duration_since(n.at) >= n.duration
            {
                s.notice = None;
            }
            s.notice.is_some()
        };
        let shared = self.shared.clone();
        let builder = ViewportBuilder::default()
            .with_title("NitroClip indicator")
            .with_visible(active)
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_mouse_passthrough(true)
            .with_taskbar(false)
            .with_active(false)
            .with_has_shadow(false)
            .with_inner_size(vec2(WIDTH, HEIGHT))
            .with_position(Pos2::new(MARGIN, MARGIN));
        ctx.show_viewport_deferred(viewport_id(), builder, move |ui, _class| {
            draw(ui, &shared);
        });
    }
}

fn draw(ui: &mut egui::Ui, shared: &Arc<Mutex<Shared>>) {
    let now = Instant::now();
    let notice = {
        let mut s = shared.lock().unwrap();
        if let Some(n) = &s.notice
            && now.duration_since(n.at) >= n.duration
        {
            s.notice = None;
        }
        s.notice.clone()
    };
    let Some(n) = notice else {
        // Hidden transparent window when idle.
        ui.ctx().send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Visible(false));
        return;
    };
    let elapsed = now.duration_since(n.at).as_secs_f32();
    let total = n.duration.as_secs_f32().max(0.1);
    let fade_in = (elapsed / 0.18).clamp(0.0, 1.0);
    let fade_out = ((total - elapsed) / 0.30).clamp(0.0, 1.0);
    let alpha = fade_in.min(fade_out).clamp(0.0, 1.0);
    // `ui.max_rect()` is this little viewport's own rect, not the monitor's:
    // the window itself is placed top-left on the monitor in `root_ui`.
    let rect = ui.max_rect();
    let p = theme::pal(ui);
    let painter = ui.painter().clone();
    let al = |c: Color32, a: f32| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a * 255.0 * alpha) as u8);
    // Crisp floating glass card: a dark body, a soft meridian border and an
    // icon tile, so it reads over bright games as well as dark windows.
    painter.rect_filled(rect, 16.0, al(p.raise, 0.97));
    painter.rect_stroke(rect, 16.0, Stroke::new(1.0, al(p.primary, 0.34)), StrokeKind::Inside);
    painter.rect_stroke(rect.shrink(1.0), 15.0, Stroke::new(1.0, al(p.text, 0.05)), StrokeKind::Inside);
    let slide = (1.0 - fade_in) * 8.0;
    let tile = Rect::from_min_size(Pos2::new(rect.left() + 16.0 - slide, rect.center().y - 20.0), vec2(40.0, 40.0));
    painter.rect_filled(tile, 11.0, al(p.primary, 0.14));
    painter.rect_stroke(tile, 11.0, Stroke::new(1.0, al(p.primary, 0.34)), StrokeKind::Inside);
    painter.text(tile.center(), Align2::CENTER_CENTER, n.icon, FontId::new(21.0, theme::fill_family()), al(p.primary, 1.0));
    let tx = rect.left() + 70.0 - slide;
    let max_w = rect.width() - 70.0 - 20.0;
    if let Some(detail) = &n.detail {
        painter.text(
            Pos2::new(tx, rect.center().y - 11.0),
            Align2::LEFT_CENTER,
            n.title.as_str(),
            theme::font(15.0, W::Semibold),
            al(p.text, 1.0),
        );
        let color = al(p.text2, 0.95);
        let galley = painter.layout(detail.clone(), theme::font(12.5, W::Regular), color, max_w);
        painter.galley(Pos2::new(tx, rect.center().y + 11.0 - galley.size().y / 2.0), galley, color);
    } else {
        painter.text(
            Pos2::new(tx, rect.center().y),
            Align2::LEFT_CENTER,
            n.title.as_str(),
            theme::font(15.5, W::Semibold),
            al(p.text, 1.0),
        );
    }
    if elapsed < total {
        ui.ctx().request_repaint_after_for(Duration::from_millis(16), viewport_id());
    }
}
