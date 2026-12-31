//! The Settings page: a panel of panes on the left, as Clips has its games,
//! and the chosen pane's settings beside it. Panes are grouped by what you're
//! trying to do rather than by codec jargon, and a pane's settings come in
//! groups under headings, each short enough to take in at once (Video's:
//! the picture's size, its motion, the file, and how it's captured).
//! Changes apply (and save) immediately; there's no Save button.
//!
//! Each setting is a row: what it is (and a line on why you'd change it) on the
//! left, the control on the right. In a narrow window the control moves under
//! its label, and the panes move into a menu on the heading. The search looks
//! through every pane: what it finds shows under its group's name, and the
//! panel dims the panes with nothing found. Things that reset or remove come
//! last on their pane.

use crate::ui_kit::Dismissed as _;
use egui::{Align2, FontId, Pos2, Rect, vec2};

use crate::settings::{self, Container, Encoder, OutputResolution, ShortcutAction, StreamDestination, StreamService};
use crate::theme::{self, W, icon};
use crate::ui_kit::{self, Btn, Choice, ChoiceField, Chosen, Item, Kind, Preset, Row, Seg, ValueField};
use crate::{App, Page, reveal_label, shortcuts};

/// Replay lengths offered as one-click choices (seconds).
pub(crate) const REPLAY_CHOICES: [u32; 8] = [15, 30, 60, 120, 300, 600, 1200, 1800];
/// The lengths a Save clip shortcut offers besides all that's kept (seconds).
const CLIP_LENGTHS: [u32; 7] = [15, 30, 60, 120, 300, 600, 1800];
/// The settings column's width.
const COLUMN: f32 = 680.0;

/// A pane of Settings, as the panel lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Pane {
    #[default]
    Clipping,
    Video,
    /// Going live: where to, and the stream's picture (where it's here:
    /// `capture::STREAMING`).
    Streaming,
    Clips,
    Shortcuts,
    #[cfg(target_os = "macos")]
    Permissions,
    App,
}

impl Pane {
    #[cfg(target_os = "macos")]
    pub(crate) const ALL: [Pane; 7] = [Pane::Clipping, Pane::Video, Pane::Streaming, Pane::Clips, Pane::Shortcuts, Pane::Permissions, Pane::App];
    #[cfg(not(target_os = "macos"))]
    pub(crate) const ALL: [Pane; 6] = [Pane::Clipping, Pane::Video, Pane::Streaming, Pane::Clips, Pane::Shortcuts, Pane::App];

    /// The panes there are here (Streaming only where it streams).
    pub(crate) fn here() -> impl Iterator<Item = Pane> {
        Self::ALL.into_iter().filter(|p| *p != Pane::Streaming || capture::STREAMING)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Pane::Clipping => "Clipping",
            Pane::Video => "Video",
            Pane::Streaming => "Streaming",
            Pane::Clips => "Clips",
            Pane::Shortcuts => "Shortcuts",
            #[cfg(target_os = "macos")]
            Pane::Permissions => "Permissions",
            Pane::App => "App",
        }
    }

    /// Its icon in the panel (filled, as the library's are).
    fn icon(self) -> &'static str {
        use egui_phosphor::fill as f;
        match self {
            Pane::Clipping => f::TIMER,
            Pane::Video => f::VIDEO_CAMERA,
            Pane::Streaming => f::BROADCAST,
            Pane::Clips => f::FOLDER_SIMPLE,
            Pane::Shortcuts => f::KEY,
            #[cfg(target_os = "macos")]
            Pane::Permissions => f::SHIELD_CHECK,
            Pane::App => f::PALETTE,
        }
    }

    /// Its groups, top to bottom: the first goes by the pane's name (on
    /// the heading), the others under their own.
    fn groups(self) -> &'static [&'static str] {
        match self {
            Pane::Clipping => &["Clipping", "Saved sound", "Voice"],
            Pane::Video => &["Video", "Motion", "File", "Capture", "Profiles"],
            Pane::Streaming => &["Streaming"],
            Pane::Clips => &["Clips", "Screenshots"],
            Pane::Shortcuts => &["Shortcuts"],
            #[cfg(target_os = "macos")]
            Pane::Permissions => &["Permissions"],
            Pane::App => &["App", "About"],
        }
    }
}

/// A game profile open in the edit dialog.
pub(crate) struct ProfileEdit {
    pub game: String,
    pub draft: settings::GameProfile,
    pub is_new: bool,
}

/// A group's rows, filtered by the search: each row says its words, and the
/// group shows only matching rows.
pub(crate) struct Filter {
    q: String,
}

impl Filter {
    pub(crate) fn shows(&self, words: &[&str]) -> bool {
        self.q.is_empty() || words.iter().any(|w| w.to_lowercase().contains(&self.q))
    }
}

/// Whether a group has rows the search finds (with nothing typed, whether
/// it's on this system at all).
fn group_matches(name: &str, f: &Filter) -> bool {
    match name {
        "Clipping" => f.shows(&["clip length", "replay buffer duration", "start clipping when hasteclip opens", "auto start", "memory"]) || f.shows(STEAM_WORDS),
        "Video" => f.shows(RESOLUTION_WORDS) || f.shows(SHAPE_WORDS),
        "Motion" => f.shows(FPS_WORDS) || capture::frame_blending() && f.shows(BLEND_WORDS),
        "File" => f.shows(CODEC_WORDS) || f.shows(QUALITY_WORDS) || f.shows(ENCODER_WORDS) || f.shows(FORMAT_WORDS),
        "Capture" => SCREEN_CAPTURE && f.shows(SCREEN_CAPTURE_WORDS),
        "Profiles" => f.shows(&["profiles", "profile", "per-game", "per game", "game settings", "game recording", "overrides", "audio mix"]),
        "Streaming" => capture::STREAMING && f.shows(STREAM_WORDS),
        "Clips" => f.shows(&["clips folder", "location", "directory", "folder per game", "delete", "trash", "permanently", "output", "recycle", "bin"]),
        "Screenshots" => capture::SCREENSHOTS && f.shows(&["screenshots", "take a screenshot", "shortcut", "hotkey", "format", "png", "jpg", "jpeg", "copy", "clipboard", "paste", "keyboard"]),
        "Saved sound" => f.shows(&["play a sound when a clip is saved", "sound", "volume", "record the sound", "in clip", "add your own"]),
        "Shortcuts" => f.shows(&["shortcuts", "hotkey", "keyboard", "save clip", "take a screenshot", "start or stop clipping", "start or stop recording", "fullscreen games", "input monitoring", "permission", "system settings", "shortcuts app", "desktop action", "desktop actions", "automation", "url", "web link", "web links", "command line"]),
        #[cfg(target_os = "macos")]
        "Permissions" => crate::setup::Need::ALL.iter().any(|n| f.shows(n.words()) || f.shows(&[n.label()])) || f.shows(&["permissions", "privacy", "allow"]),
        "Voice" => f.shows(&["save by voice", "hasteclip that", "speech", "command", "voice samples", "review", "keep", "improve", "nitro clip", "nitro screenshot", "nitro wake", "wake phrase", "voice commands"]),
        "App" => f.shows(&["appearance", "theme", "dark", "light", "system", "background", "wallpaper", "image", "picture", "dim", "dimming", "readability", "contrast", "scale", "text size", "font", "motion", "animation", "accessibility", "language", "localization", "localisation", "spanish", "español", "open at login", "autostart", "startup", "start with", "start in the tray", "start in the menu bar", "start minimized", "start minimised", "closing the window", "tray", "menu bar", "quit", "discord", "activity", "rich presence", "notifications", "overlay", "on-screen", "indicator"]),
        "About" => f.shows(&["update", "version", "what's new", "changelog", "release history", "show what's new", "license", "licence", "about", "source code", "copyright", "open source", "reset", "defaults", "diagnostics", "diagnostic", "bundle", "logs", "log zip", "crash", "report", "export"]),
        _ => false,
    }
}

impl App {
    /// Settings at `pane`, as the panel opens it: the search cleared.
    pub(crate) fn open_settings(&mut self, pane: Pane) {
        self.page = Page::Settings;
        self.settings_pane = pane;
        self.settings_query.clear();
    }

    pub(crate) fn settings_page(&mut self, ui: &mut egui::Ui) {
        // ⌘F: search.
        if !ui_kit::overlay_open(ui.ctx()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            ui.memory_mut(|m| m.request_focus(egui::Id::new("settings_search")));
        }
        let f = Filter { q: self.settings_query.trim().to_lowercase() };
        let searching = !f.q.is_empty();
        // The panel where Clips has its own, from the rail's edge (the
        // page's margin is inside it); the pane beside it.
        let full = ui.max_rect();
        let wide = full.width() >= crate::library_view::PANEL_FROM;
        let edge = full.left() - ui_kit::PAGE_MARGIN as f32;
        let panel = Rect::from_min_max(Pos2::new(edge, full.top()), Pos2::new(edge + crate::library_view::PANEL_W, full.bottom()));
        let page = Rect::from_min_max(Pos2::new(if wide { panel.right() + 24.0 } else { full.left() }, full.top()), full.max);
        let mut page_ui = ui.new_child(egui::UiBuilder::new().max_rect(page).layout(egui::Layout::top_down(egui::Align::Min)));
        self.settings_head(&mut page_ui, wide, searching);
        ui_kit::arrive(&mut page_ui, |ui| self.settings_content(ui, &f));
        if wide {
            let mut panel_ui = ui.new_child(egui::UiBuilder::new().max_rect(panel).layout(egui::Layout::top_down(egui::Align::Min)));
            self.settings_panel(&mut panel_ui, &f);
        }
        self.confirm_delete_permanently_dialog(ui.ctx());
        self.reset_dialog(ui.ctx());
    }

