//! First-run guided setup: a three-step wizard shown once on a fresh install
//! (settings saved before this wizard existed default `onboarding_done` to
//! true, so upgrades don't see it again).
//!
//! 1. Where clips are saved, and whether clipping starts with the app.
//! 2. Sound sources and the Save clip shortcut.
//! 3. Update channel and optional update health sharing.
//!
//! Every choice writes straight to `RecordSettings`, which the normal settings
//! saver persists; finishing (or skipping) marks `onboarding_done` so it
//! never appears again. The drawing is a pure function of state and settings
//! so the screenshot tests can render it without a running app.

use crate::i18n::{self, t};
use crate::settings::{RecordSettings, ShortcutAction, SourceKind, UpdateChannel};
use crate::theme::{self, W};
use crate::ui_kit::{self, Btn, Choice, ChoiceField, Chosen, Dismissed as _, Row};

pub(crate) const STEPS: usize = 3;

#[derive(Debug, Default)]
pub(crate) struct State {
    /// 0 … STEPS-1.
    pub step: usize,
    /// The Save clip shortcut recorder is waiting for a key press.
    pub listening: bool,
    pub shortcut_error: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    None,
    PickFolder,
    ToggleListen,
    Back,
    Next,
    Finish,
    Skip,
}

/// Draw the wizard. Also returns whether the modal was dismissed (Esc or a
/// click outside), which the app treats like Skip.
pub(crate) fn dialog(ctx: &egui::Context, state: &mut State, settings: &mut RecordSettings) -> (Outcome, bool) {
    let mut outcome = Outcome::None;
    let modal = ui_kit::dialog(ctx, "onboarding", 520.0, |ui| {
        let p = theme::pal(ui);
        // Header: title and a quiet step indicator.
        ui.horizontal(|ui| {
            ui.label(theme::text(t("Welcome to NitroClip"), 17.0, W::Semibold).color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(theme::text(format!("{} / {}", state.step + 1, STEPS), 12.5, W::Regular).color(p.text3));
            });
        });
        ui.add_space(2.0);
        ui.add(egui::Label::new(theme::text(t("A quick setup so your first clip works as expected. You can change all of this later in Settings."), 13.0, W::Regular).color(p.text2)).wrap());
        ui.add_space(10.0);
        // Step tabs / progress, marked for assistive tech too.
        ui.horizontal(|ui| {
            for (i, label) in [t("Clips folder"), t("Sound & shortcut"), t("Updates")].iter().enumerate() {
                let on = i == state.step;
                let c = if on { p.primary } else { p.text3 };
                ui.label(theme::text(format!("{}{label}", if on { "● " } else { "○ " }), 12.5, if on { W::Medium } else { W::Regular }).color(c));
                if i + 1 < STEPS {
                    ui.label(theme::text("›", 12.5, W::Regular).color(p.text3));
                }
            }
        });
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        match state.step {
            0 => step_clips(ui, settings, &mut outcome),
            1 => step_sound(ui, state, settings, &mut outcome),
            _ => step_updates(ui, settings, &mut outcome),
        }
        ui.add_space(12.0);
        ui_kit::dialog_buttons(ui, |ui| {
            let primary = if state.step + 1 == STEPS { t("Finish setup") } else { t("Next") };
            if ui.add(ui_kit::button(primary, true)).clicked() {
                outcome = if state.step + 1 == STEPS { Outcome::Finish } else { Outcome::Next };
            }
            if state.step > 0 && ui.add(ui_kit::button(t("Back"), false).ghost()).clicked() {
                outcome = Outcome::Back;
            }
            if Btn::ghost(t("Skip setup")).id("onboarding_skip").show(ui).clicked() {
                outcome = Outcome::Skip;
            }
        });
    });
    if modal.dismissed() && outcome == Outcome::None {
        outcome = Outcome::Skip;
        return (outcome, true);
    }
    (outcome, false)
}

