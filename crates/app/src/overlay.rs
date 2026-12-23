//! A small always-on-top click-through indicator for things that happen while
//! NitroClip is out of the way: clip saved, clipping/recording started, and
//! share uploads. It is a separate transparent deferred egui viewport, so it
//! shows over games and other apps and works whether or not NitroClip's main
//! window is focused (and, once the overlay window exists, while the main
//! window is hidden in the tray).
//!
//! Wayland does not let apps place always-on-top click-through windows, so the
//! feature is disabled there (the Setting says why).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, StrokeKind, ViewportBuilder, ViewportId, Vec2, vec2};

use crate::theme::{self, W};

fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of("nitroclip_overlay")
}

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
    text: String,
    at: Instant,
    duration: Duration,
}

struct Shared {
    notice: Option<Notice>,
    /// The main window's current monitor size (for top-right placement).
    monitor: (f32, f32),
}

pub struct Overlay {
    shared: Arc<Mutex<Shared>>,
}

impl Default for Overlay {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared { notice: None, monitor: (1920.0, 1080.0) })),
        }
    }
}

impl Overlay {
    /// Show a short status indicator (ignored when the Setting is off or the
    /// desktop can't do overlays).
    pub fn note(&mut self, ctx: &egui::Context, icon: &'static str, text: impl Into<String>, keep: Duration) {
        if !supported() {
            return;
        }
        let mut s = self.shared.lock().unwrap();
        let text = text.into();
        let text = if text.chars().count() > 52 {
            let mut cut: String = text.chars().take(51).collect();
            cut.push('…');
            cut
        } else {
            text
        };
        s.notice = Some(Notice { icon, text, at: Instant::now(), duration: keep });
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
            return;
        }
        let monitor = ctx
            .input(|i| i.viewport().monitor_size)
            .filter(|s| s.x > 100.0 && s.y > 100.0)
            .unwrap_or(egui::vec2(1280.0, 720.0));
        let active = {
            let mut s = self.shared.lock().unwrap();
            s.monitor = (monitor.x, monitor.y);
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
            .with_inner_size(vec2(392.0, 64.0))
            .with_position(Pos2::new((monitor.x - 392.0 - 22.0).max(8.0), 22.0));
        ctx.show_viewport_deferred(viewport_id(), builder, move |ui, _class| {
            draw(ui, &shared);
        });
    }
}

fn draw(ui: &mut egui::Ui, shared: &Arc<Mutex<Shared>>) {
    let now = Instant::now();
    let (notice, monitor) = {
        let mut s = shared.lock().unwrap();
        if let Some(n) = &s.notice
            && now.duration_since(n.at) >= n.duration
        {
            s.notice = None;
        }
        (s.notice.clone(), s.monitor)
    };
    let Some(n) = notice else {
        // Hidden transparent window when idle.
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
        return;
    };
    let elapsed = now.duration_since(n.at).as_secs_f32();
    let total = n.duration.as_secs_f32().max(0.1);
    let fade_in = (elapsed / 0.16).clamp(0.0, 1.0);
    let fade_out = ((total - elapsed) / 0.28).clamp(0.0, 1.0);
    let alpha = fade_in.min(fade_out).clamp(0.0, 1.0);
    let slide = (1.0 - fade_in) * 10.0;
    let screen = ui.max_rect();
    let w = 392.0f32.min(screen.width());
    let h = 64.0f32.min(screen.height());
    let target_x = screen.left() + (screen.width() - w).max(0.0) * 0.5;
    let target_y = screen.top() + 22.0;
    let pos = Pos2::new(target_x, target_y - slide);
    let rect = Rect::from_min_size(pos, Vec2::new(w, h));
    let _ = monitor;
    let p = ui.painter().clone();
    let bg = Color32::from_rgba_unmultiplied(11, 17, 27, (236.0 * alpha) as u8);
    let border = Color32::from_rgba_unmultiplied(134, 216, 198, (70.0 * alpha) as u8);
    let text_col = Color32::from_rgba_unmultiplied(233, 238, 245, (255.0 * alpha) as u8);
    let icon_col = Color32::from_rgba_unmultiplied(134, 216, 198, (255.0 * alpha) as u8);
    // Shadows don't composite well in a transparent window; a crisp glass pill does.
    p.rect_filled(rect, 14.0, bg);
    p.rect_stroke(rect, 14.0, Stroke::new(1.0, border), StrokeKind::Inside);
    let ix = rect.left() + 24.0;
    p.text(
        Pos2::new(ix, rect.center().y),
        Align2::LEFT_CENTER,
        n.icon,
        FontId::new(21.0, theme::fill_family()),
        icon_col,
    );
    let tx = rect.left() + 52.0;
    let max_w = rect.width() - 68.0;
    let galley = p.layout(n.text.clone(), theme::font(14.5, W::Medium), text_col, max_w);
    p.galley(Pos2::new(tx, rect.center().y - galley.size().y / 2.0), galley, text_col);
    if elapsed < total {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
}