    /// The panel: the title and search, then the card of panes. While
    /// searching, none is chosen and those with nothing found are dimmed.
    fn settings_panel(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let p = theme::pal(ui);
        let rect = ui.max_rect();
        if !crate::background::paint_surface(ui.ctx(), ui.painter(), rect, 0.0, p.base) {
            ui.painter().rect_filled(rect, 0, p.base);
        }
        // As the library's: the card's rows line up with the page title,
        // the same gap below the card as beside it.
        let side = ui_kit::PAGE_MARGIN as f32 - 10.0;
        let inner = Rect::from_min_max(rect.min + vec2(side, 0.0), rect.max - vec2(0.0, side));
        let head = Rect::from_min_size(inner.min, vec2(inner.width(), crate::shell::HEAD_H));
        crate::shell::drag_window_area(ui, Rect::from_min_size(head.min, vec2(70.0, head.height())), "settings_panel_head");
        let title_x = rect.left() + ui_kit::PAGE_MARGIN as f32;
        let mut hui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(Pos2::new(title_x, head.top()), head.max)).layout(egui::Layout::left_to_right(egui::Align::Center)));
        hui.label(theme::text("Settings", 20.0, W::Semibold).color(p.text));
        hui.add_space(6.0);
        hui.allocate_ui(vec2(ui_kit::SEARCH_W.min(hui.available_width()), ui_kit::CONTROL_H), |ui| crate::library_view::search_field(ui, "settings_search", &mut self.settings_query, "Search"));
        let card = Rect::from_min_max(Pos2::new(inner.left(), head.bottom()), inner.max);
        if !crate::background::paint_surface(ui.ctx(), ui.painter(), card, ui_kit::CARD_RADIUS as f32, p.raise) {
            ui.painter().rect_filled(card, ui_kit::CARD_RADIUS, p.raise);
        }
        let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(card.shrink(6.0)).layout(egui::Layout::top_down(egui::Align::Min)));
        cui.spacing_mut().item_spacing.y = 2.0;
        let searching = !f.q.is_empty();
        let locked = self.locked_while();
        for pane in Pane::here() {
            let chosen = !searching && self.settings_pane == pane;
            let found = searching.then(|| pane.groups().iter().any(|g| group_matches(g, f)));
            let lock = if pane == Pane::Video { locked.as_deref() } else { None };
            if pane_row(&mut cui, pane, chosen, found, lock).clicked() {
                self.open_settings(pane);
            }
        }
    }

    /// The heading beside the panel: the pane's name (Video's says it's
    /// locked while capturing), or Results while searching. Narrow, the panes
    /// are in a menu on it, beside the search.
    fn settings_head(&mut self, ui: &mut egui::Ui, wide: bool, searching: bool) {
        self.page_head_folding(ui, "", |app, ui, tight| {
            let p = theme::pal(ui);
            let title = if searching { "Results" } else { app.settings_pane.label() };
            if wide {
                ui.label(theme::text(title, 15.0, W::Semibold).color(p.text));
            } else {
                app.pane_menu(ui, title);
                ui.allocate_ui(vec2(ui_kit::SEARCH_W.min(ui.available_width()), ui_kit::CONTROL_H), |ui| crate::library_view::search_field(ui, "settings_search", &mut app.settings_query, "Search"));
            }
            if !searching && app.settings_pane == Pane::Video {
                app.video_lock(ui, tight);
            }
        });
    }

    /// The panes in a menu on the heading, when the window is too narrow for
    /// the panel.
    fn pane_menu(&mut self, ui: &mut egui::Ui, title: &str) {
        let r = Btn::ghost(title).trail(icon::CARET_DOWN).id("settings_pane_menu").show(ui);
        let searching = !self.settings_query.trim().is_empty();
        let mut picked = None;
        ui_kit::menu_popup(&r, true, 200.0, |ui| {
            for pane in Pane::here() {
                if Item::new(pane.label()).check(!searching && self.settings_pane == pane).show(ui).clicked() {
                    picked = Some(pane);
                }
            }
        });
        if let Some(pane) = picked {
            self.open_settings(pane);
        }
    }

    /// The pane's groups, or what the search finds in every pane, each group
    /// under its name.
    fn settings_content(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let searching = !f.q.is_empty();
        // Each pane keeps its place, and the results theirs.
        let id = if searching { "settings_results".to_owned() } else { format!("settings_{}", self.settings_pane.label()) };
        ui_kit::scroll(ui, &id, |ui| {
            let width = ui.available_width().min(COLUMN);
            ui.vertical(|ui| {
                ui.set_width(width);
                if searching {
                    let found: Vec<&str> = Pane::here().flat_map(|p| p.groups().iter().copied()).filter(|g| group_matches(g, f)).collect();
                    // Video's lock by the first of its groups found, as on its pane's heading.
                    let locked_at = found.iter().position(|g| Pane::Video.groups().contains(g));
                    for (i, name) in found.iter().enumerate() {
                        self.group_head(ui, name, i == 0, locked_at == Some(i));
                        self.settings_group(ui, name, f);
                    }
                    if found.is_empty() {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            let p = theme::pal(ui);
                            ui.label(theme::text(format!("No settings match “{}”", self.settings_query.trim()), 15.0, W::Semibold).color(p.text));
                            ui.add_space(4.0);
                            ui.label(theme::text("Try a word like frame rate, folder or shortcut.", 13.5, W::Regular).color(p.text3));
                        });
                    }
                } else {
                    ui_kit::gap(ui, 4.0);
                    for (i, name) in self.settings_pane.groups().iter().filter(|g| group_matches(g, f)).enumerate() {
                        if i > 0 {
                            self.group_head(ui, name, false, false);
                        }
                        self.settings_group(ui, name, f);
                    }
                }
                ui.add_space(28.0);
            });
        });
    }

    /// One group's rows, filtered by the search.
    fn settings_group(&mut self, ui: &mut egui::Ui, name: &str, f: &Filter) {
        match name {
            "Clipping" => self.clipping_group(ui, f),
            "Video" => self.video_group(ui, f),
            "Motion" => self.motion_group(ui, f),
            "File" => self.file_group(ui, f),
            "Capture" => self.capture_group(ui, f),
            "Profiles" => self.profiles_group(ui, f),
            "Streaming" => self.streaming_group(ui, f),
            "Clips" => self.clips_group(ui, f),
            "Screenshots" => self.screenshots_group(ui, f),
            "Saved sound" => self.sound_group(ui, f),
            "Shortcuts" => self.shortcuts_group(ui, f),
            #[cfg(target_os = "macos")]
            "Permissions" => self.permissions_group(ui, f),
            "Voice" => self.voice_group(ui, f),
            "App" => self.app_group(ui, f),
            "About" => self.about_group(ui, f),
            _ => {}
        }
    }

    /// A group's heading (a pane's first group has the pane's own). `lock`:
    /// Video's lock beside it, saying why.
    fn group_head(&mut self, ui: &mut egui::Ui, name: &str, first: bool, lock: bool) {
        ui_kit::section_head(ui, name, first, |ui| {
            if lock {
                self.video_lock(ui, false);
            }
        });
    }

    /// Video's settings are fixed when capture starts: while capturing, by
    /// its name, the lock and why (`tight`: the lock, why on hover). Stopping
    /// is the clipping bar's, not here too.
    fn video_lock(&self, ui: &mut egui::Ui, tight: bool) {
        let Some(why) = self.locked_while() else { return };
        let p = theme::pal(ui);
        ui.add_space(4.0);
        if tight {
            ui.label(theme::ic(icon::LOCK_SIMPLE, 13.0).color(p.text3)).on_hover_text(why);
        } else {
            ui.label(theme::text(format!("{}  {why}", icon::LOCK_SIMPLE), 12.5, W::Regular).color(p.text3));
        }
    }

    /// "Locked while clipping" (or recording, or streaming), while a
    /// setting fixed at capture start can't change.
    fn locked_while(&self) -> Option<String> {
        (!self.rec_state.idle()).then(|| format!("Locked while {}", self.rec_state.words()))
    }

    /// Why a setting fixed at capture start is locked now, if it is.
    fn lock(&self) -> Option<String> {
        (!self.rec_state.idle()).then(|| format!("Stop {} to change this", self.rec_state.words()))
    }

    /// Frame blending's lock: none where it changes while capturing (it's
    /// taken up at the next frame), else as the rest of Video's.
    fn blend_lock(&self) -> Option<String> {
        if capture::BLEND_WHILE_CAPTURING { None } else { self.lock() }
    }

    fn clipping_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let bytes = self.estimated_bytes(self.settings.replay_seconds as f64);
        let heavy = capture::total_memory().is_some_and(|t| bytes > t as f64 / 4.0);
        let note = format!("Save clip keeps the last {}. About {} in memory.", length_words(self.settings.replay_seconds), human_bytes(bytes));
        let note = if heavy { format!("{note} That's over a quarter of this computer's memory: games may slow down.") } else { note };
        ui_kit::list(ui, "clipping", |l| {
            if f.shows(&["clip length", "replay buffer duration", "memory"]) {
                l.row(Row::new("Clip length").tip("Clip length", "How far back Save clip reaches. While clipping, that much is kept in memory, so a longer or sharper clip uses more of it.").note(note).warn(heavy), |ui| {
                    self.length_field(ui);
                });
            }
            if f.shows(&["start clipping when hasteclip opens", "auto start"]) {
                l.row(Row::new("Start clipping when NitroClip opens"), |ui| ui_kit::switch(ui, &mut self.settings.auto_start_buffer));
            }
            if f.shows(STEAM_WORDS) {
                let (note, warn) = self.steam_note();
                l.row(Row::new("Pause while Steam records").tip("Pause while Steam records", STEAM_TIP).note(note).warn(warn).go(warn.then_some("Open Steam settings")), |ui| ui_kit::switch(ui, &mut self.settings.pause_for_steam));
            }
        });
        if ui_kit::take_row_go(ui.ctx(), "Pause while Steam records") {
            open_steam_settings();
        }
    }

    /// Pause while Steam records' note and whether it's a problem: what Steam
    /// is recording now, or what its Game Recording is set to.
    fn steam_note(&self) -> (String, bool) {
        use crate::steam_recording::Mode;
        let mode = self.steam.mode();
        if let Some(r) = self.steam.recording() {
            let game = r.game.unwrap_or_else(|| "a game".into());
            return (if self.steam_pause.paused() { format!("Steam is recording {game}, so clipping is paused") } else { format!("Steam is recording {game}") }, false);
        }
        match mode {
            None => (String::new(), false),
            Some(Mode::NoSteam) => ("Steam isn't installed".into(), false),
            Some(Mode::Off) => ("Steam's Game Recording is off".into(), self.settings.pause_for_steam),
            Some(Mode::Background) => ("Steam records in the background".into(), false),
            Some(Mode::Manual) => ("Steam records when you start it".into(), false),
        }
    }

    /// Video's first group: the picture's size and shape.
    fn video_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let lock = self.lock();
        let size = self.recorded_size();
        let native = capture::frame_size(&self.video_source(), capture::VideoSize { shape: self.settings.capture_shape(), ..Default::default() });
        let screen = capture::frame_size(&self.video_source(), Default::default());
        let res_note = match (size, native) {
            // A custom size: its boxes say it.
            _ if self.settings.resolution.exact().is_some() => String::new(),
            (Some((w, h)), Some((nw, nh))) if self.settings.resolution.short_side().is_some_and(|t| t > nw.min(nh)) => format!("Records at {w}×{h}: your display's size, it isn't made bigger"),
            (Some((w, h)), _) => format!("Records at {w}×{h}"),
            _ => String::new(),
        };
        let mut locked_click = false;
        ui_kit::list(ui, "video", |l| {
            if f.shows(RESOLUTION_WORDS) {
                let (_, c) = l.row(Row::new("Resolution").tip("Resolution", RESOLUTION_TIP).note(res_note.clone()).locked(lock.clone()), |ui| self.resolution_field(ui));
                locked_click |= c;
            }
            // What Fit, Fill or Stretch does to the screen, said, and where
            // that's changed: how it sits in the video is the screen's, on
            // Sources. In the screen's own shape, for when it changes.
            if f.shows(SHAPE_WORDS) {
                let placed = self.settings.screen.placed.is_some();
                let what = if self.settings.screen_placement().crop.is_some() { "crop" } else { "screen" };
                let framing = (!placed).then_some(self.settings.framing);
                let apps = matches!(self.settings.capture, settings::CaptureTarget::Apps { .. });
                // The video's shape: one of its own, else the screen's.
                let own = self.settings.capture_shape();
                let video = own.or_else(|| screen.map(|(w, h)| capture::Shape { w, h, framing: capture::Framing::Fill }));
                let shaped = video.zip(self.screen_picture());
                let note = match shaped {
                    Some((shape, size)) if own.is_none() && same_shape(shape, size) => changed_shape_note(framing, apps),
                    Some((shape, size)) => framing_note(framing, shape, size, what),
                    None => String::new(),
                };
                let go = shaped.is_some_and(|(shape, size)| own.is_none() || !same_shape(shape, size)).then_some(SHAPE_GO);
                let (_, c) = l.row(Row::new("Aspect ratio").tip("Aspect ratio", SHAPE_TIP).note(note).go(go).locked(lock.clone()), |ui| self.shape_field(ui, screen));
                locked_click |= c;
                if ui_kit::take_row_go(l.ui.ctx(), "Aspect ratio") {
                    self.show_screen_card();
                }
            }
        });
        self.say_locked(locked_click, lock);
    }

    /// The video's size and frame rate, as this page's Video pane has them:
    /// the Sources page's video dialog shows them (the size over its
    /// preview opens it).
    /// Frame blending stays here.
    pub(crate) fn video_size_rows(&mut self, ui: &mut egui::Ui) {
        let all = Filter { q: String::new() };
        self.video_group(ui, &all);
        ui_kit::gap(ui, 8.0);
        let lock = self.lock();
        let mut locked_click = false;
        ui_kit::list(ui, "scene_fps", |l| {
            let (_, c) = l.row(Row::new("Frame rate").locked(lock.clone()), |ui| self.fps_field(ui));
            locked_click |= c;
        });
        self.say_locked(locked_click, lock);
    }

    /// Video's motion: the frame rate, and frame blending's motion blur
    /// made from faster captures than it.
    fn motion_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let lock = self.lock();
        let blend_lock = self.blend_lock();
        let max_blend = capture::max_blend_rate(&self.video_source());
        let blends = settings::blend_choices(self.settings.fps, max_blend);
        let samples = self.settings.blend_samples();
        let blend_note = if samples > 1 && !self.rec_state.idle() && capture::BLEND_WHILE_CAPTURING {
            format!("Captured at {} fps, blended down to {}. Changes take effect at once", self.settings.fps * samples, self.settings.fps)
        } else if samples > 1 {
            format!("Captured at {} fps, blended down to {}", self.settings.fps * samples, self.settings.fps)
        } else if blends.is_empty() {
            max_blend.map_or(String::new(), |hz| format!("Your display shows {hz} pictures a second: blending needs {} fps or less", hz / 2))
        } else {
            String::new()
        };
        let fps_note = max_blend.filter(|hz| self.settings.fps > *hz).map_or(String::new(), |hz| format!("More than your display shows ({hz} Hz). Fine for games running faster."));
        let mut locked_click = false;
        ui_kit::list(ui, "video_motion", |l| {
            if f.shows(FPS_WORDS) {
                let (_, c) = l.row(Row::new("Frame rate").note(fps_note.clone()).locked(lock.clone()), |ui| self.fps_field(ui));
                locked_click |= c;
            }
            if capture::frame_blending() && f.shows(BLEND_WORDS) {
                let (_, c) = l.row(Row::new("Frame blending").tip("Frame blending", "Captures faster than the frame rate and averages the pictures into each frame, for smooth motion like motion blur. It goes into clips, recordings and the stream alike. On macOS and Linux, up to your display's refresh rate.").note(blend_note.clone()).locked(blend_lock.clone()), |ui| self.blend_field(ui, &blends));
                locked_click |= c;
                let on = samples > 1;
                l.well("blend_well", on, |l| {
                    let (_, c) = l.row(Row::new("Blend").tip("Blend", BLEND_TIP).kid().locked(blend_lock.clone()), |ui| {
                        if let Some(s) = blend_shape_field(ui, self.settings.blend_shape) {
                            self.settings.blend_shape = s;
                        }
                    });
                    locked_click |= c;
                });
            }
        });
        self.say_locked(locked_click, lock);
    }

    /// Video's file: codec, how much detail it keeps (and so how big it is), what
    /// encodes it, and its format.
    fn file_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let lock = self.lock();
        // Found out at start, off this thread: until then, the choice as it is.
        let av1 = capture::av1_support_now();
        let mut locked_click = false;
        ui_kit::list(ui, "video_file", |l| {
            // Not on macOS: no Mac encodes AV1 (VideoToolbox has none), so
            // recordings there are H.264 and there's nothing to pick. AV1
            // clips from other computers still play and export.
            if capture::AV1_RECORDING && f.shows(CODEC_WORDS) {
                let (note, warn) = codec_note(self.settings.codec, self.settings.encoder, av1);
                let row = Row::new("Video codec")
                    .tip(
                        "Video codec",
                        "H.264 plays in every app and browser. AV1 keeps the same detail in smaller files on newer graphics cards (RTX 40-series, RX 7000-series, Intel Arc). Live streams always use H.264.",
                    )
                    .note(note)
                    .warn(warn)
                    .locked(lock.clone());
                let (_, c) = l.row(row, |ui| {
                    let chosen = usize::from(self.settings.codec == settings::VideoCodec::Av1);
                    let opts = [Seg::from("H.264"), Seg::from("AV1")];
                    // AV1 can be picked where something here records it; set
                    // where nothing does (settings brought from another
                    // computer), H.264 can be picked back (the note says why).
                    let can = av1.is_some_and(|a| a.any()) || self.settings.codec == settings::VideoCodec::Av1;
                    if let Some(i) = ui_kit::segmented_opts(ui, "video_codec", &opts, chosen, None, ui.is_enabled() && can) {
                        let next = if i == 0 { settings::VideoCodec::H264 } else { settings::VideoCodec::Av1 };
                        if next != self.settings.codec {
                            let old_rec = self.recommended_mbps();
                            self.settings.codec = next;
                            let new_rec = self.recommended_mbps();
                            self.settings.video_bitrate_mbps = carry_over_preset_mbps(self.settings.video_bitrate_mbps, old_rec, new_rec);
                        }
                    }
                });
                locked_click |= c;
            }
            if f.shows(QUALITY_WORDS) {
                let per_min = human_bytes(self.estimated_bytes(60.0));
                let rec = self.recommended_mbps();
                let preset = rec.and_then(|r| preset_index(self.settings.video_bitrate_mbps, r));
                let kept = crate::settings_ui::length_words(self.settings.replay_seconds);
                let per_clip = human_bytes(self.estimated_bytes(f64::from(self.settings.replay_seconds)));
                let quality_note = format!(
                    "{}about {per_min} per minute on disk ({per_clip} for a {kept} clip)",
                    if preset.is_some() { "" } else { "Your own bitrate, " }
                );
                let (_, c) = l.row(Row::new("Quality").tip("Quality", "How much detail each second gets. Fast motion needs more, and files grow with it. Balanced looks good in fast motion at this size and frame rate. The same bitrate decides how big recordings and saved clips are on disk.").note(quality_note).locked(lock.clone()), |ui| self.quality_field(ui, rec, preset));
                locked_click |= c;
            }
            if f.shows(ENCODER_WORDS) {
                let (_, c) = l.row(Row::new("Encoder").tip("Encoder", "Hardware encoding barely affects your game's frame rate. Software is slower and uses the CPU.").locked(lock.clone()), |ui| {
                    let r = ui_kit::select(ui, self.settings.encoder.label(), 150.0);
                    ui_kit::menu_popup(&r, false, 260.0, |ui| {
                        for e in [Encoder::Auto, Encoder::Hardware, Encoder::Software] {
                            if Item::new(e.label()).check(self.settings.encoder == e).show(ui).clicked() {
                                self.settings.encoder = e;
                            }
                        }
                    });
                });
                locked_click |= c;
            }
            if f.shows(FORMAT_WORDS) {
                // MP4 while recordings are AV1 (ffmpeg writes no AV1 into
                // MOV); the format chosen is kept for H.264.
                let av1_locked = self.recording_codec() == settings::VideoCodec::Av1;
                let mut row = Row::new("File format").tip("File format", "MP4 plays everywhere. MOV is for QuickTime and Final Cut.").locked(lock.clone());
                if av1_locked {
                    row = row.note("AV1 recordings are saved as MP4");
                }
                let (_, c) = l.row(row, |ui| {
                    let chosen = if av1_locked { 0 } else { usize::from(self.settings.container == Container::Mov) };
                    if let Some(i) = ui_kit::segmented_opts(ui, "container", &[Seg::from("MP4"), Seg::from("MOV")], chosen, None, ui.is_enabled() && !av1_locked) {
                        self.settings.container = if i == 0 { Container::Mp4 } else { Container::Mov };
                    }
                });
                locked_click |= c;
            }
        });
        self.say_locked(locked_click, lock);
    }

    /// How the screen's captured (Windows). Game capture is the Screen
    /// source's own (its settings, on the Sources page).
    fn capture_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let lock = self.lock();
        let mut locked_click = false;
        ui_kit::list(ui, "video_capture", |l| {
            if SCREEN_CAPTURE && f.shows(SCREEN_CAPTURE_WORDS) {
                let apps = matches!(self.settings.capture, settings::CaptureTarget::Apps { .. });
                let (note, warn) = screen_capture_note(self.settings.screen_capture, apps, capture::screen_capture_in_use(), capture::screen_capture_auto_duplicates());
                let (_, c) = l.row(Row::new("Screen capture").tip("Screen capture", SCREEN_CAPTURE_TIP).note(note).warn(warn).locked(lock.clone()), |ui| {
                    let r = ui_kit::select(ui, self.settings.screen_capture.label(), 150.0);
                    ui_kit::menu_popup(&r, false, 260.0, |ui| {
                        for m in settings::ScreenCapture::ALL {
                            if Item::new(m.label()).check(self.settings.screen_capture == m).show(ui).clicked() {
                                self.settings.screen_capture = m;
                            }
                        }
                    });
                });
                locked_click |= c;
            }
        });
        self.say_locked(locked_click, lock);
    }

    /// Where Go live streams to: each place with its stream key (dots
    /// unless shown), on or off, and what it's sent (its own size, frame
    /// rate and bitrate: Twitch takes less than YouTube), then adding one.
    /// Locked while live: what the stream was started with stays.
    /// Per-game recording profiles: overrides for resolution, frame rate,
    /// bitrate and the audio mix, applied when capture starts with that game
    /// detected.
    fn profiles_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        if !f.shows(&["profiles", "profile", "per-game", "per game", "game settings", "game recording", "overrides", "audio mix", "fps", "bitrate", "resolution", "mic", "desktop"]) {
            return;
        }
        let mut profiles: Vec<(String, settings::GameProfile)> = self.settings.game_profiles.iter().map(|(k, p)| (k.clone(), p.clone())).collect();
        profiles.sort_by_key(|(k, _)| k.to_lowercase());
        let mut games = self.profile_games();
        games.sort_by_key(|g| g.to_lowercase());
        games.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        if self.profile_add_game.is_empty() || !games.iter().any(|g| g.eq_ignore_ascii_case(&self.profile_add_game)) {
            self.profile_add_game = games.first().cloned().unwrap_or_default();
        }
        let mut chosen_game = self.profile_add_game.clone();
        let mut open: Option<(String, settings::GameProfile, bool)> = None;
        let mut remove: Option<String> = None;
        ui_kit::list(ui, "game_profiles", |l| {
            if profiles.is_empty() {
                l.row(
                    Row::new("Per-game profiles")
                        .tip("Per-game profiles", "Give a game its own resolution, frame rate, bitrate and audio mix. The profile applies the next time clipping or recording starts while that game is detected; the master clip stays untouched.")
                        .note("No game profiles yet. Add one to use its own video or audio settings for that game."),
                    |_| {},
                );
            }
            for (name, profile) in &profiles {
                l.row(Row::new(name).note(profile.summary()), |ui| {
                    if Btn::ghost("Edit").small().show(ui).clicked() {
                        open = Some((name.clone(), profile.clone(), false));
                    }
                    if Btn::new(Kind::DangerText, "Remove").small().tip("Remove this game's profile").show(ui).clicked() {
                        remove = Some(name.clone());
                    }
                });
            }
            if !games.is_empty() {
                let current_has = self.settings.game_profile(&chosen_game).is_some();
                let note = format!("Overrides apply when clipping or recording starts with {} detected", chosen_game);
                l.row(Row::new("Add a game profile").tip("Add a game profile", "Choose a game from your library or the game detected now, then set the resolution, frame rate, bitrate and/or audio mix for it.").note(note), |ui| {
                    let choices = games.iter().map(|g| Choice::new(g.clone())).collect();
                    let field = ChoiceField { id: "game_profile_pick", choices, custom: None, width: 180.0 };
                    let now = games.iter().position(|g| g.eq_ignore_ascii_case(&chosen_game)).or(Some(0));
                    if let Some(Chosen::Choice(i)) = field.show(ui, now, 0)
                        && let Some(game) = games.get(i)
                    {
                        chosen_game = game.clone();
                    }
                    let label = if current_has { "Edit profile" } else { "Add profile" };
                    if Btn::normal(label).small().show(ui).clicked() {
                        let existing = self.settings.game_profile(&chosen_game).cloned();
                        let is_new = existing.is_none();
                        open = Some((chosen_game.clone(), existing.unwrap_or_default(), is_new));
                    }
                });
            } else {
                l.row(Row::new("Add a game profile").note("Save a clip or start a game, then come back here to choose it."), |_| {});
            }
        });
        self.profile_add_game = chosen_game;
        if let Some((game, draft, is_new)) = open {
            self.profile_edit = Some(ProfileEdit { game, draft, is_new });
        }
        if let Some(name) = remove {
            self.settings.remove_game_profile(&name);
        }
    }

    /// Games offered for a profile: library folders, detected game, and any
    /// existing profile keys.
    fn profile_games(&self) -> Vec<String> {
        let mut games: Vec<String> = Vec::new();
        for clip in &self.clips {
            if let Some(folder) = clip.folder.as_deref().filter(|f| *f != crate::clips::DESKTOP)
                && !games.iter().any(|g| g.eq_ignore_ascii_case(folder))
            {
                games.push(folder.to_owned());
            }
        }
        if let Some((_, game)) = self.games.focused()
            && !games.iter().any(|g| g.eq_ignore_ascii_case(&game.name))
        {
            games.push(game.name);
        }
        for key in self.settings.game_profiles.keys() {
            if !games.iter().any(|g| g.eq_ignore_ascii_case(key)) {
                games.push(key.clone());
            }
        }
        games
    }

    /// The game-profile edit dialog, opened from Settings → Video → Profiles.
    pub(crate) fn profile_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut edit) = self.profile_edit.take() else { return };
        // Starting audio values come from the current sources so turning an
        // override on doesn't unexpectedly jump a mixed level.
        let (mic_db, desktop_db, mic_muted, desktop_muted) = self.default_audio_mix();
        let mut save = false;
        let mut cancel = false;
        let modal = ui_kit::dialog(ctx, "game_profile_edit", 500.0, |ui| {
            let p = theme::pal(ui);
            ui_kit::dialog_title(ui, &format!("{} profile", edit.game));
            ui_kit::dialog_text(ui, "Overrides apply the next time clipping or recording starts while this game is detected. Leave a setting on Default to keep the global value.");
            ui.add_space(8.0);
            let row = |label: &str, ui: &mut egui::Ui, f: &mut dyn FnMut(&mut egui::Ui)| {
                ui.horizontal(|ui| {
                    ui.add_sized([150.0, 24.0], egui::Label::new(theme::text(label, 13.5, W::Medium).color(p.text)));
                    f(ui);
                });
                ui.add_space(4.0);
            };
            row("Frame rate", ui, &mut |ui| {
                option_number_choice(ui, "profile_fps", &mut edit.draft.fps, &[30, 60, 90, 120, 144, 165, 240], "fps", 10..=480, "Any frame rate from 10 to 480");
            });
            row("Resolution", ui, &mut |ui| {
                let mut current = edit.draft.resolution;
                let choices: Vec<Choice> = std::iter::once(Choice::new("Default"))
                    .chain(OutputResolution::PRESETS.iter().map(|r| Choice::new(r.label()).note(r.note())))
                    .collect();
                let now = match current {
                    None => Some(0),
                    Some(r) if r.exact().is_none() && OutputResolution::PRESETS.iter().any(|p| p.short_side() == r.short_side()) => {
                        OutputResolution::PRESETS.iter().position(|p| p.short_side() == r.short_side()).map(|i| i + 1)
                    }
                    Some(_) => None,
                };
                let number = current.map_or(1080, |r| r.short_side().unwrap_or(1080));
                let field = ChoiceField {
                    id: "profile_resolution",
                    choices,
                    custom: Some(ui_kit::Custom { unit: "p", range: 144..=4320, note: "any short side" }),
                    width: 150.0,
                };
                if let Some(chosen) = field.show(ui, now, number) {
                    current = match chosen {
                        Chosen::Choice(0) => None,
                        Chosen::Choice(i) => OutputResolution::PRESETS.get(i - 1).copied(),
                        Chosen::Number(h) => Some(OutputResolution::Custom(h)),
                    };
                    edit.draft.resolution = current;
                }
            });
            row("Bitrate", ui, &mut |ui| {
                option_number_choice(ui, "profile_bitrate", &mut edit.draft.bitrate_mbps, &[4, 8, 12, 20, 30, 40, 60, 80, 100], "Mbps", 1..=300, "Any bitrate from 1 to 300 Mbps");
            });
            row("Override audio mix", ui, &mut |ui| {
                let mut on = edit.draft.audio.is_some();
                if ui_kit::switch(ui, &mut on).changed() {
                    edit.draft.audio = on.then_some(settings::GameAudioMix { mic_db, desktop_db, mic_muted, desktop_muted });
                }
            });
            if let Some(audio) = edit.draft.audio.as_mut() {
                row("Microphone", ui, &mut |ui| {
                    let field = ValueField {
                        id: egui::Id::new("profile_mic_db"),
                        value: f64::from(audio.mic_db),
                        decimals: 1,
                        range: -30.0..=30.0,
                        unit: "dB",
                        width: 82.0,
                        hint: "Microphone volume for this game, in dB",
                        presets: [(-12.0, "Quieter"), (-6.0, "Soft"), (0.0, "Unchanged"), (6.0, "Loud")].iter().map(|(v, n)| Preset::new(*n, *v)).collect(),
                    };
                    if let Some(v) = field.show(ui) {
                        audio.mic_db = v as f32;
                    }
                    ui.add_space(8.0);
                    ui.label(theme::text("Mute", 12.5, W::Regular).color(p.text3));
                    ui_kit::switch(ui, &mut audio.mic_muted);
                });
                row("Desktop and other audio", ui, &mut |ui| {
                    let field = ValueField {
                        id: egui::Id::new("profile_desktop_db"),
                        value: f64::from(audio.desktop_db),
                        decimals: 1,
                        range: -30.0..=30.0,
                        unit: "dB",
                        width: 82.0,
                        hint: "Desktop and other audio volume for this game, in dB",
                        presets: [(-12.0, "Quieter"), (-6.0, "Soft"), (0.0, "Unchanged"), (6.0, "Loud")].iter().map(|(v, n)| Preset::new(*n, *v)).collect(),
                    };
                    if let Some(v) = field.show(ui) {
                        audio.desktop_db = v as f32;
                    }
                    ui.add_space(8.0);
                    ui.label(theme::text("Mute", 12.5, W::Regular).color(p.text3));
                    ui_kit::switch(ui, &mut audio.desktop_muted);
                });
            }
            ui.add_space(6.0);
            ui_kit::dialog_buttons(ui, |ui| {
                if Btn::primary("Save").show(ui).clicked() {
                    save = true;
                }
                if ui.add(ui_kit::button("Cancel", false)).clicked() {
                    cancel = true;
                }
            });
        });
        if modal.dismissed() {
            cancel = true;
        }
        if save {
            if !edit.is_new && edit.draft.is_empty() {
                self.settings.remove_game_profile(&edit.game);
            } else {
                self.settings.set_game_profile(&edit.game, edit.draft.clone());
            }
        } else if !cancel {
            self.profile_edit = Some(edit);
        }
    }

    fn default_audio_mix(&self) -> (f32, f32, bool, bool) {
        let mut mic = (0.0f32, false);
        let mut other = (0.0f32, false);
        for s in &self.settings.audio_sources {
            if matches!(s.kind, settings::SourceKind::Microphone { .. }) {
                mic = (s.volume_db, s.muted);
                break;
            }
        }
        if let Some(s) = self.settings.audio_sources.iter().find(|s| !matches!(s.kind, settings::SourceKind::Microphone { .. })) {
            other = (s.volume_db, s.muted);
        }
        (mic.0, other.0, mic.1, other.1)
    }

    fn streaming_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let live = self.rec_state.streaming;
        let lock = live.then(|| "End the stream to change this".to_owned());
        let status = if live { self.stream_status.get() } else { Vec::new() };
        let recorded = self.recorded_size();
        let rec_fps = self.settings.fps;
        let rates = capture::stream::stream_rates(rec_fps);
        let looks = self.settings.blend_samples();
        let mut remove = None;
        let mut add = None;
        let mut locked_click = false;
        // Two of a service are told apart: "Twitch", "Twitch 2".
        let names: Vec<String> = {
            let ds = &self.settings.stream.destinations;
            ds.iter()
                .enumerate()
                .map(|(i, d)| {
                    let n = ds[..i].iter().filter(|e| e.name() == d.name()).count();
                    if n == 0 { d.name() } else { format!("{} {}", d.name(), n + 1) }
                })
                .collect()
        };
        // Going live takes all of the bitrate, for each place at once.
        let upload: u32 = self.settings.stream.ready().map(|d| d.kbps + 192).sum();
        let places = self.settings.stream.ready().count();
        // The stream's destinations, in order: the ready ones went.
        let mut sent = status.iter();
        ui_kit::list(ui, "streaming", |l| {
            if !f.shows(STREAM_WORDS) {
                return;
            }
            if self.settings.stream.destinations.is_empty() {
                l.row(Row::new("Nowhere to stream to yet").note("Add Twitch, YouTube, Kick or a server of your own, with its stream key. Go live sends to all of them at once."), |_| {});
            }
            for (i, d) in self.settings.stream.destinations.iter_mut().enumerate() {
                let went = (live && d.enabled && d.missing().is_none()).then(|| sent.next()).flatten();
                let note = match (went, d.missing()) {
                    (Some(s), _) => crate::shell::link_words(s),
                    (None, Some(what)) => format!("Add {what}, from {}", d.service.key_from()),
                    (None, None) if d.enabled => "Goes live with Go live".to_owned(),
                    (None, None) => "Off: Go live leaves it out".to_owned(),
                };
                let warn = went.is_some_and(|s| matches!(s.link, capture::stream::Link::Waiting { .. }));
                let (_, c) = l.row(Row::new(&names[i]).note(note).warn(warn).locked(lock.clone()), |ui| {
                    if Btn::icon(Kind::Ghost, icon::TRASH).small().tip("Remove").show(ui).clicked() {
                        remove = Some(i);
                    }
                    ui_kit::switch(ui, &mut d.enabled);
                    let shown_id = egui::Id::new(("stream_key_shown", i));
                    let shown = ui.data(|m| m.get_temp::<bool>(shown_id)).unwrap_or(false);
                    if Btn::icon(Kind::Ghost, if shown { icon::EYE_SLASH } else { icon::EYE }).small().tip(if shown { "Hide the key" } else { "Show the key" }).show(ui).clicked() {
                        ui.data_mut(|m| m.insert_temp(shown_id, !shown));
                    }
                    let width = (ui.available_width() - 8.0).clamp(120.0, 220.0);
                    ui_kit::secret_field(ui, egui::Id::new(("stream_key", i)), &mut d.key, "Stream key", shown, width);
                });
                locked_click |= c;
                // Where it goes (Kick's and another server's own), and what
                // it's sent: under it while it's on.
                l.well(("stream_well", i), d.enabled, |l| {
                    if d.service.server().is_none() {
                        let hint = if d.service == StreamService::Kick { "rtmps://….live-video.net/app" } else { "rtmp://server/app" };
                        let (_, c) = l.row(Row::new("Server").kid().locked(lock.clone()), |ui| {
                            let width = (ui.available_width() - 8.0).clamp(160.0, 300.0);
                            ui.allocate_ui(vec2(width, ui_kit::CONTROL_H), |ui| ui_kit::text_field(ui, &mut d.server, hint));
                        });
                        locked_click |= c;
                    }
                    let size = recorded.map(|(w, h)| capture::output_size(w, h, d.quality().short_side));
                    let res_note = size.map_or(String::new(), |(w, h)| format!("Streams at {w}×{h}"));
                    let (_, c) = l.row(Row::new("Resolution").kid().note(res_note).locked(lock.clone()), |ui| stream_resolution_field(ui, i, d, recorded));
                    locked_click |= c;
                    let fps = capture::stream::stream_rate(rec_fps, d.fps);
                    let (_, c) = l.row(Row::new("Frame rate").tip("Stream frame rate", STREAM_FPS_TIP).kid().note(stream_fps_note(rec_fps, fps, looks)).locked(lock.clone()), |ui| stream_fps_field(ui, i, d, &rates, rec_fps));
                    locked_click |= c;
                    let (note, over) = stream_bitrate_note(d);
                    let (_, c) = l.row(Row::new("Bitrate").tip("Stream bitrate", STREAM_BITRATE_TIP).kid().note(note).warn(over).locked(lock.clone()), |ui| stream_bitrate_field(ui, i, d));
                    locked_click |= c;
                });
            }
            let note = (places > 1).then(|| format!("Going live takes about {} Mbps of your upload in all", mbps_words(f64::from(upload) / 1000.0)));
            let (_, c) = l.row(Row::new("Add a place to stream to").note(note.unwrap_or_default()).locked(lock.clone()), |ui| {
                let r = Btn::normal("Add").with_icon(icon::PLUS).trail(icon::CARET_DOWN).small().id("add_stream_destination").show(ui);
                ui_kit::menu_popup(&r, false, 200.0, |ui| {
                    for s in StreamService::ALL {
                        if Item::new(s.label()).show(ui).clicked() {
                            add = Some(s);
                        }
                    }
                });
            });
            locked_click |= c;
        });
        if let Some(i) = remove {
            let gone = self.settings.stream.destinations.remove(i);
            self.toast_icon(icon::TRASH, format!("Removed {}", gone.name()));
        }
        if let Some(s) = add {
            self.settings.stream.destinations.push(StreamDestination::new(s));
        }
        self.say_locked(locked_click, lock);
    }

    /// A locked row's control was clicked: why it's locked, in a toast.
    pub(crate) fn say_locked(&mut self, clicked: bool, why: Option<String>) {
        if clicked && let Some(why) = why {
            self.toast_icon(icon::LOCK_SIMPLE, why);
        }
    }

    fn clips_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let p = theme::pal(ui);
        ui_kit::list(ui, "clips", |l| {
            if f.shows(&["clips folder", "location", "directory", "output"]) {
                let path = self.settings.output_dir.display().to_string();
                let home = dirs::home_dir().map(|h| h.display().to_string()).unwrap_or_default();
                let short = if !home.is_empty() && path.starts_with(&home) { format!("~{}", &path[home.len()..]) } else { path.clone() };
                l.row(Row::new("Clips folder"), |ui| {
                    if Btn::icon(Kind::Ghost, icon::FOLDER_OPEN).small().tip(reveal_label()).show(ui).clicked() {
                        let _ = std::fs::create_dir_all(&self.settings.output_dir);
                        let _ = crate::clips::open_in_default_app(&self.settings.output_dir);
                    }
                    if Btn::normal("Change").small().show(ui).clicked()
                        && let Some(dir) = rfd::FileDialog::new().set_directory(&self.settings.output_dir).pick_folder()
                    {
                        self.settings.output_dir = dir;
                        self.refresh_clips();
                    }
                    let room = (ui.available_width() - 8.0).clamp(60.0, 240.0);
                    // Laid out here: a label would lay a job out again with
                    // its own wrapping, and show all of a long path.
                    let shown = ui.painter().layout_job(ui_kit::single_line_job(&short, theme::font(13.0, W::Regular), p.text2, room));
                    ui.label(shown).on_hover_text(&path);
                });
            }
            if f.shows(&["import", "other apps", "nvidia", "shadowplay", "medal", "discord", "obs", "steam", "outplayed", "amd"]) {
                l.row(Row::new("Import clips").note(crate::import_apps::FROM), |ui| {
                    if Btn::normal("Import…").small().id("settings_import").show(ui).clicked() {
                        self.open_import();
                    }
                });
            }
            if f.shows(&["backup", "export tags", "import tags", "tags backup", "collections backup", "favorites backup", "metadata"]) {
                l.row(Row::new("Backup tags & collections").note("Favorites, tags and collections in a JSON file; clips stay where they are"), |ui| {
                    if Btn::normal("Export…").small().id("settings_export_meta").show(ui).clicked() {
                        let lib = self.settings.output_dir.clone();
                        let ext = crate::metadata_backup::EXT;
                        if let Some(mut out) = rfd::FileDialog::new()
                            .set_title("Export tags & collections")
                            .set_file_name(format!("nitroclip-tags-collections.{ext}"))
                            .add_filter("JSON", &[ext])
                            .save_file()
                        {
                            if !out.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
                                out.set_extension(ext);
                            }
                            match crate::metadata_backup::export(&lib, &out) {
                                Ok(n) => self.toast_icon(icon::EXPORT, format!("Exported labels for {} clips and {} collections", n.tags, n.collections)),
                                Err(e) => self.toast_error(format!("Couldn't export tags & collections: {e}")),
                            }
                        }
                    }
                    if Btn::normal("Import…").small().id("settings_import_meta").show(ui).clicked() {
                        let ext = crate::metadata_backup::EXT;
                        if let Some(file) = rfd::FileDialog::new().set_title("Import tags & collections").add_filter("JSON", &[ext]).pick_file() {
                            let lib = self.settings.output_dir.clone();
                            match crate::metadata_backup::import(&lib, &file) {
                                Ok(n) => {
                                    self.tags = crate::tags::Tags::load(&lib);
                                    self.collections = crate::collections::Collections::load(&lib);
                                    self.library_version += 1;
                                    self.toast_icon(icon::DOWNLOAD_SIMPLE, format!("Imported labels for {} clips and {} collections", n.tags, n.collections));
                                }
                                Err(e) => self.toast_error(format!("Couldn't import tags & collections: {e}")),
                            }
                        }
                    }
                });
            }
            if f.shows(&["folder per game"]) {
                l.row(Row::new("Folder per game").tip("Folder per game", "Clips go in a folder named after the game, like osu!. Clips with no game go in Desktop."), |ui| ui_kit::switch(ui, &mut self.settings.folder_per_game));
            }
            if f.shows(&["delete", "trash", "recycle", "permanently"]) {
                let bin = crate::store::bin_name();
                let note = if self.settings.delete_permanently {
                    "Skips the Recycle Bin: deleted clips can't be brought back. NitroClip asks before each deletion."
                } else {
                    "Clips go to the Recycle Bin, where they can be brought back."
                };
                l.row(Row::new("When you delete a clip").note(note).warn(self.settings.delete_permanently), |ui| {
                    let opts = [Seg::from(&*format!("Move to {bin}").leak()), Seg::from("Delete for good")];
                    if let Some(i) = ui_kit::segmented_opts_danger(ui, "delete_mode", &opts, usize::from(self.settings.delete_permanently), None, true, 1) {
                        if i == 1 {
                            if self.settings.delete_permanently {
                                // Already confirmed.
                            } else {
                                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(CONFIRM_DELETE_PERMANENT), true));
                            }
                        } else {
                            self.settings.delete_permanently = false;
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(CONFIRM_DELETE_PERMANENT), false));
                        }
                    }
                });
            }
        });
    }

    fn screenshots_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        use crate::settings::ScreenshotFormat;
        ui_kit::list(ui, "screenshots", |l| {
            // The key is set under Shortcuts, with the others; it's off
            // until chosen, so it's shown here too, a click from choosing it.
            if f.shows(&["screenshots", "shortcut", "hotkey", "keyboard"]) {
                let action = ShortcutAction::Screenshot;
                let keys = self.shortcut_keys(action);
                // Off says itself (its button reads Set a key).
                let note = if keys.is_none() { "" } else { "Set under Shortcuts" };
                l.row(Row::new("Shortcut").note(note), |ui| {
                    if Btn::normal(if keys.is_none() { "Set a key" } else { "Change" }).small().show(ui).clicked() {
                        self.recording_shortcut = Some((action, None));
                        self.open_settings(Pane::Shortcuts);
                    }
                    if let Some(k) = &keys {
                        ui_kit::keycaps(ui, k, false);
                    }
                });
            }
            if f.shows(&["screenshots", "format", "png", "jpg", "jpeg"]) {
                let jpg = self.settings.screenshot_format == ScreenshotFormat::Jpg;
                let note = if jpg { "About a quarter of the size, for sharing" } else { "Every pixel as it was" };
                let tip = "Screenshots go in your clips folder, with the game's clips. PNG keeps every pixel as it was. JPG files are about a quarter of the size, and keep every pixel's colour so text stays sharp.";
                l.row(Row::new("Format").tip("Format", tip).note(note), |ui| {
                    let opts = [Seg::from("PNG"), Seg::from("JPG")];
                    if let Some(i) = ui_kit::segmented_opts(ui, "screenshot_format", &opts, usize::from(jpg), None, true) {
                        self.settings.screenshot_format = if i == 1 { ScreenshotFormat::Jpg } else { ScreenshotFormat::Png };
                    }
                });
            }
            if f.shows(&["screenshots", "copy", "clipboard", "paste"]) {
                l.row(Row::new("Also copy it").tip("Also copy it", "A screenshot also goes on the clipboard as you take it, to paste right away.").note("Paste it straight into Discord or a chat"), |ui| ui_kit::switch(ui, &mut self.settings.copy_screenshots));
            }
        });
    }

    fn sound_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let mut add = false;
        ui_kit::list(ui, "sound", |l| {
            l.row(Row::new("Play a sound when a clip is saved"), |ui| ui_kit::switch(ui, &mut self.settings.save_sound.enabled));
            let on = self.settings.save_sound.enabled;
            l.well("save_sound_well", on, |l| {
                let cfg = &mut self.settings.save_sound;
                l.row(Row::new("Sound").kid(), |ui| {
                    let name = crate::sound::BUILTIN.iter().find(|(id, _)| *id == cfg.sound).map(|(_, n)| n.to_string()).or_else(|| cfg.custom.iter().find(|c| crate::sound::id_of(c) == cfg.sound).map(|c| c.name.clone())).unwrap_or_else(|| cfg.sound.clone());
                    let r = ui_kit::select(ui, &name, 150.0);
                    let mut remove = None;
                    ui_kit::menu_popup(&r, false, 240.0, |ui| {
                        for (id, n) in crate::sound::BUILTIN {
                            if Item::new(n).check(cfg.sound == id).show(ui).clicked() {
                                cfg.sound = id.to_owned();
                                crate::sound::preload(id);
                                crate::sound::play(id, cfg.volume, cfg.recorded);
                            }
                        }
                        for (i, c) in cfg.custom.iter().enumerate() {
                            let id = crate::sound::id_of(c);
                            ui_kit::submenu(ui, Item::new(c.name.clone()).check(cfg.sound == id), |ui| {
                                if Item::new("Use it").icon(icon::CHECK).show(ui).clicked() {
                                    cfg.sound = id.clone();
                                    crate::sound::play(&id, cfg.volume, cfg.recorded);
                                }
                                if Item::new("Remove").icon(icon::TRASH).danger().show(ui).clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                        ui_kit::menu_sep(ui);
                        if Item::new("Add your own…").icon(icon::PLUS).tip("Any audio file: MP3, WAV, OGG, FLAC…").show(ui).clicked() {
                            add = true;
                        }
                    });
                    if let Some(i) = remove {
                        let gone = cfg.custom.remove(i);
                        if cfg.sound == crate::sound::id_of(&gone) {
                            cfg.sound = crate::settings::SaveSound::default().sound;
                        }
                        crate::sound::remove_custom(&gone);
                    }
                    if Btn::icon(Kind::Ghost, egui_phosphor::fill::PLAY).small().tip("Hear it").show(ui).clicked() {
                        crate::sound::play(&cfg.sound, cfg.volume, cfg.recorded);
                    }
                });
                l.row(Row::new("Volume").kid(), |ui| {
                    let p = theme::pal(ui);
                    ui.label(theme::text(format!("{:.0}%", cfg.volume * 100.0), 13.0, W::Regular).color(p.text2));
                    let r = crate::transport::slider(ui, &mut cfg.volume, 150.0).on_hover_text("Let go to hear it");
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        crate::sound::play(&cfg.sound, cfg.volume, cfg.recorded);
                    }
                });
                l.row(Row::new("Also put it in the clip").kid().tip("Sound in the clip", "The saved sound is also heard in the clip itself, at the moment you saved it (in clips and recordings made after it)."), |ui| ui_kit::switch(ui, &mut cfg.recorded));
            });
        });
        let _ = f;
        if add {
            let picked = rfd::FileDialog::new().add_filter("Audio", &["mp3", "wav", "ogg", "oga", "opus", "flac", "m4a", "aac", "wma"]).pick_file();
            if let Some(path) = picked {
                let cfg = &mut self.settings.save_sound;
                match crate::sound::add_custom(&path, &cfg.custom) {
                    Ok(c) => {
                        cfg.sound = crate::sound::id_of(&c);
                        crate::sound::play(&cfg.sound, cfg.volume, cfg.recorded);
                        cfg.custom.push(c);
                    }
                    Err(e) => self.toast_error(e),
                }
            }
        }
    }

    fn shortcuts_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        let p = theme::pal(ui);
        if let Err(e) = &self.hotkeys {
            ui.label(theme::text(format!("Shortcuts are unavailable: {e}"), 12.5, W::Regular).color(p.warn));
            ui.add_space(6.0);
        }
        // The desktop keeps the keys (Wayland, but KDE Plasma, where they're
        // set from here): it may ask to confirm them, and has the last word.
        let desktop = self.hotkeys.as_ref().is_ok_and(|h| h.via_desktop() && !h.keys_set_here());
        let mut add = false;
        let (mut copy_save, mut copy_mark, mut open_shortcuts) = (false, false, false);
        ui_kit::list(ui, "shortcuts", |l| {
            let actions: Vec<ShortcutAction> = self.settings.shortcuts.actions().into_iter().filter(|a| a.available()).collect();
            let clips = actions.iter().filter(|a| a.saves_clip()).count();
            for (n, action) in actions.into_iter().enumerate() {
                // Save clip's shortcuts, then a way to add another.
                if n == clips && self.settings.shortcuts.more_clips.len() < settings::MAX_MORE_CLIPS && f.shows(&["save clip", "shortcut", "hotkey", "keyboard", "length", "add"]) {
                    l.row(Row::new("Add a Save clip shortcut").note("Each saves its own length from the same clipping, up to Clip length"), |ui| {
                        add = Btn::normal("Add").with_icon(icon::PLUS).small().id("add_clip_shortcut").show(ui).clicked();
                    });
                }
                let label = match action {
                    ShortcutAction::MoreClip(i) => format!("Save clip {}", u32::from(i) + 2),
                    a => a.label().to_owned(),
                };
                if !f.shows(&[label.as_str(), "shortcut", "hotkey", "keyboard"]) {
                    continue;
                }
                let off = self.settings.shortcuts.get(action).is_empty();
                let note = match action {
                    ShortcutAction::SaveClip if desktop => "Works everywhere. Your desktop looks after it, and may ask you to confirm. While recording, it marks the moment.",
                    ShortcutAction::SaveClip => "Works everywhere, even in a game. While recording, it marks the moment.",
                    // Off says itself: its keys read Set a key.
                    ShortcutAction::Screenshot if off => "",
                    ShortcutAction::Screenshot => "Works everywhere, even in a game",
                    _ => "",
                };
                let problem = self.shortcut_problem(action);
                // A length clipping doesn't keep: what it saves till it does.
                let short = self.clip_shortfall(action);
                let note = problem.clone().or(short).unwrap_or_else(|| note.to_owned());
                l.row(Row::new(&label).note(note).warn(problem.is_some()), |ui| self.shortcut_editor(ui, action));
            }
            // On Wayland the desktop keeps the keys (the user's, once set):
            // they're changed in its own editor.
            if desktop && self.hotkeys.as_ref().is_ok_and(|h| h.desktop_configurable()) && f.shows(&["shortcut", "hotkey", "keyboard", "system settings"]) {
                let mut open = false;
                l.row(Row::new("Keys").note("Your desktop decides these shortcuts' keys. Set or change them in its window, opened from here."), |ui| {
                    open = Btn::normal("Set up keys").small().show(ui).clicked();
                });
                if open && let Ok(h) = &self.hotkeys {
                    h.configure_desktop();
                }
            }
            if f.shows(&["web link", "web links", "url", "automation", "shortcuts app", "desktop action", "desktop actions", "command line", "macos shortcuts"]) {
                let on = self.settings.allow_web_actions;
                l.row(
                    Row::new(crate::i18n::t("Allow web links to trigger actions"))
                        .tip(
                            crate::i18n::t("Allow web links to trigger actions"),
                            crate::i18n::t("Off by default. When on, nitroclip:// URLs (including from a browser page or Shortcuts' Open URLs) can save a clip or mark a moment. They are rate-limited and every use shows a toast. `nitroclip --action` and Linux desktop actions stay trusted either way."),
                        )
                        .note(if on {
                            crate::i18n::t("On — nitroclip:// links work (rate-limited)")
                        } else {
                            crate::i18n::t("Off — use `nitroclip --action` or desktop actions")
                        }),
                    |ui| ui_kit::switch(ui, &mut self.settings.allow_web_actions),
                );
            }
            if f.shows(&["shortcuts app", "desktop action", "desktop actions", "automation", "url", "command line", "macos shortcuts"]) {
                let note = if cfg!(target_os = "macos") {
                    "In Shortcuts, run `nitroclip --action save-clip` (or mark-moment) with Run Shell Script, or enable web links above and use Open URLs with nitroclip://save-clip."
                } else if cfg!(target_os = "linux") {
                    "Save clip and Mark moment are desktop actions of NitroClip's launcher entry; scripts can run nitroclip --action save-clip or open nitroclip://save-clip."
                } else {
                    "Use nitroclip://save-clip or nitroclip://mark-moment from shortcuts and other apps, or run nitroclip --action save-clip while NitroClip runs."
                };
                l.row(Row::new(crate::i18n::t("Shortcuts & desktop actions")).note(note), |ui| {
                    if Btn::normal(crate::i18n::t("Copy save-clip URL")).small().show(ui).clicked() {
                        copy_save = true;
                    }
                    if Btn::normal(crate::i18n::t("Copy mark-moment URL")).small().show(ui).clicked() {
                        copy_mark = true;
                    }
                    if cfg!(target_os = "macos") && Btn::normal(crate::i18n::t("Open Shortcuts")).small().show(ui).clicked() {
                        open_shortcuts = true;
                    }
                });
            }
        });
        if copy_save {
            ui.ctx().copy_text(crate::automation::Action::SaveClip.url());
            self.toast_icon(icon::COPY, crate::i18n::t("URL copied"));
        }
        if copy_mark {
            ui.ctx().copy_text(crate::automation::Action::MarkMoment.url());
            self.toast_icon(icon::COPY, crate::i18n::t("URL copied"));
        }
        if open_shortcuts {
            open_with_system("shortcuts://");
        }
        if add {
            // Its length: the first common one no other Save clip shortcut has.
            let s = &self.settings.shortcuts;
            let taken: Vec<Option<u32>> = s.actions().into_iter().filter(|a| a.saves_clip()).map(|a| s.clip_secs(a)).collect();
            let secs = CLIP_LENGTHS.into_iter().find(|l| !taken.contains(&Some(*l))).unwrap_or(30);
            self.settings.shortcuts.more_clips.push(settings::ClipShortcut { keys: String::new(), secs: Some(secs) });
            // Its keys next: listening for them.
            let i = self.settings.shortcuts.more_clips.len() - 1;
            self.recording_shortcut = Some((ShortcutAction::MoreClip(i as u8), None));
        }
    }

    /// What a Save clip shortcut saves while its length is more than
    /// clipping keeps: all it keeps (it never does nothing).
    fn clip_shortfall(&self, action: ShortcutAction) -> Option<String> {
        let secs = self.settings.shortcuts.clip_secs(action)?;
        let kept = self.settings.replay_seconds;
        (secs > kept).then(|| format!("Saves {} until Clip length is longer", length_words(kept)))
    }

    /// How far back a Save clip shortcut reaches: Clip length (all that's
    /// kept), one of the common lengths, or one of your own (Custom, in
    /// seconds), as Settings' Resolution offers a height of your own.
    fn clip_length_field(&mut self, ui: &mut egui::Ui, action: ShortcutAction) {
        let secs = self.settings.shortcuts.clip_secs(action);
        let kept = self.settings.replay_seconds;
        let mut choices = vec![Choice::new("Clip length").note(length_words(kept))];
        choices.extend(CLIP_LENGTHS.iter().map(|&s| Choice::new(length_words(s)).note(if s > kept { "longer than kept" } else { "" })));
        let now = match secs {
            None => Some(0),
            Some(s) => CLIP_LENGTHS.iter().position(|l| *l == s).map(|i| i + 1),
        };
        let id = format!("clip_length_{action:?}");
        let field = ChoiceField { id: &id, choices, custom: Some(ui_kit::Custom { unit: "s", range: 5..=3600, note: "any length" }), width: 150.0 };
        match field.show(ui, now, secs.unwrap_or(kept)) {
            Some(Chosen::Choice(0)) => self.settings.shortcuts.set_clip_secs(action, None),
            Some(Chosen::Choice(k)) => self.settings.shortcuts.set_clip_secs(action, Some(CLIP_LENGTHS[k - 1])),
            Some(Chosen::Number(s)) => self.settings.shortcuts.set_clip_secs(action, Some(s)),
            None => {}
        }
    }

    /// macOS: what HasteClip needs macOS to allow, whether it's allowed,
    /// and a way to allow what isn't. Nothing here nags: a permission left
    /// off only shows as off when someone looks.
    #[cfg(target_os = "macos")]
    fn permissions_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        use crate::setup::Need;
        let p = theme::pal(ui);
        let mut ask = None;
        let mut all = true;
        ui_kit::list(ui, "permissions", |l| {
            for need in Need::ALL {
                let mut words = vec![need.label(), "permission", "privacy", "allow"];
                words.extend_from_slice(need.words());
                if !f.shows(&words) {
                    continue;
                }
                let allowed = need.allowed();
                all &= allowed;
                l.row(Row::new(need.label()).note(need.why()), |ui| {
                    if allowed {
                        ui.label(theme::text(format!("{}  Allowed", icon::CHECK), 13.0, W::Medium).color(p.text2));
                    } else if Btn::normal("Allow").small().show(ui).clicked() {
                        ask = Some(need);
                    }
                });
            }
        });
        if let Some(need) = ask {
            need.ask();
            if need == Need::Keys {
                self.start_key_tap();
            }
        }
        if !all {
            // Back from System Settings, it shows as allowed.
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    fn voice_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        // Cloned before the list borrows `ui`; used by the Windows wake panel.
        #[cfg_attr(not(windows), allow(unused_variables))]
        let wake_ctx = ui.ctx().clone();
        let problem = self.voice.problem.lock().unwrap().clone();
        #[cfg_attr(windows, allow(unused_variables))]
        let note = if self.settings.voice_clip {
            match (problem, self.voice_mic().is_none()) {
                (Some(p), _) => format!("Can't listen: {p}"),
                (None, true) => "Add a microphone on the Sources page to use it".to_owned(),
                _ => "Say “HasteClip that”".to_owned(),
            }
        } else {
            "Say “HasteClip that”".to_owned()
        };
        let (to_hear, all) = self.voice_review.summary();
        let mut review = false;
        let mut delete_all_samples = false;
        ui_kit::list(ui, "voice", |l| {
            #[cfg(not(windows))]
            if f.shows(&["save by voice", "hasteclip that", "speech", "command", "voice"]) {
                l.row(Row::new("Save by voice").tip("Save by voice", "While clipping, say “HasteClip that” to save a clip; while recording, to mark the moment. Listening happens on this computer, for this phrase only.").note(note), |ui| ui_kit::switch(ui, &mut self.settings.voice_clip));
            }
            #[cfg(windows)]
            {
                if f.shows(&["voice commands", "nitro clip", "nitro screenshot", "nitro wake", "nitrowake", "wake phrase"]) {
                    let on = self.settings.nitro_wake_enabled;
                    let mut enabled = on;
                    let status = crate::nitrowake::status_word(on);
                    let (r, _) = l.row(
                        Row::new("Nitro voice commands")
                            .tip("Nitro voice commands", "NitroWake listens offline for “nitro clip that”, “nitro screenshot that”, “nitro mark that”, “nitro start/stop clipping”, “nitro start/stop recording”, “nitro mute/unmute my mic” and “nitro save the last 30 seconds”. The microphone stays listening while NitroClip runs; audio is processed offline.")
                            .note(format!("{status} — say “nitro clip that” or “nitro screenshot that”")),
                        |ui| ui_kit::switch(ui, &mut enabled),
                    );
                    if r.changed() {
                        self.settings.nitro_wake_enabled = enabled;
                        self.settings.nitro_wake_setup_asked = true;
                        crate::nitrowake::sync(enabled, self.settings.nitro_wake_sensitivity.min_confidence(), self.settings.nitro_wake_allow_destructive);
                    }
                    if self.settings.nitro_wake_enabled {
                        let chosen = settings::WakeSensitivity::ALL.iter().position(|x| *x == self.settings.nitro_wake_sensitivity).unwrap_or(1);
                        let opts: Vec<Seg> = settings::WakeSensitivity::ALL.iter().map(|x| Seg::from(x.label())).collect();
                        l.row(Row::new("Wake sensitivity").tip("Wake sensitivity", "High hears quieter or less exact speech; Low needs a clearer phrase."), |ui| {
                            if let Some(i) = ui_kit::segmented_opts(ui, "wake_sensitivity", &opts, chosen, None, true) {
                                self.settings.nitro_wake_sensitivity = settings::WakeSensitivity::ALL[i];
                                crate::nitrowake::sync(true, self.settings.nitro_wake_sensitivity.min_confidence(), self.settings.nitro_wake_allow_destructive);
                                let _ = crate::nitrowake::restart();
                            }
                        });
                        l.row(Row::new("Allow stop and mute voice commands").tip("Allow stop and mute voice commands", "Off: “nitro stop clipping”, “nitro stop recording” and “nitro mute mic” are ignored so words from your speakers can't stop a recording or silence your mic. On: accepted only at high confidence, with a confirmation chime. Save, screenshot, mark and start stay on."), |ui| {
                            if ui_kit::switch(ui, &mut self.settings.nitro_wake_allow_destructive).changed() {
                                crate::nitrowake::sync(true, self.settings.nitro_wake_sensitivity.min_confidence(), self.settings.nitro_wake_allow_destructive);
                                let _ = crate::nitrowake::restart();
                            }
                        });
                    }
                }
            }
            #[cfg(windows)]
            if f.shows(&["wake status", "nitrowake", "nitro clip", "wake diagnostics", "last heard", "restart listener"]) {
                let on = self.settings.nitro_wake_enabled;
                let d = crate::nitrowake::diagnostics();
                let word = crate::nitrowake::status_word(on);
                l.well("wake_diag_well", true, |l| {
                    l.row(Row::new("Wake listener").tip("Wake listener", "Status of the hidden NitroWake listener.").note(word.to_string()).kid(), |ui| {
                        if on {
                            if Btn::normal("Restart").small().tip("Restart the wake listener").show(ui).clicked() {
                                match crate::nitrowake::restart() {
                                    Ok(()) => self.toast("Restarting wake listener"),
                                    Err(e) => self.toast_error(format!("Couldn't restart wake listener: {e}")),
                                }
                            }
                            if Btn::ghost("Open log").small().tip("Open the wake listener log folder").show(ui).clicked() {
                                crate::nitrowake::open_log_dir();
                            }
                        }
                    });
                    if on {
                        if let Some(mic) = &d.mic { l.row(Row::new("Microphone").note(mic.clone()).kid(), |_| {}); }
                        if let Some(heard) = &d.last_heard { l.row(Row::new("Last heard").note(heard.clone()).kid(), |_| {}); }
                        if let Some(result) = &d.last_result { l.row(Row::new("Last result").note(result.clone()).kid(), |_| {}); }
                        if let Some(sig) = &d.signal {
                            let row = Row::new("Mic signal").note(sig.clone()).warn(true).kid().go(Some(if self.settings.voice_clip || self.settings.nitro_wake_enabled { "Raise mic level" } else { "Open sound settings" }));
                            l.row(row, |_| {});
                        }
                    }
                });
                wake_ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
            if f.shows(&["voice samples", "keep", "review", "improve"]) {
                let where_ = crate::voice_samples::dir().map(|d| shorten_home(&d.display().to_string())).unwrap_or_else(|| "this computer".into());
                let status = if self.settings.voice_samples { "On" } else { "Off by default" };
                l.row(
                    Row::new("Keep voice samples")
                        .tip("Keep voice samples", "Off by default. Keeps about 6 seconds of your microphone each time the command saves a clip or nearly does. You can listen to them and mark which should have saved a clip, to help improve the detector. They stay on this computer and are never uploaded.")
                        .note(format!("{status} · stored in {where_}")),
                    |ui| ui_kit::switch(ui, &mut self.settings.voice_samples),
                );
                let open = self.settings.voice_samples || all > 0;
                l.well("samples_well", open, |l| {
                    let label = if to_hear > 0 { format!("{} to listen to", sample_words(to_hear)) } else { sample_words(all) };
                    let pending_id = egui::Id::new("confirm_delete_all_samples");
                    let pending = l.ui.data(|d| d.get_temp::<bool>(pending_id)).unwrap_or(false);
                    l.row(Row::new(&label).kid(), |ui| {
                        review = Btn::normal("Review").small().enabled(all > 0).show(ui).clicked();
                        if all > 0 {
                            if pending {
                                if Btn::new(Kind::DangerText, "Delete all").small().show(ui).clicked() {
                                    delete_all_samples = true;
                                    ui.data_mut(|d| d.insert_temp(pending_id, false));
                                }
                                if Btn::ghost("Cancel").small().show(ui).clicked() {
                                    ui.data_mut(|d| d.insert_temp(pending_id, false));
                                }
                            } else if Btn::new(Kind::DangerText, "Delete all samples").small().show(ui).clicked() {
                                ui.data_mut(|d| d.insert_temp(pending_id, true));
                            }
                        }
                    });
                    if pending {
                        l.row(Row::new("Delete every voice sample?").note("They'll be removed from this computer. This can't be undone.").warn(true).kid(), |_| {});
                    }
                });
            }
        });
        if ui_kit::take_row_go(ui.ctx(), "Mic signal") {
            open_sound_settings();
        }
        if delete_all_samples {
            crate::voice_samples::delete_all();
            self.toast_icon(icon::TRASH, "Deleted all voice samples");
        }
        if review {
            self.open_voice_review();
        }
    }

    fn app_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        ui_kit::list(ui, "app", |l| {
            if f.shows(&["appearance", "background", "wallpaper", "image", "picture", "dim", "dimming", "readability", "contrast"]) {
                let set = !self.settings.background_image.is_empty();
                let failed = set && crate::background::failed(l.ui.ctx());
                let note = if failed {
                    "Couldn't open that picture. Choose another"
                } else if set {
                    "Your own picture, blurred behind the whole app"
                } else {
                    "The theme's"
                };
                l.row(Row::new("Background image").note(note).warn(failed), |ui| {
                    if Btn::normal("Choose…").small().show(ui).clicked()
                        && let Some(path) = rfd::FileDialog::new().add_filter("Images", &crate::inspector_ui::IMAGE_EXTS).pick_file()
                    {
                        match crate::background::import(&path) {
                            Ok(name) => {
                                crate::background::delete(&self.settings.background_image);
                                self.settings.background_image = name;
                                self.settings.background_auto_dim = true;
                            }
                            Err(e) => self.toast_error(format!("Couldn't use that picture: {e}")),
                        }
                    }
                    if set && Btn::ghost("Remove").small().show(ui).clicked() {
                        crate::background::delete(&self.settings.background_image);
                        self.settings.background_image.clear();
                    }
                });
                if set {
                    let suggested = crate::background::suggested_dim(l.ui.ctx(), &self.settings.background_image);
                    let auto_note = suggested.map_or_else(
                        || "Matches dimming to the picture's bright areas".to_owned(),
                        |s| format!("Chosen from the picture's bright areas: {s}%"),
                    );
                    l.row(Row::new("Automatic dimming").tip("Automatic dimming", "Picks dimming (25–90%) from the picture's bright areas, so bright pictures stay readable. Turn it off to choose yourself.").note(auto_note), |ui| {
                        if ui_kit::switch(ui, &mut self.settings.background_auto_dim).changed()
                            && self.settings.background_auto_dim
                            && let Some(s) = suggested
                        {
                            self.settings.background_dim = s;
                        }
                    });
                    l.row(Row::new("Background dimming").tip("Background dimming", "How much the picture is darkened behind the interface, in percent (0–90). Stronger dimming makes text easier to read."), |ui| {
                        let field = ValueField {
                            id: egui::Id::new("vf_bg_dim"),
                            value: f64::from(self.settings.background_dim),
                            decimals: 0,
                            range: 0.0..=90.0,
                            unit: "%",
                            width: 100.0,
                            hint: "0 to 90 percent; stronger darkens the picture behind the interface",
                            presets: [
                                (35.0, "Light"),
                                (60.0, "Medium"),
                                (80.0, "Strong"),
                            ]
                            .into_iter()
                            .map(|(v, n)| Preset::new(n, v).note(format!("{v:.0}%")))
                            .collect(),
                        };
                        if let Some(v) = field.show(ui) {
                            self.settings.background_dim = v.round() as u8;
                            self.settings.background_auto_dim = false;
                        }
                    });
                    if let Some(s) = suggested
                        && self.settings.background_dim < s
                    {
                        let action = format!("Use {s}%");
                        l.row(
                            Row::new("Background contrast")
                                .tip("Background contrast", "Bright or busy pictures can make text hard to read. Stronger dimming darkens the picture behind the interface.")
                                .note(format!("This image may be hard to read — try {s}% dimming"))
                                .warn(true)
                                .go(Some(action.as_str())),
                            |_| {},
                        );
                    }
                }
            }
            if f.shows(&["interface scale", "ui scale", "scale", "text size", "font", "contrast", "high contrast", "motion", "animation", "accessibility"]) {
                let scales = [90u16, 100, 110, 125];
                let chosen = scales.iter().position(|x| *x == self.settings.ui_scale).unwrap_or(1);
                let opts = [Seg::from("90%"), Seg::from("100%"), Seg::from("110%"), Seg::from("125%")];
                l.row(Row::new("Interface scale").tip("Interface scale", "Scales the whole interface, including controls and text. Useful on high-resolution screens."), |ui| {
                    if let Some(i) = ui_kit::segmented_opts(ui, "ui_scale", &opts, chosen, None, true) {
                        self.settings.ui_scale = scales[i];
                        apply_prefs(ui.ctx(), &self.settings);
                    }
                });
                let sizes = [90u8, 100, 112];
                let chosen = sizes.iter().position(|x| *x == self.settings.text_scale).unwrap_or(1);
                let opts = [Seg::from("Small"), Seg::from("Default"), Seg::from("Large")];
                l.row(Row::new("Text size").tip("Text size", "Scales text without changing the size of buttons and panels."), |ui| {
                    if let Some(i) = ui_kit::segmented_opts(ui, "text_scale", &opts, chosen, None, true) {
                        self.settings.text_scale = sizes[i];
                        apply_prefs(ui.ctx(), &self.settings);
                    }
                });
                l.row(Row::new("High contrast").tip("High contrast", "Opaque surfaces, brighter secondary text and stronger outlines for maximum legibility."), |ui| {
                    if ui_kit::switch(ui, &mut self.settings.high_contrast).changed() {
                        apply_prefs(ui.ctx(), &self.settings);
                    }
                });
                l.row(Row::new("Reduce motion").tip("Reduce motion", "Turns off sliding, easing and fade-in animations; things change at once."), |ui| {
                    if ui_kit::switch(ui, &mut self.settings.reduce_motion).changed() {
                        apply_prefs(ui.ctx(), &self.settings);
                    }
                });
                let language = self.settings.language;
                let choices: Vec<Choice> = crate::i18n::Language::ALL
                    .into_iter()
                    .map(|l| {
                        let note = match l {
                            crate::i18n::Language::System => crate::i18n::Language::System.resolved().label().to_owned(),
                            other => other.label().to_owned(),
                        };
                        Choice::new(l.label()).note(note)
                    })
                    .collect();
                let now = crate::i18n::Language::ALL.iter().position(|l| *l == language).unwrap_or(0);
                l.row(
                    Row::new(crate::i18n::t("Language"))
                        .tip(crate::i18n::t("Interface language"), "Choose the language for setup, diagnostics and other translated parts of NitroClip. English is complete; Spanish is being added in pieces, starting with the new setup and diagnostic screens.")
                        .note(crate::i18n::t("System follows your desktop")),
                    |ui| {
                        let field = ChoiceField { id: "language", choices, custom: None, width: 150.0 };
                        if let Some(Chosen::Choice(i)) = field.show(ui, Some(now), 0) {
                            self.settings.language = crate::i18n::Language::ALL[i];
                            crate::i18n::set_language(self.settings.language);
                        }
                    },
                );
            }
            if f.shows(&["open at login", "autostart", "startup", "start with", "start in the tray", "start in the menu bar", "start minimized", "start minimised"]) {
                let mut on = crate::autostart::is_on();
                let (r, _) = l.row(Row::new(crate::autostart::label()), |ui| ui_kit::switch(ui, &mut on));
                if r.changed()
                    && let Err(e) = crate::autostart::set(on)
                {
                    on = !on;
                    self.toast_error(format!("Couldn't change that: {e}"));
                }
                // Where it starts. Only with a tray: without one, its window
                // opens all the same (see `main`).
                let place = if cfg!(target_os = "macos") { "menu bar" } else { "tray" };
                let label = format!("Start in the {place}");
                let tip = format!("Started with the computer, it waits in the {place}: clipping and shortcuts work, and the window stays closed. Off: the window opens.");
                l.well("autostart_well", on && self.tray.is_some(), |l| {
                    l.row(Row::new(&label).kid().tip(&label, &tip), |ui| ui_kit::switch(ui, &mut self.settings.start_in_tray));
                });
            }
            if self.tray.is_some() && f.shows(&["closing the window", "tray", "menu bar", "quit"]) {
                let place = if cfg!(target_os = "macos") { "menu bar" } else { "tray" };
                l.row(Row::new("Closing the window").tip("Closing the window", "In the menu bar or tray, clipping and shortcuts keep working, so you can still save clips."), |ui| {
                    let keep = format!("Keeps it in the {place}");
                    let opts = [Seg::from(&*keep.leak()), Seg::from("Quits")];
                    if let Some(i) = ui_kit::segmented_opts(ui, "close_mode", &opts, usize::from(!self.settings.close_to_tray), None, true) {
                        self.settings.close_to_tray = i == 0;
                        self.settings.close_asked = true;
                    }
                });
            }
            if f.shows(&["discord", "activity", "rich presence"]) {
                let note = match (self.settings.discord_presence, self.presence.connected()) {
                    (false, _) => "",
                    (true, true) => "Showing on Discord",
                    (true, false) => "Discord isn't running",
                };
                let tip = "While NitroClip runs, your Discord profile shows NitroClip, or “Clipping Dispatch with NitroClip” while you clip or record a game, plus a button for others to get NitroClip. Needs Discord running.";
                l.row(Row::new("Discord activity").tip("Discord activity", tip).note(note), |ui| ui_kit::switch(ui, &mut self.settings.discord_presence));
            }
            if f.shows(&["notifications", "overlay", "on-screen", "indicator", "toast"]) {
                if crate::overlay::supported() {
                    l.row(
                        Row::new("On-screen notifications")
                            .tip("On-screen notifications", "Shows a small always-on-top indicator at the top-left for clip saved and clipping/recording started or stopped — including in fullscreen games. Also toggle it from the tray menu.")
                            .note("Top-left indicator for saves and clipping/recording (also in the tray menu)"),
                        |ui| ui_kit::switch(ui, &mut self.settings.overlay_enabled),
                    );
                } else {
                    let mut off = false;
                    l.row(
                        Row::new("On-screen notifications").note("Not available on Wayland in this build"),
                        |ui| {
                            ui.add_enabled_ui(false, |ui| ui_kit::switch(ui, &mut off));
                        },
                    );
                }
            }
            if f.shows(&["my shared clips", "shared links", "nitro share", "links", "revoke"]) {
                self.ensure_nitro_links();
                let n = self.nitro.saved_links.len();
                let note = if n == 0 {
                    "No Nitro share links saved. Shared links appear here with Copy, Open and Revoke.".to_owned()
                } else if n == 1 {
                    "1 shared link with Nitro, with Copy, Open and Revoke".to_owned()
                } else {
                    format!("{n} shared links with Nitro, with Copy, Open and Revoke")
                };
                l.row(Row::new("My shared clips").note(note), |ui| {
                    if Btn::normal("Manage").small().show(ui).clicked() { self.nitro.links_open = true; }
                });
            }
            if f.shows(&["share link", "sharing", "expiry", "expire", "vertical", "9:16", "tiktok", "shorts", "nitro share"]) {
                let hours = [0u32, 24, 168, 720];
                let labels = ["Never", "24 hours", "7 days", "30 days"];
                let chosen = hours.iter().position(|h| *h == self.settings.nitro_share_expiry_hours).unwrap_or(0);
                let opts: Vec<Seg> = labels.iter().map(|l| Seg::from(*l)).collect();
                l.row(Row::new("Share link expiry").tip("Share link expiry", "Nitro share links stop working after this many hours."), |ui| {
                    if let Some(i) = ui_kit::segmented_opts(ui, "nitro_share_expiry", &opts, chosen, None, true) {
                        self.settings.nitro_share_expiry_hours = hours[i];
                    }
                });
                l.row(Row::new("Vertical 9:16 share copy").tip("Vertical 9:16 share copy", "Centre-crop the browser share copy to vertical 9:16 for TikTok/Shorts. The master clip stays untouched; your Discord/cloud links keep their normal shape."), |ui| ui_kit::switch(ui, &mut self.settings.nitro_share_vertical));
            }
            if f.shows(&["discord webhook", "webhook", "discord embed", "post to discord", "sharing"]) {
                let mut draft = self.webhook_draft.clone().unwrap_or_else(|| crate::discord_webhook::url(&self.settings));
                let note = self.webhook_status.clone().unwrap_or_else(|| {
                    "Rich clip embeds from the Share dialog; the webhook URL is a secret kept in the OS credential store".to_owned()
                });
                l.row(Row::new("Discord webhook").tip("Discord webhook", "Paste a Discord channel webhook URL to post rich clip embeds (title, preview picture, game, length and share link) from the Share dialog. Stored as a secret and never logged.").note(note), |ui| {
                    let out = ui_kit::text_field(ui, &mut draft, "https://discord.com/api/webhooks/…");
                    if Btn::normal("Save").small().show(ui).clicked() || (out.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        match crate::discord_webhook::set_url(&mut self.settings, &draft) {
                            Ok(()) => {
                                self.webhook_draft = Some(draft.trim().to_owned());
                                self.webhook_status = Some(if draft.trim().is_empty() { "Webhook cleared".to_owned() } else { "Webhook saved".to_owned() });
                            }
                            Err(e) => self.webhook_status = Some(e),
                        }
                    }
                });
                self.webhook_draft = Some(draft);
                l.row(Row::new("Post to Discord on share").tip("Post to Discord on share", "Automatically post a rich embed after a clip is uploaded with Share to Nitro. The Share dialog also has a Post to Discord button for existing links."), |ui| ui_kit::switch(ui, &mut self.settings.discord_webhook_auto));
            }
        });
        if ui_kit::take_row_go(ui.ctx(), "Background contrast")
            && let Some(s) = crate::background::suggested_dim(ui.ctx(), &self.settings.background_image)
        {
            self.settings.background_dim = s;
            self.settings.background_auto_dim = false;
        }
    }

    /// The version and its updates, the license, and going back to the
    /// defaults, last.
    fn about_group(&mut self, ui: &mut egui::Ui, f: &Filter) {
        use crate::update::Status;
        let status = self.updater.status();
        let line = match &status {
            Status::Unavailable => "Development build: updates only come to the installed app.".to_owned(),
            Status::Idle => "Updates install when you quit, never mid-game.".to_owned(),
            Status::Checking => "Checking for updates…".to_owned(),
            Status::Downloading(p) => format!("Downloading an update… {p}%"),
            Status::UpToDate => "You have the latest version.".to_owned(),
            Status::Ready(v) => format!("Version {v} is ready and installs when you quit NitroClip."),
            Status::Failed(e) => e.clone(),
        };
        let idle = self.rec_state.idle();
        let about_ctx = ui.ctx().clone();
        let mut next_channel = None;
        let mut history_view: Option<String> = None;
        let mut export_diag = false;
        ui_kit::list(ui, "about", |l| {
            if f.shows(&["update", "version", "what's new", "show what's new", "changelog", "release history"]) {
                let title = format!("NitroClip {}", self.updater.version());
                l.row(Row::new(&title).note(line.clone()), |ui| {
                    if Btn::ghost("What's new").small().tip("Read the release notes for this version").show(ui).clicked() {
                        let current = env!("CARGO_PKG_VERSION");
                        if crate::changelog::entry_for(current).is_some() {
                            history_view = Some(current.to_owned());
                        } else {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(format!("{}/releases", crate::update::REPO)));
                        }
                    }
                    match status {
                        Status::Ready(_) => {
                            let busy = if self.rec_state.streaming {
                                Some("End your stream first".to_owned())
                            } else {
                                self.rec_state.recording.then(|| "Finish your recording first".to_owned())
                            };
                            if Btn::normal("Restart now").small().tip("Restart into the new version").locked(busy).show(ui).clicked() && self.updater.install_on_exit(true) {
                                self.quit(ui.ctx());
                            }
                            if Btn::ghost("Skip this version").small().tip("Don't offer this version again; the downloaded update is discarded").show(ui).clicked() {
                                self.updater.skip_ready();
                            }
                        }
                        Status::Unavailable => {}
                        _ => {
                            let busy = matches!(status, Status::Checking | Status::Downloading(_));
                            if Btn::normal("Check now").small().enabled(!busy).show(ui).clicked() {
                                self.updater.check();
                            }
                        }
                    }
                });
                if let Some(notes) = self.updater.notes() {
                    let notes = notes.trim();
                    if !notes.is_empty() {
                        let shown: String = notes.chars().take(1400).collect();
                        l.row(Row::new("Update notes").note(shown), |_| {});
                    }
                }
                if let Some(version) = self.updater.skipped_version() {
                    l.row(Row::new("Skipped update").note(format!("Version {version} won't be offered again.")), |ui| {
                        if Btn::normal("Offer again").small().tip("Forget the skipped version and check for updates now").show(ui).clicked() {
                            self.updater.unskip();
                        }
                    });
                }
                for version in crate::update_sign::bad_versions_active() {
                    l.row(
                        Row::new("Blocked update")
                            .tip("Blocked update", "This version crashed on first launch, so it is not offered again until its 7-day block expires or you try it again.")
                            .note(format!("Version {version} crashed on first launch and won't be offered.")),
                        |ui| {
                            if Btn::normal("Try this version again").small().show(ui).clicked() {
                                crate::update_sign::clear_bad_version(&version);
                                self.updater.check();
                            }
                        },
                    );
                }
                l.row(Row::new("Update automatically"), |ui| ui_kit::switch(ui, &mut self.settings.auto_update));
                l.row(
                    Row::new("Show what's new after updates")
                        .tip("Show what's new after updates", "After an update, show a What's new window with the release notes for the new version and any versions you skipped. First installs skip it."),
                    |ui| ui_kit::switch(ui, &mut self.settings.show_whats_new),
                );
                let report_note = if self.settings.update_health_reports {
                    "On — anonymous counts only (no identifiers, clips or account)"
                } else {
                    "Off — nothing is sent"
                };
                l.row(
                    Row::new("Share update health")
                        .tip("Share update health", "Off by default. When on, NitroClip sends tiny anonymous update health counts (version, platform, channel and whether a new version started or crashed on first launch) to clips.nitrocmd.app so a bad rollout can be paused automatically. No clip data, account, install id or IP is stored.")
                        .note(report_note),
                    |ui| {
                        let mut on = self.settings.update_health_reports;
                        if ui_kit::switch(ui, &mut on).changed() {
                            self.settings.update_health_reports = on;
                            self.updater.set_health_reports(on);
                        }
                    },
                );
                let channel = self.settings.update_channel;
                l.row(
                    Row::new("Update channel")
                        .tip("Update channel", "Stable receives tested releases only. Beta also receives prerelease builds, and falls back to stable when no newer beta exists.")
                        .note(if channel == settings::UpdateChannel::Beta { "Beta: prerelease builds" } else { "Stable: tested releases only" }),
                    |ui| {
                        let field = ChoiceField {
                            id: "update_channel",
                            choices: vec![
                                Choice::new("Stable").note("Tested releases"),
                                Choice::new("Beta").note("Prerelease builds too"),
                            ],
                            custom: None,
                            width: 150.0,
                        };
                        let now = usize::from(channel == settings::UpdateChannel::Beta);
                        if let Some(Chosen::Choice(i)) = field.show(ui, Some(now), 0) {
                            let picked = if i == 0 { settings::UpdateChannel::Stable } else { settings::UpdateChannel::Beta };
                            if picked != channel {
                                next_channel = Some(picked);
                            }
                        }
                    },
                );
            }
            if f.shows(&["release history", "changelog", "what's new"]) {
                let entries = crate::changelog::entries();
                l.row(
                    Row::new("Release history")
                        .tip("Release history", "Release notes embedded in this build for recent NitroClip versions.")
                        .note(format!("{} version{} in this build", entries.len(), if entries.len() == 1 { "" } else { "s" })),
                    |_| {},
                );
                for entry in entries {
                    let date = if entry.date.is_empty() { "Release notes".to_owned() } else { entry.date.clone() };
                    l.row(Row::new(&entry.version).note(date), |ui| {
                        if Btn::ghost("View").small().show(ui).clicked() {
                            history_view = Some(entry.version.clone());
                        }
                    });
                }
            }
            // The NitroClip license key's state and offline grace.
            if f.shows(&["license key", "license status", "offline grace", "grace", "last verified", "verified", "expires", "expiry", "retry", "license", "licence", "about"]) {
                let status = self.license.status();
                about_ctx.request_repaint_after(std::time::Duration::from_secs(1));
                let state = match &status.phase {
                    crate::license::Phase::Checking => "Checking with the license server…".to_owned(),
                    crate::license::Phase::Active { .. } => "Active".to_owned(),
                    crate::license::Phase::Locked { error } => match error {
                        Some(e) => format!("Locked: {e}"),
                        None if status.has_key => "Locked".to_owned(),
                        None => "No license key saved".to_owned(),
                    },
                };
                let expires = match status.expires_at.as_deref() {
                    Some("Lifetime") | Some("") | None => "Lifetime / not reported".to_owned(),
                    Some(s) => chrono::DateTime::parse_from_rfc3339(s)
                        .map(|d| d.with_timezone(&chrono::Local).format("%b %-d, %Y · %H:%M").to_string())
                        .unwrap_or_else(|_| s.to_owned()),
                };
                let verified = status.verified_at.map_or_else(|| "Never".to_owned(), |t| crate::nitro_links::fmt_date(t as i64));
                let grace = match status.grace_remaining {
                    Some(d) => {
                        let s = d.as_secs();
                        if s >= 86400 { format!("{}d {}h left", s / 86400, (s % 86400) / 3600) }
                        else if s >= 3600 { format!("{}h {}m left", s / 3600, (s % 3600) / 60) }
                        else { format!("{}m left", s / 60) }
                    }
                    None if status.verified_at.is_some() => "Ended — connect to verify".to_owned(),
                    None => "Not available yet".to_owned(),
                };
                let checking = matches!(&status.phase, crate::license::Phase::Checking);
                let can_retry = status.has_key && !checking;
                l.row(Row::new("License status").note(state), |ui| {
                    if Btn::normal(if checking { "Checking…" } else { "Retry now" }).small().enabled(can_retry).tip("Verify the saved license key with the license server now").show(ui).clicked() {
                        self.license.retry_now(ui.ctx());
                    }
                });
                l.row(Row::new("License expires").note(expires), |_| {});
                l.row(Row::new("Last verified").note(verified), |_| {});
                l.row(Row::new("Offline grace").note(grace), |_| {});
            }
            // A user-initiated crash/log bundle: saved locally, never sent.
            if f.shows(&["diagnostics", "diagnostic", "bundle", "logs", "log zip", "crash", "report", "export"]) {
                l.row(
                    Row::new(crate::i18n::t("Diagnostics bundle"))
                        .tip(
                            crate::i18n::t("Export diagnostics"),
                            crate::i18n::t("Share logs and system info for a bug report. Secrets and tokens are removed."),
                        )
                        .note(crate::i18n::t("Logs, system info and redacted settings for a bug report")),
                    |ui| {
                        if Btn::normal(crate::i18n::t("Export…")).small().id("export_diagnostics").show(ui).clicked() {
                            export_diag = true;
                        }
                    },
                );
            }
            // The copyright notice the GPL asks copies to keep showing.
            if f.shows(&["license", "licence", "about", "source code", "copyright", "open source"]) {
                l.row(Row::new("License").note("© Kaillr. Free software under the GNU GPL, version 3 or later. NitroClip is an unofficial fork of HasteClip."), |ui| {
                    if Btn::ghost("Source code").small().show(ui).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(crate::update::REPO));
                    }
                });
            }
            if f.shows(&["reset", "defaults"]) {
                l.row(Row::new("Reset all settings").note("Your clips, folders, sources and stream keys are kept."), |ui| {
                    let b = Btn::new(Kind::DangerText, "Reset…").small().tip("Back to the defaults").locked((!idle).then(|| "Stop capturing first".to_owned()));
                    if b.show(ui).clicked() {
                        self.confirm_reset = true;
                    }
                });
            }
        });
        if export_diag {
            self.export_diagnostics();
        }
        if let Some(version) = history_view {
            self.changelog_view = Some(version);
        }
        if let Some(channel) = next_channel {
            self.settings.update_channel = channel;
            self.updater = crate::update::Updater::new(about_ctx, self.settings.auto_update, channel, self.settings.update_health_reports);
        }
    }

    /// The clip length: type any length (digits fill the clock: "230" is 2:30)
    /// or pick one.
    fn length_field(&mut self, ui: &mut egui::Ui) {
        let field = ValueField {
            id: egui::Id::new("vf_length"),
            value: f64::from(self.settings.replay_seconds),
            decimals: 0,
            range: 5.0..=3600.0,
            unit: "",
            width: 116.0,
            // ↑ ↓ aren't in the text font: the icon font's arrows stand in.
            hint: &format!("Type the digits: 230 is 2:30. {} {} change the part chosen", theme::icon::ARROW_UP, theme::icon::ARROW_DOWN),
            presets: REPLAY_CHOICES.iter().map(|&s| Preset::new(length_words(s), f64::from(s))).collect(),
        };
        if let Some(v) = field.show_time(ui) {
            self.settings.replay_seconds = v.round() as u32;
        }
    }

    /// The aspect ratio recordings are made in: picked, nothing to type (the
    /// screen's, or a common one), or two numbers of your own (Custom), each
    /// in its own box.
    fn shape_field(&mut self, ui: &mut egui::Ui, screen: Option<(u32, u32)>) {
        // A custom size is its own shape: shown, not picked.
        if let Some((w, h)) = self.settings.resolution.exact() {
            ui.add_enabled_ui(false, |ui| ui_kit::select(ui, &ratio_label(w, h), 150.0)).inner.on_disabled_hover_text("Your custom size sets it. Pick a resolution in p to choose one.");
            return;
        }
        // Custom starts from the screen's own shape: nothing changes till it's typed.
        let same = screen.map_or(String::new(), |(w, h)| format!("{w}×{h}"));
        let from = screen.map_or([16, 9], |(w, h)| ui_kit::ratio_of(w as f64 / h.max(1) as f64));
        if let Some(shape) = ui_kit::ratio_field(ui, "video_shape", (SAME_AS_SCREEN, &same), self.settings.shape, from) {
            self.settings.shape = shape;
        }
    }

    /// The resolution: Native or one in p, in the aspect ratio chosen,
    /// picked from its menu; or a size of its own, its width and height in
    /// boxes beside it (the shape kept, if its link's on).
    fn resolution_field(&mut self, ui: &mut egui::Ui) {
        let r = self.settings.resolution;
        let exact = r.exact();
        // Native in the aspect ratio chosen (a custom size isn't one).
        let aspect = capture::VideoSize { shape: self.settings.aspect_shape(), ..Default::default() };
        let native = capture::frame_size(&self.video_source(), aspect);
        let shown = if exact.is_some() { "Custom".to_owned() } else { r.label() };
        let menu = ui_kit::select(ui, &shown, if exact.is_some() { 110.0 } else { 150.0 });
        let mut picked = None;
        ui_kit::menu_popup(&menu, false, 260.0, |ui| {
            for p in OutputResolution::PRESETS {
                let note = match (p, native) {
                    (OutputResolution::Native, Some((w, h))) => format!("{w}×{h}"),
                    _ => p.note().to_owned(),
                };
                if Item::new(p.label()).check(exact.is_none() && p.short_side() == r.short_side()).value(note).show(ui).clicked() {
                    picked = Some(p);
                }
            }
            ui_kit::menu_sep(ui);
            // From the size it records at now, the width chosen to type over.
            if Item::new("Custom size…").check(exact.is_some()).value("any width and height").show(ui).clicked() && exact.is_none() {
                let (w, h) = self.recorded_size().unwrap_or((1920, 1080));
                picked = Some(OutputResolution::Exact(w & !1, h & !1));
                ui_kit::type_in_size(ui.ctx(), "res_size");
            }
        });
        if let Some(p) = picked {
            self.settings.resolution = p;
        }
        if let Some(size) = self.settings.resolution.exact()
            && let Some((w, h)) = ui_kit::size_field(ui, "res_size", size, 144..=capture::MAX_SIDE, 144..=capture::MAX_SIDE)
        {
            self.settings.resolution = OutputResolution::Exact(w, h);
        }
    }

    fn fps_field(&mut self, ui: &mut egui::Ui) {
        let fps = self.settings.fps;
        let hz = capture::display_refresh(&self.video_source());
        let choices = settings::fps_choices(hz);
        let max = settings::MAX_FPS;
        let hint = format!("Any frame rate from 10 to {max}");
        let field = ValueField {
            id: egui::Id::new("vf_fps"),
            value: f64::from(fps),
            decimals: 0,
            range: 10.0..=f64::from(max),
            unit: "fps",
            width: 104.0,
            hint: &hint,
            presets: choices.iter().map(|&f| Preset::new(format!("{f} fps"), f64::from(f)).note(hz.filter(|hz| f > *hz).map_or(String::new(), |hz| format!("above {hz} Hz")))).collect(),
        };
        if let Some(v) = field.show(ui) {
            self.settings.fps = v as u32;
        }
    }

    /// Smaller / Balanced / High, worked out from the picture's size and
    /// frame rate, and the bitrate itself to type.
    fn quality_field(&mut self, ui: &mut egui::Ui, rec: Option<u32>, preset: Option<usize>) {
        let mbps = self.settings.video_bitrate_mbps;
        let presets: Vec<(&str, u32)> = rec.map_or(Vec::new(), |r| vec![("Smaller", round_mbps(r as f64 * 0.5)), ("Balanced", r), ("High", round_mbps(r as f64 * 2.0))]);
        let field = ValueField {
            id: egui::Id::new("vf_mbps"),
            value: f64::from(mbps),
            decimals: 0,
            range: 1.0..=300.0,
            unit: "Mbps",
            width: 104.0,
            hint: "Any bitrate from 1 to 300 Mbps",
            presets: presets.iter().map(|&(n, m)| Preset::new(n, f64::from(m)).note(format!("{m} Mbps"))).collect(),
        };
        if let Some(v) = field.show(ui) {
            self.settings.video_bitrate_mbps = v as u32;
        }
        if !presets.is_empty() {
            let opts: Vec<Seg> = presets.iter().map(|(n, _)| Seg { icon: None, label: n, tip: None }).collect();
            if let Some(i) = ui_kit::segmented_opts(ui, "quality_preset", &opts, preset.unwrap_or(usize::MAX), None, ui.is_enabled()) {
                self.settings.video_bitrate_mbps = presets[i].1;
            }
        }
    }

    /// Frame blending: Off, or one of the rates it can capture at, picked.
    /// They're whole multiples of the frame rate, so there's nothing of your
    /// own to type.
    fn blend_field(&mut self, ui: &mut egui::Ui, choices: &[u32]) {
        let fps = self.settings.fps;
        let samples = self.settings.blend_samples();
        // After the frame rate changed: the nearest multiple of it.
        if samples > 1 {
            self.settings.blend_fps = fps * samples;
        }
        let used = choices.iter().copied().filter(|&r| r <= fps * samples).max().filter(|_| samples > 1);
        let mut list = vec![Choice::new("Off")];
        list.extend(choices.iter().map(|r| Choice::new(format!("From {r} fps"))));
        let now = used.and_then(|r| choices.iter().position(|c| *c == r)).map_or(0, |i| i + 1);
        let field = ChoiceField { id: "vf_blend", choices: list, custom: None, width: 150.0 };
        match field.show(ui, Some(now), 0) {
            Some(Chosen::Choice(0)) => self.settings.blend_fps = 0,
            Some(Chosen::Choice(i)) => self.settings.blend_fps = choices[i - 1],
            _ => {}
        }
    }

    /// What's wrong with a shortcut, if anything.
    fn shortcut_problem(&self, action: ShortcutAction) -> Option<String> {
        let listening = self.recording_shortcut.map(|(a, _)| a) == Some(action);
        match (listening, self.recording_shortcut.and_then(|(_, e)| e)) {
            (true, Some(e)) => Some(e.to_owned()),
            (false, _) => {
                if let Some(e) = self.hotkeys.as_ref().ok().and_then(|h| h.error_for(action)) {
                    return Some(format!("Not working: {e}."));
                }
                // The desktop has the last word on Wayland: say if it chose
                // differently (where it isn't told from here).
                if self.hotkeys.as_ref().is_ok_and(|h| h.keys_set_here()) {
                    return None;
                }
                let current = self.settings.shortcuts.get(action).to_owned();
                let keys = self.hotkeys.as_ref().ok().and_then(|h| h.assigned(action))?;
                let asked = shortcuts::label(&current);
                let same = |a: &str, b: &str| a.replace([' ', '+'], "").eq_ignore_ascii_case(&b.replace([' ', '+'], ""));
                (!same(&asked, &keys)).then(|| format!("Your desktop set it to {keys}"))
            }
            _ => None,
        }
    }

    /// The size recordings come out at with the chosen resolution, when the
    /// display is known.
    pub(crate) fn recorded_size(&self) -> Option<(u32, u32)> {
        capture::frame_size(&self.video_source(), self.settings.video_size())
    }

    /// A bitrate that looks good for the recorded size, frame rate, and the
    /// codec chosen, in Mbps, rounded to something readable.
    fn recommended_mbps(&self) -> Option<u32> {
        let (w, h) = self.recorded_size()?;
        Some(recommended_mbps_for(w, h, self.settings.fps, self.settings.codec))
    }

    /// The codec recordings use: AV1 where it's chosen and something here
    /// records it with the encoder chosen ([`records_av1`]), else H.264 (the
    /// note under Video codec says so). Not found out yet (it is at start):
    /// AV1, and the capture makes H.264 itself where no AV1 encoder starts.
    pub(crate) fn recording_codec(&self) -> settings::VideoCodec {
        match (self.settings.codec, capture::av1_support_now()) {
            (settings::VideoCodec::Av1, Some(av1)) if !records_av1(av1, self.settings.encoder) => settings::VideoCodec::H264,
            (codec, _) => codec,
        }
    }

    /// The bitrate recordings use, in Mbps: the one set, or where AV1 is set
    /// but recordings are H.264 ([`Self::recording_codec`]), its H.264 match:
    /// a quality preset the same preset, any other bitrate the same detail.
    pub(crate) fn recording_mbps(&self) -> u32 {
        let (set, used) = (self.settings.codec, self.recording_codec());
        let mbps = self.settings.video_bitrate_mbps;
        if set == used {
            return mbps;
        }
        let rec = |c| self.recorded_size().map(|(w, h)| recommended_mbps_for(w, h, self.settings.fps, c));
        match (rec(set).and_then(|r| preset_index(mbps, r)), rec(used)) {
            (Some(i), Some(r)) => presets_for(r)[i],
            _ => ((mbps as f64 * bits_per_pixel(used) / bits_per_pixel(set)).round() as u32).max(1),
        }
    }

    /// One shortcut: its keys as keycaps (click, then press new ones), and
    /// a menu to turn it off or back to the default (to take it away, for
    /// one of the more Save clip ones). A Save clip one has its length
    /// between the two.
    fn shortcut_editor(&mut self, ui: &mut egui::Ui, action: ShortcutAction) {
        let listening = self.recording_shortcut.map(|(a, _)| a) == Some(action);
        let current = self.settings.shortcuts.get(action).to_owned();
        let default = settings::Shortcuts::default().get(action).to_owned();
        if listening {
            if Btn::ghost("Cancel").small().show(ui).clicked() {
                self.recording_shortcut = None;
            }
        } else {
            // Off by default: turning it off is going back.
            let added = matches!(action, ShortcutAction::MoreClip(_));
            let tip = if added { "Turn off, or remove" } else if default.is_empty() { "Turn off" } else { "Turn off, or back to the default" };
            let more = Btn::icon(Kind::Ghost, icon::DOTS_THREE).small().tip(tip).show(ui);
            ui_kit::menu_popup(&more, false, 240.0, |ui| {
                if Item::new("Turn off").icon(icon::PROHIBIT).enabled(!current.is_empty()).show(ui).clicked() {
                    self.settings.shortcuts.set(action, String::new());
                }
                let def = shortcuts::keys(&default).map(|k| ui_kit::key_text(&k)).unwrap_or_default();
                if !default.is_empty() && Item::new("Back to the default").icon(icon::ARROW_COUNTER_CLOCKWISE).enabled(current != default).value(def).show(ui).clicked() {
                    self.settings.shortcuts.set(action, default.clone());
                }
                if let ShortcutAction::MoreClip(i) = action
                    && Item::new("Remove").icon(icon::TRASH).danger().show(ui).clicked()
                {
                    let i = usize::from(i);
                    if i < self.settings.shortcuts.more_clips.len() {
                        self.settings.shortcuts.more_clips.remove(i);
                    }
                    // The ones after it move up a place.
                    self.recording_shortcut = None;
                }
            });
        }
        if action.saves_clip() {
            self.clip_length_field(ui, action);
        }
        let keys = shortcuts::keys(&current).unwrap_or_default();
        let tip = if listening { "Press the new shortcut. Esc cancels." } else { "Click, then press the new shortcut" };
        let r = ui_kit::keycaps(ui, &keys, listening).on_hover_text(tip);
        if r.clicked() {
            self.recording_shortcut = if listening { None } else { Some((action, None)) };
        }
        if listening {
            self.listen_for_shortcut(ui, action);
        }
    }

    /// While recording a shortcut: take the next key press (with its modifiers).
    fn listen_for_shortcut(&mut self, ui: &mut egui::Ui, action: ShortcutAction) {
        let pressed = ui.input_mut(|i| {
            let mut found = None;
            i.events.retain(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } if found.is_none() => {
                    found = Some((*key, *modifiers));
                    false
                }
                _ => true,
            });
            found
        });
        let Some((key, mods)) = pressed else { return };
        if key == egui::Key::Escape && mods.is_none() {
            self.recording_shortcut = None;
            return;
        }
        match shortcuts::from_press(key, mods) {
            Ok(text) => {
                // Taking a shortcut another action uses moves it here.
                for other in self.settings.shortcuts.actions() {
                    if other != action && self.settings.shortcuts.get(other) == text {
                        self.settings.shortcuts.set(other, String::new());
                    }
                }
                self.settings.shortcuts.set(action, text);
                self.recording_shortcut = None;
                self.toast_icon(icon::KEYBOARD, "Shortcut changed");
            }
            Err(e) => self.recording_shortcut = Some((action, Some(e))),
        }
    }

    /// Expected size of `secs` of capture: video at the target bitrate plus every
    /// audio track the current sources record. The encoder aims for that bitrate
    /// on average, spending less on a still screen and more on fast motion.
    fn estimated_bytes(&self, secs: f64) -> f64 {
        let tracks = capture::sources::track_layout(&self.capture_sources()).0.len() as f64;
        let bits_per_s = self.recording_mbps() as f64 * 1e6 + tracks * capture::AUDIO_BITRATE as f64;
        // ~1% for the container.
        bits_per_s / 8.0 * secs * 1.01
    }

    /// First time "Delete for good" is chosen: make sure it's understood that
    /// clips will skip the Recycle Bin (each deletion still asks first).
    fn confirm_delete_permanently_dialog(&mut self, ctx: &egui::Context) {
        let id = egui::Id::new(CONFIRM_DELETE_PERMANENT);
        if !ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
            return;
        }
        let bin = crate::store::bin_name();
        let mut choose_bin = false;
        let modal = ui_kit::dialog(ctx, "confirm_delete_permanently", 420.0, |ui| {
            ui_kit::dialog_title(ui, "Delete clips for good?");
            ui_kit::dialog_text(ui, &format!("Clips you delete will skip the {bin} and can't be brought back. NitroClip still asks before each deletion. You can switch back to the {bin} any time in Settings."));
            ui_kit::dialog_buttons(ui, |ui| {
                if ui.add(ui_kit::danger_button("Delete for good")).clicked() {
                    self.settings.delete_permanently = true;
                    ctx.data_mut(|d| d.insert_temp(id, false));
                }
                if ui.add(ui_kit::button("Keep using the bin", false).ghost()).clicked() {
                    choose_bin = true;
                    ctx.data_mut(|d| d.insert_temp(id, false));
                }
            });
        });
        if choose_bin || modal.dismissed() {
            self.settings.delete_permanently = false;
            ctx.data_mut(|d| d.insert_temp(id, false));
        }
    }

    fn reset_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_reset {
            return;
        }
        let modal = ui_kit::dialog(ctx, "reset_settings", 400.0, |ui| {
            ui_kit::dialog_title(ui, "Reset all settings?");
            ui_kit::dialog_text(ui, "Clipping, video, saving and shortcuts go back to their defaults. Your clips, folders, presets with their scenes, sources and sound, and where you stream to are kept.");
            ui_kit::dialog_buttons(ui, |ui| {
                if ui.add(ui_kit::danger_button("Reset")).clicked() {
                    let mut fresh = settings::RecordSettings::default();
                    fresh.output_dir = self.settings.output_dir.clone();
                    fresh.game_folders = std::mem::take(&mut self.settings.game_folders);
                    fresh.keep_presets_from(&mut self.settings);
                    fresh.camera_controls = std::mem::take(&mut self.settings.camera_controls);
                    fresh.save_sound.custom = std::mem::take(&mut self.settings.save_sound.custom);
                    fresh.library_sort = self.settings.library_sort;
                    fresh.last_seen_version = self.settings.last_seen_version.clone();
                    fresh.show_whats_new = self.settings.show_whats_new;
                    // Not a preference: setup doesn't run again after a reset,
                    // and the chosen language stays.
                    fresh.onboarding_done = true;
                    fresh.language = self.settings.language;
                    fresh.stream.destinations = std::mem::take(&mut self.settings.stream.destinations);
                    // Not a setting: a star asked for and answered stays answered.
                    fresh.star = std::mem::take(&mut self.settings.star);
                    if !self.settings.background_image.is_empty() {
                        crate::background::delete(&self.settings.background_image);
                    }
                    self.settings = fresh;
                    self.confirm_reset = false;
                    ui_kit::apply_theme(ui.ctx(), self.settings.theme);
                    apply_prefs(ui.ctx(), &self.settings);
                    self.toast_icon(icon::ARROW_COUNTER_CLOCKWISE, "Settings reset to defaults");
                }
                if ui.add(ui_kit::button("Cancel", false).ghost()).clicked() {
                    self.confirm_reset = false;
                }
            });
        });
        if modal.dismissed() {
            self.confirm_reset = false;
        }
    }

}