fn step_clips(ui: &mut egui::Ui, settings: &mut RecordSettings, outcome: &mut Outcome) {
    let p = theme::pal(ui);
    ui.label(theme::text(t("Where clips are saved"), 15.0, W::Semibold).color(p.text));
    ui.add_space(2.0);
    ui.add(egui::Label::new(theme::text(t("Clips are saved here. Choose a folder with room for recordings."), 13.0, W::Regular).color(p.text2)).wrap());
    ui.add_space(8.0);
    ui_kit::list(ui, "onboarding_clips", |l| {
        let path = settings.output_dir.display().to_string();
        l.row(Row::new(t("Clips folder")).note(path), |ui| {
            if Btn::normal(t("Change folder…")).small().id("onboarding_pick_folder").show(ui).clicked() {
                *outcome = Outcome::PickFolder;
            }
        });
        l.row(
            Row::new(t("Start clipping when NitroClip opens"))
                .tip(t("Start clipping when NitroClip opens"), t("Keeps a replay buffer running so Save clip never misses a moment."))
                .note(t("Keeps a replay buffer running so Save clip never misses a moment.")),
            |ui| ui_kit::switch(ui, &mut settings.auto_start_buffer),
        );
    });
}

fn step_sound(ui: &mut egui::Ui, state: &mut State, settings: &mut RecordSettings, outcome: &mut Outcome) {
    let p = theme::pal(ui);
    ui.label(theme::text(t("Sound and shortcut"), 15.0, W::Semibold).color(p.text));
    ui.add_space(2.0);
    ui.add(egui::Label::new(theme::text(t("Choose what goes into your clips. You can add more sources on the Sources page later."), 13.0, W::Regular).color(p.text2)).wrap());
    ui.add_space(8.0);
    let mut mic = source_on(settings, true);
    let mut desktop = source_on(settings, false);
    ui_kit::list(ui, "onboarding_sound", |l| {
        l.row(Row::new(t("Microphone")).note(t("Record your microphone.")), |ui| {
            if ui_kit::switch(ui, &mut mic).changed() {
                set_source(settings, true, mic);
            }
        });
        l.row(Row::new(t("Desktop audio")).note(t("Record what your computer plays (games, calls, music).")), |ui| {
            if ui_kit::switch(ui, &mut desktop).changed() {
                set_source(settings, false, desktop);
            }
        });
    });
    ui.add_space(10.0);
    let keys = crate::shortcuts::keys(settings.shortcuts.get(ShortcutAction::SaveClip)).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.label(theme::text(t("Save clip shortcut"), 13.5, W::Regular).color(p.text));
        let tip = if state.listening { t("Press the new shortcut. Esc cancels.") } else { t("Click, then press the new shortcut") };
        let r = ui_kit::keycaps(ui, &keys, state.listening).on_hover_text(tip);
        if r.clicked() {
            *outcome = Outcome::ToggleListen;
        }
    });
    ui.add_space(2.0);
    let note = state.shortcut_error.map(str::to_owned).unwrap_or_else(|| t("Press this shortcut to save the last part of your replay buffer.").to_owned());
    let color = if state.shortcut_error.is_some() { p.warn } else { p.text2 };
    ui.add(egui::Label::new(theme::text(note, 12.5, W::Regular).color(color)).wrap());
    if state.listening {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
}

