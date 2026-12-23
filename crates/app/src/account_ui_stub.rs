//! Compiled when the upstream HasteClip account feature is off (default):
//! the Account pane and Plans dialog are hidden and do nothing.

#![allow(dead_code)]

pub(crate) struct PlansDialog;

impl crate::App {
    pub(crate) fn plans_dialog(&mut self, _ctx: &egui::Context) {}

    pub(crate) fn open_plans(&mut self, _ctx: &egui::Context) {}
}