const CONFIRM_DELETE_PERMANENT: &str = "settings_confirm_delete_permanently";

/// An optional number as a menu choice: Default, common presets, or a typed
/// number of your own (the app's Inputs guide).
fn option_number_choice(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut Option<u32>,
    presets: &[u32],
    unit: &str,
    range: std::ops::RangeInclusive<u32>,
    hint: &str,
) {
    let choices: Vec<Choice> = std::iter::once(Choice::new("Default"))
        .chain(presets.iter().map(|v| Choice::new(format!("{v} {unit}"))))
        .chain(std::iter::once(Choice::new("Custom…").note(hint)))
        .collect();
    let now = match *value {
        None => Some(0),
        Some(v) => presets.iter().position(|p| *p == v).map(|i| i + 1),
    };
    let number = value.unwrap_or_else(|| presets.first().copied().unwrap_or(*range.start()));
    let field = ChoiceField {
        id,
        choices,
        custom: Some(ui_kit::Custom { unit, range, note: hint }),
        width: 140.0,
    };
    if let Some(chosen) = field.show(ui, now, number) {
        *value = match chosen {
            Chosen::Choice(0) => None,
            Chosen::Choice(i) => presets.get(i - 1).copied(),
            Chosen::Number(n) => Some(n),
        };
    }
}

