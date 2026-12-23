//! Compiled when the upstream HasteClip cloud feature is off (default):
//! no cloud index, network requests or encryption are built in.

#![allow(dead_code)]

use std::path::Path;

use crate::links::Version;

#[derive(Debug, Clone, Default)]
pub(crate) struct Entry {
    pub id: String,
    pub version: Option<Version>,
}

impl Entry {
    pub fn new(id: String, version: Option<Version>) -> Self {
        Self { id, version }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Index;

impl Index {
    pub fn load(_lib: &Path) -> Self {
        Self
    }

    pub fn get(&self, _clip: &Path) -> Option<&Entry> {
        None
    }

    pub fn deleted_cloud_only(&mut self, _clip: &Path, _id: &str) {}
    pub fn moved_to_cloud(&mut self, _clip: &Path, _place: String) {}
    pub fn deleted(&mut self, _clip: &Path) {}
    pub fn used(&mut self, _clip: &Path) {}
    pub fn save_used(&mut self) {}

    pub fn forget(&mut self, _clip: &Path) -> Option<Entry> {
        None
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Remote {
    pub id: String,
    pub state: String,
    pub deleted_at: Option<String>,
    pub held_on: Vec<String>,
}

impl Remote {
    pub fn live(&self) -> bool {
        false
    }
}

pub(crate) fn play_links(_id: &str) -> Result<(String, Option<String>), String> {
    Err("Cloud storage is disabled in NitroClip".into())
}

pub(crate) fn link(_id: &str) -> Result<(String, String), String> {
    Err("Cloud storage is disabled in NitroClip".into())
}