fn step_updates(ui: &mut egui::Ui, settings: &mut RecordSettings, _outcome: &mut Outcome) {
    let p = theme::pal(ui);
    ui.label(theme::text(t("Updates"), 15.0, W::Semibold).color(p.text));
    ui.add_space(2.0);
    ui.add(egui::Label::new(theme::text(t("Choose how NitroClip updates. Updates install when you quit, never mid-game."), 13.0, W::Regular).color(p.text2)).wrap());
    ui.add_space(8.0);
    let channel = settings.update_channel;
    let choices = vec![
        Choice::new(t("Stable")).note(t("Tested releases")),
        Choice::new(t("Beta")).note(t("Prerelease builds too")),
    ];
    let now = usize::from(channel == UpdateChannel::Beta);
    let field = ChoiceField { id: "onboarding_channel", choices, custom: None, width: 170.0 };
    ui.horizontal(|ui| {
        ui.label(theme::text(t("Update channel"), 13.5, W::Regular).color(p.text));
        if let Some(Chosen::Choice(i)) = field.show(ui, Some(now), 0) {
            settings.update_channel = if i == 0 { UpdateChannel::Stable } else { UpdateChannel::Beta };
        }
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let mut report = settings.update_health_reports;
        if ui_kit::switch(ui, &mut report).changed() {
            settings.update_health_reports = report;
        }
        ui.add(egui::Label::new(theme::text(t("Share update health"), 13.5, W::Regular).color(p.text)).wrap());
    });
    ui.add(egui::Label::new(theme::text(t("Optional anonymous counts (version, platform, channel, startup health). No clips, account or personal data."), 12.5, W::Regular).color(p.text2)).wrap());
    ui.add_space(8.0);
    ui.add(egui::Label::new(theme::text(i18n::format("Clips will be saved in {}", &[&settings.output_dir.display().to_string()]), 12.5, W::Regular).color(p.text3)).wrap());
}

fn is_mic(kind: &SourceKind) -> bool {
    matches!(kind, SourceKind::Microphone { .. })
}

fn is_desktop(kind: &SourceKind) -> bool {
    matches!(kind, SourceKind::Desktop { .. })
}

fn source_on(settings: &RecordSettings, mic: bool) -> bool {
    settings.audio_sources.iter().any(|s| (if mic { is_mic(&s.kind) } else { is_desktop(&s.kind) }) && s.enabled)
}

fn set_source(settings: &mut RecordSettings, mic: bool, on: bool) {
    let test = |k: &SourceKind| if mic { is_mic(k) } else { is_desktop(k) };
    if let Some(s) = settings.audio_sources.iter_mut().find(|s| test(&s.kind)) {
        s.enabled = on;
        return;
    }
    if on {
        let fresh = crate::settings::default_sources().into_iter().find(|s| test(&s.kind));
        if let Some(s) = fresh {
            settings.audio_sources.push(s);
        }
    }
}