fn sample_words(n: usize) -> String {
    if n == 1 { "1 sample".to_owned() } else { format!("{n} samples") }
}

fn shorten_home(path: &str) -> String {
    let home = dirs::home_dir().map(|h| h.display().to_string()).unwrap_or_default();
    if !home.is_empty() && path.starts_with(&home) { format!("~{}", &path[home.len()..]) } else { path.to_owned() }
}

fn apply_prefs(ctx: &egui::Context, settings: &crate::settings::RecordSettings) {
    crate::i18n::set_language(settings.language);
    ui_kit::apply_display_prefs(ctx, settings.ui_scale, settings.text_scale, settings.high_contrast, settings.reduce_motion);
}

fn open_with_system(uri: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        let _ = std::process::Command::new("cmd").args(["/C", "start", "", uri]).creation_flags(0x0800_0000).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(uri).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(uri).spawn();
    }
}

fn open_sound_settings() {
    #[cfg(target_os = "windows")]
    open_with_system("ms-settings:sound");
    #[cfg(target_os = "macos")]
    open_with_system("x-apple.systempreferences:com.apple.Sound-Settings.extension");
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if std::process::Command::new("pavucontrol").spawn().is_err() {
            let _ = std::process::Command::new("gnome-control-center").arg("sound").spawn();
        }
    }
}

