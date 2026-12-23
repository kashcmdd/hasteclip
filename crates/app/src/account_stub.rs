//! Compiled when the upstream HasteClip account/cloud feature is off
//! (the default): no account sign-in or plan state, and the legacy
//! "Share with a link" dialog works anonymously.

#![allow(dead_code)]

pub(crate) struct MyPlan {
    pub name: String,
}

pub(crate) struct Account;

impl Account {
    pub(crate) fn disabled() -> Self {
        Self
    }

    pub(crate) fn plan(&self) -> Option<&MyPlan> {
        None
    }

    pub(crate) fn email(&self) -> Option<&str> {
        None
    }

    pub(crate) fn signed_in(&self) -> bool {
        false
    }

    pub(crate) fn sign_in(&mut self, _ctx: &eframe::egui::Context) {}
}

pub(crate) fn email() -> Option<String> {
    None
}

pub(crate) fn token() -> Option<String> {
    None
}

pub(crate) fn lost(_token: &str) {}

pub(crate) fn time_of(_rfc3339: &str) -> Option<std::time::SystemTime> {
    None
}