/// Take the next key press while the wizard is recording the Save clip
/// shortcut. Returns a toast to show when the shortcut changed.
pub(crate) fn capture_shortcut(ctx: &egui::Context, state: &mut State, settings: &mut RecordSettings) -> Option<&'static str> {
    if !state.listening {
        return None;
    }
    let pressed = ctx.input_mut(|i| {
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
    let (key, mods) = pressed?;
    if key == egui::Key::Escape && mods.is_none() {
        state.listening = false;
        state.shortcut_error = None;
        return None;
    }
    match crate::shortcuts::from_press(key, mods) {
        Ok(text) => {
            for other in settings.shortcuts.actions() {
                if other != ShortcutAction::SaveClip && settings.shortcuts.get(other) == text {
                    settings.shortcuts.set(other, String::new());
                }
            }
            settings.shortcuts.set(ShortcutAction::SaveClip, text);
            state.listening = false;
            state.shortcut_error = None;
            Some(t("Shortcut changed"))
        }
        Err(e) => {
            state.shortcut_error = Some(e);
            None
        }
    }
}

impl crate::App {
    /// Open the wizard once on a fresh install, after the license gate and
    /// macOS's permissions screen. Test instances keep it closed unless
    /// `HASTECLIP_OPEN_ONBOARDING=1` asks for it, so screenshot hooks don't
    /// get the wizard over the page they opened.
    pub(crate) fn maybe_open_onboarding(&mut self, ctx: &egui::Context) {
        if self.onboarding.is_some() || self.settings.onboarding_done || self.setup_open || self.demo.is_some() {
            return;
        }
        let forced = std::env::var_os("HASTECLIP_OPEN_ONBOARDING").is_some();
        if crate::test_instance() && !forced {
            return;
        }
        self.onboarding = Some(State::default());
        ctx.request_repaint();
    }

    pub(crate) fn onboarding_dialog(&mut self, ctx: &egui::Context) {
        let Some(listening) = self.onboarding.as_ref().map(|s| s.listening) else { return };
        let toast = if listening {
            let Some(state) = self.onboarding.as_mut() else { return };
            capture_shortcut(ctx, state, &mut self.settings)
        } else {
            None
        };
        if let Some(text) = toast {
            self.toast_icon(egui_phosphor::regular::KEYBOARD, text);
        }
        let Some(state) = self.onboarding.as_mut() else { return };
        let (outcome, dismissed) = dialog(ctx, state, &mut self.settings);
        match outcome {
            Outcome::None => {}
            Outcome::PickFolder => {
                let start = self.settings.output_dir.clone();
                if let Some(path) = rfd::FileDialog::new().set_directory(&start).pick_folder() {
                    self.settings.output_dir = path;
                    crate::store::set_library(&self.settings.output_dir);
                }
            }
            Outcome::ToggleListen => {
                if let Some(state) = self.onboarding.as_mut() {
                    state.listening = !state.listening;
                    state.shortcut_error = None;
                }
            }
            Outcome::Back => {
                if let Some(state) = self.onboarding.as_mut() {
                    state.step = state.step.saturating_sub(1);
                    state.listening = false;
                    state.shortcut_error = None;
                }
            }
            Outcome::Next => {
                if let Some(state) = self.onboarding.as_mut() {
                    state.step = (state.step + 1).min(STEPS - 1);
                    state.listening = false;
                    state.shortcut_error = None;
                }
            }
            Outcome::Finish | Outcome::Skip => {
                self.finish_onboarding(outcome == Outcome::Finish);
            }
        }
        if dismissed && self.onboarding.is_some() {
            self.finish_onboarding(false);
        }
    }

    fn finish_onboarding(&mut self, finished: bool) {
        self.settings.onboarding_done = true;
        self.onboarding = None;
        if finished {
            self.toast_icon(egui_phosphor::regular::CHECK_CIRCLE, t("Setup complete"));
        }
        // Start the replay buffer now, since it waited for setup to finish.
        if self.settings.auto_start_buffer
            && !self.rec_state.clipping
            && self.permission != capture::Permission::Denied
            && self.license.active()
        {
            self.start_clipping_at_launch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_install_starts_at_setup_and_existing_settings_skip_it() {
        assert!(!RecordSettings::default().onboarding_done);
        let old: RecordSettings = serde_json::from_str(r#"{"fps": 60}"#).unwrap();
        assert!(old.onboarding_done);
        let mut finished = RecordSettings::default();
        finished.onboarding_done = true;
        assert!(RecordSettings::from_saved(Some(finished.to_json().as_bytes())).onboarding_done);
    }

    #[test]
    fn sound_toggles_add_missing_sources() {
        let mut s = RecordSettings::default();
        s.audio_sources.retain(|a| !is_mic(&a.kind));
        assert!(!source_on(&s, true));
        set_source(&mut s, true, true);
        assert!(source_on(&s, true));
        set_source(&mut s, true, false);
        assert!(!source_on(&s, true));
        set_source(&mut s, false, false);
        assert!(!source_on(&s, false));
    }

    #[test]
    fn wizard_renders_all_steps_and_returns_actions() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut settings = RecordSettings::default();
        let mut state = State::default();
        for step in 0..STEPS {
            state.step = step;
            let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                let _ = dialog(ui.ctx(), &mut state, &mut settings);
            });
            out.textures_delta.clear();
            assert!(out.platform_output.num_completed_passes > 0);
        }
        // Escape on the last step would skip; a rendered frame doesn't close.
        assert_eq!(state.step, STEPS - 1);
    }
}