fn open_steam_settings() {
    open_with_system("steam://open/settings");
}

/// A pane in the panel: its icon and name, as Clips lists its games, the
/// chosen one a shade darker than the card. `found`, while searching: whether
/// the search found something in it (it's lit, else dimmed). `locked`: why
/// its settings can't change now (a lock at its end).
fn pane_row(ui: &mut egui::Ui, pane: Pane, chosen: bool, found: Option<bool>, locked: Option<&str>) -> egui::Response {
    let p = theme::pal(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), egui::Sense::hover());
    let resp = ui.interact(rect, egui::Id::new(("settings_pane", pane.label())), egui::Sense::click());
    let hv = theme::toggle(ui.ctx(), resp.id.with("hv"), resp.hovered(), theme::FAST);
    let on = theme::toggle(ui.ctx(), resp.id.with("on"), chosen, theme::NORMAL);
    let lit = theme::toggle(ui.ctx(), resp.id.with("lit"), found == Some(true), theme::FAST);
    let dim = theme::toggle(ui.ctx(), resp.id.with("dim"), found == Some(false), theme::FAST);
    if hv > 0.0 && !chosen {
        ui.painter().rect_filled(rect, ui_kit::RADIUS, theme::fade(p.sb_hover, hv));
    }
    if on > 0.0 {
        ui.painter().rect_filled(rect, ui_kit::RADIUS, theme::fade(p.sb_sel, on));
        ui.painter().rect_stroke(rect, ui_kit::RADIUS, egui::Stroke::new(1.0, theme::fade(p.primary, 0.6 * on)), egui::StrokeKind::Inside);
    }
    let rest = theme::mix(theme::mix(p.text2, p.text3, dim), p.text, lit);
    let text = theme::mix(theme::mix(rest, p.text, hv), p.text, on);
    let lead = Pos2::new(rect.left() + 8.0 + 11.0, rect.center().y);
    ui.painter().text(lead, Align2::CENTER_CENTER, pane.icon(), FontId::new(17.0, theme::fill_family()), text);
    let w = if chosen { W::Medium } else { W::Regular };
    ui.painter().text(Pos2::new(lead.x + 22.0, rect.center().y), Align2::LEFT_CENTER, pane.label(), theme::font(13.5, w), text);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, chosen, pane.label()));
    if resp.has_focus() {
        ui_kit::focus_ring(ui, rect, ui_kit::RADIUS, true);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    match locked {
        Some(why) => {
            ui.painter().text(Pos2::new(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, icon::LOCK_SIMPLE, FontId::proportional(13.0), p.text3);
            resp.on_hover_text(why)
        }
        None => resp,
    }
}

/// Blend's tips: how each frame's pictures are weighed (Settings, and Export
/// in the editor).
pub const BLEND_TIP: &str = "How the pictures in each frame are weighed. Even: all the same, so a frame shows just its own moment, and a moving thing's trail ends sharply where the next frame's starts. Soft: the middle of the frame's moment counts most, fading out into the frames either side, so one frame hands over smoothly to the next, a little blurrier.";
pub const BLEND_EVEN_TIP: &str = "Every picture counts the same: each frame's trail ends sharply";
pub const BLEND_SOFT_TIP: &str = "The middle of each frame counts most, fading into the frames either side: smoother, a little blurrier";

/// Resolution's tip.
const RESOLUTION_TIP: &str = "Lower makes smaller files that are quicker to share. Native keeps every pixel of your display. 1080p is 1920×1080 widescreen and 1080×1920 upright. A custom size records at exactly the width and height you give it, whatever your display is.";

/// A custom size's shape, as a ratio when it's a readable one ("16:9",
/// "64:27"), else to two places ("1.78:1").
fn ratio_label(w: u32, h: u32) -> String {
    let gcd = |mut a: u32, mut b: u32| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a.max(1)
    };
    let g = gcd(w, h);
    let (rw, rh) = (w / g, h / g);
    if rw <= 99 && rh <= 99 { format!("{rw}:{rh}") } else { format!("{:.2}:1", w as f64 / h.max(1) as f64) }
}

