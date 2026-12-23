//! Compiled when the upstream HasteClip cloud feature is off (default):
//! cloud cards, backups and downloads are hidden and do nothing.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use crate::clips::Clip;

pub(crate) struct CloudMark {
    pub glyph: &'static str,
    pub words: String,
    pub tip: String,
    pub warn: bool,
    pub progress: Option<f32>,
}

pub(crate) struct CloudState {
    pub index: crate::cloud::Index,
    pub confirm_purge: Option<Vec<String>>,
}

impl CloudState {
    pub fn load(_lib: &Path) -> Self {
        Self { index: crate::cloud::Index::load(_lib), confirm_purge: None }
    }

    pub fn deleted_count(&self) -> usize {
        0
    }

    pub fn look_soon(&mut self) {}

    pub fn remote_of(&self, _id: &str) -> Option<&crate::cloud::Remote> {
        None
    }
}

impl crate::App {
    pub(crate) fn cloud_only_clips(&self, _here: &[Clip]) -> Vec<Clip> {
        Vec::new()
    }

    pub(crate) fn cloud_mark(&self, _clip: &Clip) -> Option<CloudMark> {
        None
    }

    pub(crate) fn backed_up(&self, _clip: &Clip) -> bool {
        false
    }

    pub(crate) fn where_tip(&self, _clip: &Clip) -> Option<&'static str> {
        None
    }

    pub(crate) fn backup_summary(&self) -> Option<(&'static str, String, &'static str, bool)> {
        None
    }

    pub(crate) fn want_cloud_thumb(&mut self, _ctx: &egui::Context, _clip: &Clip) {}

    pub(crate) fn in_cloud(&self, _path: &Path) -> bool {
        false
    }

    pub(crate) fn can_back_up_clip(&self, _clip: &Clip) -> bool {
        false
    }

    pub(crate) fn can_keep_only_in_cloud(&self, _clip: &Clip) -> bool {
        false
    }

    pub(crate) fn back_up(&mut self, _paths: &[PathBuf]) {}

    pub(crate) fn can_delete_from_cloud(&self, _clip: &Clip) -> bool {
        false
    }

    pub(crate) fn kept_on(&self, _clip: &Clip) -> String {
        "this computer".into()
    }

    pub(crate) fn delete_from_cloud(&mut self, _paths: &[PathBuf]) {}

    pub(crate) fn keep_only_in_cloud(&mut self, _paths: &[PathBuf]) {}

    pub(crate) fn download_clips(&mut self, _paths: &[PathBuf]) {}

    pub(crate) fn only_in_cloud_toast(&mut self, _clips: Vec<PathBuf>) {}

    pub(crate) fn download_to_edit(&mut self, _path: &Path, _id: &str) {}

    pub(crate) fn stop_download_to_edit(&mut self, _id: &str) {}

    pub(crate) fn edit_coming(&mut self) -> Option<crate::editor::Coming> {
        None
    }

    pub(crate) fn cloud_viewer(
        &mut self,
        clip: &Path,
        _id: &str,
        resume: Option<crate::viewer::Resume>,
        handoff: crate::handoff::Handoff,
    ) -> crate::viewer::Viewer {
        let ctx = self.ctx();
        crate::viewer::Viewer::open(&ctx, clip, resume, handoff)
    }

    pub(crate) fn cloud_undeleted(&mut self, _path: &Path, _entry: Option<(crate::cloud::Entry, bool)>) {}

    pub(crate) fn follow_cloud(&mut self, _from: &Path, _to: &Path) {}

    pub(crate) fn push_details(&mut self, _path: &Path) {}

    pub(crate) fn restore(&mut self, _ctx: &egui::Context, _id: String) {}

    pub(crate) fn delete_for_good(&mut self, _ctx: &egui::Context, _ids: Vec<String>) {}

    pub(crate) fn purge_dialog(&mut self, _ctx: &egui::Context) {}

    pub(crate) fn keep_cloud_copies(&mut self, _paths: impl IntoIterator<Item = PathBuf>) {}

    pub(crate) fn cloud_group(&mut self, _ui: &mut egui::Ui, _f: &crate::settings_ui::Filter) {}

    pub(crate) fn deleted_page(&mut self, _ui: &mut egui::Ui) {}
}

pub(crate) fn place_in_library(lib: &Path, clip: &Path) -> String {
    let file = clip.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = clip.parent().filter(|d| *d != lib).and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned());
    format!("{}/{file}", folder.unwrap_or_default())
}