/// Aspect ratio's way to Sources, where the screen's put in the video.
const SHAPE_GO: &str = "Fit, fill or stretch it on Sources";

/// Aspect ratio's tip.
const SHAPE_TIP: &str = "Record in another aspect ratio than your screen's: 16:9 out of an ultrawide screen, say, or 9:16 for phones. Every recording and clip is made in it. A custom size has a shape of its own. How your screen sits in it is on the Sources page: drag it on the preview to show another part of it or make it smaller (Shift stretches it), or right-click it to fit all of it in, fill the video, or stretch it. With Same as screen, Fit, Fill and Stretch are for when a game changes your screen's resolution while recording, as playing at a stretched resolution does.";

/// What finds Resolution in the search.
const RESOLUTION_WORDS: &[&str] = &["resolution", "height", "width", "size", "custom size", "native"];
/// What finds Aspect ratio in the search.
const SHAPE_WORDS: &[&str] = &["aspect ratio", "shape", "same as screen", "16:9", "21:9", "9:16", "4:3", "ultrawide", "vertical", "crop", "fill", "fit", "stretched res", "stretch res", "black bars"];
/// What finds Frame rate in the search.
const FPS_WORDS: &[&str] = &["frame rate", "fps"];
/// What finds Video codec in the search.
const CODEC_WORDS: &[&str] = &["video codec", "codec", "av1", "h.264", "h264", "avc"];
/// What finds Quality in the search.
const QUALITY_WORDS: &[&str] = &["quality", "bitrate", "mbps"];
/// What finds Frame blending in the search.
const BLEND_WORDS: &[&str] = &["frame blending", "motion blur"];
/// What finds where to stream, and what each place is sent, in the search.
const STREAM_WORDS: &[&str] = &["streaming", "go live", "live", "twitch", "youtube", "kick", "stream key", "rtmp", "rtmps", "server", "multistream", "restream", "broadcast", "stream quality", "stream resolution", "stream frame rate", "stream bitrate", "kbps"];
/// What finds Encoder in the search.
const ENCODER_WORDS: &[&str] = &["encoder", "hardware", "software", "gpu"];
/// What finds File format in the search.
const FORMAT_WORDS: &[&str] = &["file format", "mp4", "mov", "container"];
/// What finds Pause while Steam records in the search.
const STEAM_WORDS: &[&str] = &["pause while steam records", "steam", "game recording", "background recording"];
const STEAM_TIP: &str = "While Steam's own Game Recording is recording a game, NitroClip stops clipping, so the game isn't recorded twice. When Steam stops, clipping starts again, if it was on. Start clipping yourself to clip anyway: it stays on until Steam's next recording. Recording and going live aren't paused.";

/// The screen capture setting shows: Windows, where there's a choice.
const SCREEN_CAPTURE: bool = cfg!(target_os = "windows");
const SCREEN_CAPTURE_WORDS: &[&str] = &["screen capture", "desktop duplication", "dxgi", "windows graphics capture", "yellow border", "capture method"];
const SCREEN_CAPTURE_TIP: &str = "How your screen is recorded. Automatic uses Desktop Duplication on Windows 10, so there's no yellow border, and Windows Graphics Capture on Windows 11, which hides the border itself. Desktop Duplication can't record a display connected to another graphics card (common on laptops); then Windows Graphics Capture is used. Only for recording the screen: games and apps are always recorded with Windows Graphics Capture.";

/// The screen capture setting's note, and whether it's a warning: how the
/// screen is being recorded (`in_use`, while it is), else what the choice
/// means here (`auto_duplicates`: Windows 10, where Automatic picks Desktop
/// Duplication). Recording games and apps (`apps`), the setting doesn't apply.
fn screen_capture_note(choice: settings::ScreenCapture, apps: bool, in_use: Option<capture::ScreenCaptureInUse>, auto_duplicates: bool) -> (String, bool) {
    use settings::ScreenCapture::*;
    if let Some(u) = in_use {
        return match (u.duplication, u.fell_back) {
            (true, _) => ("Recording with Desktop Duplication: no yellow border".into(), false),
            (false, true) => ("Desktop Duplication can't record this display right now, so Windows Graphics Capture is used until it can".into(), true),
            (false, false) if auto_duplicates => ("Recording with Windows Graphics Capture: Windows 10 shows a yellow border".into(), false),
            (false, false) => ("Recording with Windows Graphics Capture".into(), false),
        };
    }
    if apps {
        return ("For recording the screen. Games and apps always use Windows Graphics Capture".into(), false);
    }
    let note = match choice {
        Auto if auto_duplicates => "Uses Desktop Duplication here: no yellow border",
        Auto => "Uses Windows Graphics Capture here",
        Duplication => "No yellow border. Can't record a display on another graphics card",
        Wgc if auto_duplicates => "Windows 10 shows a yellow border around your screen with it",
        Wgc => "What NitroClip has always used",
    };
    (note.into(), false)
}

/// What going into a video of `shape` as `framing` says (`None`: placed by
/// hand) does to a `w`×`h` screen (`what` it is: "screen", "crop"), in
/// words: its middle and what's cut off, or where the bars are.
fn framing_note(framing: Option<settings::Framing>, shape: capture::Shape, (w, h): (u32, u32), what: &str) -> String {
    let Some(framing) = framing else { return "Your screen's placed by hand on the Sources page".to_owned() };
    if same_shape(shape, (w, h)) {
        return format!("Your {w}×{h} {what} is already the video's shape");
    }
    let wider = w as f64 / h.max(1) as f64 > shape.w as f64 / shape.h.max(1) as f64;
    match framing {
        settings::Framing::Fill => {
            let (sw, sh) = capture::Shape { framing: capture::Framing::Fill, ..shape }.of(w, h);
            let cut = if wider { "sides are" } else { "top and bottom are" };
            format!("The middle {sw}×{sh} of your {w}×{h} {what}: its {cut} cut off")
        }
        settings::Framing::Fit => format!("All of your {w}×{h} {what}, with black bars {}", if wider { "above and below" } else { "at its sides" }),
        settings::Framing::Stretch => format!("All of your {w}×{h} {what}, {} to the video's shape", if wider { "squeezed" } else { "stretched" }),
    }
}

/// What Fit, Fill or Stretch (`None`: placed by hand) does in a video of
/// the screen's own shape, in words: it's for a game that changes the
/// screen's resolution while it's recorded, or for a game's window of
/// another shape (recording games and apps, `apps`).
fn changed_shape_note(framing: Option<settings::Framing>, apps: bool) -> String {
    let Some(framing) = framing else { return "Your screen's placed by hand on the Sources page".to_owned() };
    let game = if apps { "A game's window of another shape than your screen" } else { "A game that changes your screen's resolution while recording" };
    let how = match framing {
        settings::Framing::Fit => "is fitted in, with black bars",
        settings::Framing::Fill => "fills the video, its edges cut off",
        settings::Framing::Stretch => "is stretched to fill the video",
    };
    format!("{game} {how}")
}

/// Whether a `w`×`h` picture is the shape's shape, near enough.
fn same_shape(shape: capture::Shape, (w, h): (u32, u32)) -> bool {
    let wanted = shape.w as f64 / shape.h.max(1) as f64;
    (w as f64 / h.max(1) as f64 / wanted - 1.0).abs() < 0.01
}

/// Even or Soft: the one clicked, if one was.
fn blend_shape_field(ui: &mut egui::Ui, now: settings::BlendShape) -> Option<settings::BlendShape> {
    let opts = [Seg { icon: None, label: "Even", tip: Some(BLEND_EVEN_TIP) }, Seg { icon: None, label: "Soft", tip: Some(BLEND_SOFT_TIP) }];
    let chosen = usize::from(now == settings::BlendShape::Soft);
    ui_kit::segmented_opts(ui, "blend_shape", &opts, chosen, None, ui.is_enabled()).map(|i| if i == 0 { settings::BlendShape::Even } else { settings::BlendShape::Soft })
}

/// What the aspect ratio is called when it's the screen's own.
const SAME_AS_SCREEN: &str = "Same as screen";

/// "48 MB", "1.2 GB".
/// The stream's frame rate, explained.
const STREAM_FPS_TIP: &str = "The stream's frames are your recording's own frames (or, with frame blending, the blend of all of them in each), so only rates your frame rate divides into evenly are offered: anything else would show some frames longer than others, and motion would stutter. Change the frame rate in Video to have others.";
/// The stream's bitrate, explained.
const STREAM_BITRATE_TIP: &str = "How much the stream sends each second, all the time. More looks better in fast motion, but your upload has to keep up with all of it, for every place at once, with room to spare. It doesn't change the stream's size or frame rate.";

/// A place's picture size: as clips are, or a height of its own.
fn stream_resolution_field(ui: &mut egui::Ui, i: usize, d: &mut StreamDestination, recorded: Option<(u32, u32)>) {
    const HEIGHTS: [u32; 5] = [1440, 1080, 900, 720, 480];
    let mut choices = vec![Choice::new("As clips are").note(recorded.map_or(String::new(), |(w, h)| format!("{w}×{h}")))];
    choices.extend(HEIGHTS.iter().map(|h| Choice::new(format!("{h}p"))));
    let now = if d.height == 0 { Some(0) } else { HEIGHTS.iter().position(|h| *h == d.height).map(|i| i + 1) };
    let number = if d.height == 0 { recorded.map_or(1080, |(w, h)| w.min(h)) } else { d.height };
    let id = format!("stream_resolution_{i}");
    let field = ChoiceField { id: &id, choices, custom: Some(ui_kit::Custom { unit: "p", range: 144..=2160, note: "any height" }), width: 150.0 };
    match field.show(ui, now, number) {
        Some(Chosen::Choice(0)) => d.height = 0,
        Some(Chosen::Choice(k)) => d.height = HEIGHTS[k - 1],
        Some(Chosen::Number(h)) => d.height = h & !1,
        None => {}
    }
}

/// A place's frame rate: only the rates the recording's divides into
/// evenly (`capture::stream::stream_rates`), so each stream frame is one of
/// its frames (or their blend) and motion stays even.
fn stream_fps_field(ui: &mut egui::Ui, i: usize, d: &mut StreamDestination, rates: &[u32], rec_fps: u32) {
    let now = capture::stream::stream_rate(rec_fps, d.fps);
    let choices = rates.iter().map(|r| Choice::new(format!("{r} fps"))).collect();
    let id = format!("stream_fps_{i}");
    let field = ChoiceField { id: &id, choices, custom: None, width: 110.0 };
    if let Some(Chosen::Choice(k)) = field.show(ui, rates.iter().position(|r| *r == now), now) {
        d.fps = rates[k];
    }
}

/// What a place's frame rate is, in a few words: what it's made of.
fn stream_fps_note(rec_fps: u32, fps: u32, looks: u32) -> String {
    let every = rec_fps / fps.max(1);
    match (every > 1, looks > 1) {
        (false, true) => format!("Blended from {} fps, as your clips are", rec_fps * looks),
        (false, false) => "As your clips are".to_owned(),
        (true, true) => format!("Each frame blends {every} of your {rec_fps} fps"),
        (true, false) => format!("Each frame one in {every} of your {rec_fps} fps"),
    }
}

/// A place's bitrate: typed, or one of the usual ones.
fn stream_bitrate_field(ui: &mut egui::Ui, i: usize, d: &mut StreamDestination) {
    let field = ValueField {
        id: egui::Id::new(("vf_stream_kbps", i)),
        value: f64::from(d.kbps),
        decimals: 0,
        range: 500.0..=51_000.0,
        unit: "kbps",
        width: 124.0,
        hint: "Any bitrate from 500 to 51,000 kbps",
        presets: [3000, 4500, 6000, 8000, 12_000, 20_000].into_iter().map(|k| Preset::new(format!("{k} kbps"), f64::from(k))).collect(),
    };
    if let Some(v) = field.show(ui) {
        d.kbps = v as u32;
    }
}

/// What a place's bitrate takes of your upload (all of it, the whole
/// time, with its sound), and whether it's more than its service takes.
fn stream_bitrate_note(d: &StreamDestination) -> (String, bool) {
    let most = match d.service {
        StreamService::Twitch => Some(6000),
        StreamService::Kick => Some(8000),
        StreamService::YouTube | StreamService::Custom => None,
    };
    match most.filter(|m| d.kbps > *m) {
        Some(m) => (format!("{} takes up to {} kbps from most channels: more may not get through", d.service.label(), m), true),
        None => (format!("Takes about {} Mbps of your upload", mbps_words(f64::from(d.kbps + 192) / 1000.0)), false),
    }
}

/// Megabits a second, as said: "6.2", "18".
fn mbps_words(v: f64) -> String {
    if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") }
}

fn human_bytes(b: f64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = MB * 1024.0;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= 10.0 * MB {
        format!("{:.0} MB", b / MB)
    } else {
        format!("{:.1} MB", b / MB)
    }
}

/// A length in words, for sentences: "30 seconds", "2 minutes 30 seconds", "1 hour".
pub(crate) fn length_words(secs: u32) -> String {
    let plural = |n: u32, unit: &str| if n == 1 { format!("1 {unit}") } else { format!("{n} {unit}s") };
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let parts: Vec<String> = [(h, "hour"), (m, "minute"), (s, "second")].into_iter().filter(|(n, _)| *n > 0).map(|(n, u)| plural(n, u)).collect();
    if parts.is_empty() { "0 seconds".into() } else { parts.join(" ") }
}

/// A bitrate rounded to something readable: whole Mbps under 20, else to 5.
pub(crate) fn round_mbps(mbps: f64) -> u32 {
    if mbps < 20.0 { (mbps.round() as u32).max(2) } else { ((mbps / 5.0).round() * 5.0) as u32 }
}

/// Bits a pixel a frame that Balanced gives `codec`.
fn bits_per_pixel(codec: settings::VideoCodec) -> f64 {
    match codec {
        settings::VideoCodec::H264 => 0.12,
        settings::VideoCodec::Av1 => 0.075,
    }
}

pub(crate) fn recommended_mbps_for(w: u32, h: u32, fps: u32, codec: settings::VideoCodec) -> u32 {
    round_mbps(w as f64 * h as f64 * fps as f64 * bits_per_pixel(codec) / 1e6)
}

/// The quality presets for the recommended (Balanced) bitrate `r`:
/// Smaller, Balanced and High.
fn presets_for(r: u32) -> [u32; 3] {
    [round_mbps(r as f64 * 0.5), r, round_mbps(r as f64 * 2.0)]
}

/// Which preset `mbps` is for the recommended bitrate `r`: Balanced first
/// where two are the same (a small picture's Smaller rounds up to 2, as
/// Balanced may), so Balanced carries over as Balanced.
fn preset_index(mbps: u32, r: u32) -> Option<usize> {
    let presets = presets_for(r);
    [1, 0, 2].into_iter().find(|&i| presets[i] == mbps)
}

fn carry_over_preset_mbps(current: u32, old_rec: Option<u32>, new_rec: Option<u32>) -> u32 {
    let Some((old, new)) = old_rec.zip(new_rec) else { return current };
    preset_index(current, old).map_or(current, |i| presets_for(new)[i])
}

/// Whether AV1 is recorded here with `encoder`: Hardware takes the graphics
/// card's encoder, Software SVT-AV1 on the CPU, Automatic either.
pub(crate) fn records_av1(av1: capture::Av1Support, encoder: settings::Encoder) -> bool {
    match encoder {
        settings::Encoder::Auto => av1.any(),
        settings::Encoder::Hardware => av1.hardware,
        settings::Encoder::Software => av1.software,
    }
}

/// What Video codec says under it, and whether it's a warning: where AV1
/// is set but recordings are H.264, why.
fn codec_note(codec: settings::VideoCodec, encoder: settings::Encoder, av1: Option<capture::Av1Support>) -> (&'static str, bool) {
    let av1_set = codec == settings::VideoCodec::Av1;
    let Some(av1) = av1 else { return ("Looking for AV1 encoders…", false) };
    if !av1.any() {
        return (if av1_set { "No AV1 encoder works on this computer: recordings are H.264" } else { "No AV1 encoder works on this computer" }, av1_set);
    }
    match codec {
        settings::VideoCodec::H264 => ("Plays everywhere", false),
        settings::VideoCodec::Av1 => match encoder {
            settings::Encoder::Hardware if !av1.hardware => ("Your graphics card doesn't encode AV1: recordings are H.264 (Automatic or Software under Encoder records AV1 on the CPU)", true),
            settings::Encoder::Auto if !av1.hardware => ("Your graphics card doesn't encode AV1: the CPU encodes it", true),
            settings::Encoder::Software if !av1.software => ("No software AV1 encoder here: recordings are H.264 (Automatic or Hardware under Encoder records AV1)", true),
            _ => ("About 35% smaller files at the same quality", false),
        },
    }
}

#[cfg(test)]
mod length_tests {
    use super::*;

    #[test]
    fn typed_lengths() {
        assert_eq!(length_words(150), "2 minutes 30 seconds");
        assert_eq!(length_words(3600), "1 hour");
        assert_eq!(length_words(1), "1 second");
    }

    #[test]
    fn readable_bitrates() {
        assert_eq!(round_mbps(12.4), 12);
        assert_eq!(round_mbps(26.5), 25);
        assert_eq!(round_mbps(0.4), 2);
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    /// What a stretched-res player types finds the aspect ratio, in the
    /// Video group (the group used to have a list of its own, without it).
    #[test]
    fn searching_finds_the_aspect_ratio() {
        for q in ["aspect", "4:3", "stretched", "stretch res", "black bars"] {
            let f = Filter { q: q.to_owned() };
            assert!(f.shows(SHAPE_WORDS) && group_matches("Video", &f), "{q}");
        }
        // Nothing of Video's finds it.
        let f = Filter { q: "discord".to_owned() };
        assert!(!Pane::Video.groups().iter().any(|g| group_matches(g, &f)));
    }

    /// Video's settings are found in the group they're in on its pane.
    #[test]
    fn video_rows_are_found_in_their_groups() {
        let found = |q: &str| -> Vec<&str> {
            let f = Filter { q: q.to_owned() };
            Pane::Video.groups().iter().copied().filter(|g| group_matches(g, &f)).collect()
        };
        assert_eq!(found("resolution"), ["Video"]);
        assert_eq!(found("fps"), ["Motion"]);
        assert_eq!(found("bitrate"), ["File"]);
        assert_eq!(found("hardware"), ["File"]);
        assert_eq!(found("mp4"), ["File"]);
        assert_eq!(found("av1"), ["File"]);
        assert_eq!(found("codec"), ["File"]);
        if capture::frame_blending() {
            assert_eq!(found("motion blur"), ["Motion"]);
        }
        if SCREEN_CAPTURE {
            assert_eq!(found("yellow border"), ["Capture"]);
        }
    }

    #[test]
    fn codec_bitrate_scaling_and_carryover() {
        let h264 = recommended_mbps_for(1920, 1080, 60, settings::VideoCodec::H264);
        let av1 = recommended_mbps_for(1920, 1080, 60, settings::VideoCodec::Av1);
        assert_eq!(h264, 15);
        assert_eq!(av1, 9);
        assert_eq!(carry_over_preset_mbps(15, Some(h264), Some(av1)), 9);
        assert_eq!(carry_over_preset_mbps(30, Some(h264), Some(av1)), 18);
        assert_eq!(carry_over_preset_mbps(42, Some(h264), Some(av1)), 42);
        // 720p30: AV1's Smaller rounds up to its Balanced (2 Mbps both), and
        // Balanced still carries over as Balanced, there and back.
        let (h264, av1) = (recommended_mbps_for(1280, 720, 30, settings::VideoCodec::H264), recommended_mbps_for(1280, 720, 30, settings::VideoCodec::Av1));
        assert_eq!((h264, av1), (3, 2));
        assert_eq!(preset_index(2, av1), Some(1));
        assert_eq!(carry_over_preset_mbps(2, Some(av1), Some(h264)), 3);
        assert_eq!(carry_over_preset_mbps(3, Some(h264), Some(av1)), 2);
    }

    /// AV1 is recorded with an encoder that has it: Automatic takes either.
    #[test]
    fn which_encoder_records_av1() {
        let card = capture::Av1Support { hardware: true, software: false };
        let cpu = capture::Av1Support { hardware: false, software: true };
        assert!(records_av1(card, settings::Encoder::Auto) && records_av1(card, settings::Encoder::Hardware) && !records_av1(card, settings::Encoder::Software));
        assert!(records_av1(cpu, settings::Encoder::Auto) && !records_av1(cpu, settings::Encoder::Hardware) && records_av1(cpu, settings::Encoder::Software));
        assert!(!records_av1(capture::Av1Support::default(), settings::Encoder::Auto));
    }

    /// Every group is on one pane, and the search finds what moved in with
    /// another group's: Discord activity on App, saving by voice on Clipping.
    #[test]
    fn panes_hold_every_group_once() {
        let groups: Vec<&str> = Pane::ALL.iter().flat_map(|p| p.groups().iter().copied()).collect();
        let mut unique = groups.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), groups.len());
        let on = |q: &str| -> Vec<&str> {
            let f = Filter { q: q.to_owned() };
            Pane::ALL.into_iter().filter(|p| p.groups().iter().any(|g| group_matches(g, &f))).map(Pane::label).collect()
        };
        assert_eq!(on("discord"), ["App"]);
        assert_eq!(on("hasteclip that"), ["Clipping"]);
        assert_eq!(on("license"), ["App"]);
        assert_eq!(on("fps"), ["Video"]);
    }

    /// One aspect ratio and a screen of another shape: the way to Sources.
    #[test]
    fn shapes_alike_or_not() {
        let wide = capture::Shape { w: 16, h: 9, framing: capture::Framing::Fill };
        assert!(same_shape(wide, (1920, 1080)) && same_shape(wide, (1366, 768)));
        assert!(!same_shape(wide, (1280, 960)));
    }
}

#[cfg(test)]
mod ratio_tests {
    use super::*;

    #[test]
    fn exact_sizes_name_their_shape() {
        assert_eq!(ratio_label(1920, 1080), "16:9");
        assert_eq!(ratio_label(1080, 1350), "4:5");
        assert_eq!(ratio_label(2560, 1080), "64:27");
        assert_eq!(ratio_label(1366, 768), "1.78:1");
    }
}

#[cfg(test)]
mod screen_capture_tests {
    use super::*;
    use settings::ScreenCapture::*;

    /// While the screen is recorded, the note says how, and warns when
    /// Desktop Duplication couldn't be used; else what the choice does here.
    #[test]
    fn note_says_what_is_used() {
        let using = |duplication, fell_back| Some(capture::ScreenCaptureInUse { duplication, fell_back });
        assert_eq!(screen_capture_note(Auto, false, using(true, false), true).0, "Recording with Desktop Duplication: no yellow border");
        let (note, warn) = screen_capture_note(Duplication, false, using(false, true), true);
        assert!(warn && note.starts_with("Desktop Duplication can't"), "{note}");
        assert!(screen_capture_note(Wgc, false, using(false, false), true).0.contains("yellow border"));
        assert_eq!(screen_capture_note(Auto, false, None, true).0, "Uses Desktop Duplication here: no yellow border");
        assert_eq!(screen_capture_note(Auto, false, None, false).0, "Uses Windows Graphics Capture here");
        assert!(screen_capture_note(Duplication, true, None, true).0.contains("Games and apps"));
        assert!(!screen_capture_note(Duplication, false, None, false).1);
    }
}
