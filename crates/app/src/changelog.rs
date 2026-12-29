//! Release notes embedded from `CHANGELOG.md` for the post-update What's new
//! window and the About pane's release history.

use std::sync::OnceLock;

const SOURCE: &str = include_str!("../../../CHANGELOG.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    Added,
    Improved,
    Fixed,
}

impl SectionKind {
    pub fn label(self) -> &'static str {
        match self {
            SectionKind::Added => "New",
            SectionKind::Improved => "Improved",
            SectionKind::Fixed => "Fixed",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            SectionKind::Added => egui_phosphor::regular::SPARKLE,
            SectionKind::Improved => egui_phosphor::regular::ARROW_CIRCLE_UP,
            SectionKind::Fixed => egui_phosphor::regular::WRENCH,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogSection {
    pub kind: SectionKind,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogEntry {
    pub version: String,
    pub date: String,
    pub sections: Vec<ChangelogSection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WhatsNew {
    /// Nothing to show, or the first install (skip the popup and save the version).
    Nothing,
    FirstInstall,
    /// Updates to show, newest first, including any skipped versions in between.
    Updated { entries: Vec<ChangelogEntry> },
    /// The running version is older than the last seen version.
    RolledBack { version: String },
}

fn parse_heading(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("## ")?.trim();
    if rest.is_empty() {
        return None;
    }
    let mut parts = rest.splitn(2, char::is_whitespace);
    let version = parts.next()?.trim().to_owned();
    if version.is_empty() || !version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) {
        return None;
    }
    let date = parts
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches(['—', '–', '-', '|', ':'])
        .trim()
        .to_owned();
    Some((version, date))
}

fn parse_section_heading(line: &str) -> Option<SectionKind> {
    let rest = line.trim_start_matches('#').trim().to_ascii_lowercase();
    if rest.is_empty() {
        return None;
    }
    match rest.as_str() {
        "added" | "new" | "new in" => Some(SectionKind::Added),
        "improved" | "changed" | "improvements" => Some(SectionKind::Improved),
        "fixed" | "fixes" | "bug fixes" => Some(SectionKind::Fixed),
        _ => None,
    }
}

/// Parse the markdown changelog into entries in file order.
pub fn parse(text: &str) -> Vec<ChangelogEntry> {
    let mut entries: Vec<ChangelogEntry> = Vec::new();
    let mut current: Option<ChangelogEntry> = None;
    let mut kind: Option<SectionKind> = None;
    for raw in text.lines() {
        let line = raw.trim_end();
        if line.starts_with("## ") {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            if let Some((version, date)) = parse_heading(line) {
                current = Some(ChangelogEntry { version, date, sections: Vec::new() });
                kind = None;
            }
            continue;
        }
        let Some(entry) = current.as_mut() else { continue };
        if line.starts_with("### ") || line.starts_with("#### ") {
            kind = parse_section_heading(line);
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(kind) = kind else { continue };
        let Some(item) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) else {
            // Continuation of the previous bullet (wrap in the markdown file).
            if let Some(section) = entry.sections.last_mut().filter(|s| s.kind == kind)
                && let Some(last) = section.items.last_mut()
            {
                last.push(' ');
                last.push_str(trimmed);
            }
            continue;
        };
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if let Some(section) = entry.sections.last_mut().filter(|s| s.kind == kind) {
            section.items.push(item.to_owned());
        } else {
            entry.sections.push(ChangelogSection { kind, items: vec![item.to_owned()] });
        }
    }
    if let Some(entry) = current.take() {
        entries.push(entry);
    }
    // The window renders plain text: strip inline Markdown markers while
    // keeping the changelog readable as Markdown on GitHub.
    for entry in &mut entries {
        for section in &mut entry.sections {
            for item in &mut section.items {
                *item = item.replace("**", "").replace('`', "");
            }
        }
    }
    entries
}

/// All embedded changelog entries (file order, newest first).
pub fn entries() -> &'static [ChangelogEntry] {
    static ENTRIES: OnceLock<Vec<ChangelogEntry>> = OnceLock::new();
    ENTRIES.get_or_init(|| parse(SOURCE))
}

pub fn entry_for(version: &str) -> Option<&'static ChangelogEntry> {
    entries().iter().find(|entry| entry.version == version)
}

/// Decide what post-update window to show.
///
/// - A first install skips the popup (`FirstInstall`, caller saves the version).
/// - A newer running version shows every changelog entry between `last_seen`
///   (exclusive) and `current` (inclusive), newest first, including skipped
///   versions; with no last seen on an existing install, it shows all entries
///   up to `current`.
/// - A rollback to an older version never shows changelog entries, just a small
///   rolled-back notice.
/// - A missing entry for the running version shows nothing.
pub fn whats_new_to_show(
    last_seen: Option<&str>,
    current: &str,
    entries: &[ChangelogEntry],
    first_run: bool,
) -> WhatsNew {
    if first_run {
        return WhatsNew::FirstInstall;
    }
    if let Some(last) = last_seen {
        if current == last {
            return WhatsNew::Nothing;
        }
        if crate::update_sign::compare_versions(current, last) == std::cmp::Ordering::Less {
            return WhatsNew::RolledBack { version: current.to_owned() };
        }
    }
    if !entries.iter().any(|entry| entry.version == current) {
        return WhatsNew::Nothing;
    }
    let mut selected: Vec<ChangelogEntry> = entries
        .iter()
        .filter(|entry| {
            let at_or_before_current = crate::update_sign::compare_versions(&entry.version, current) != std::cmp::Ordering::Greater;
            let after_last_seen = last_seen.is_none_or(|last| crate::update_sign::compare_versions(&entry.version, last) == std::cmp::Ordering::Greater);
            at_or_before_current && after_last_seen
        })
        .cloned()
        .collect();
    selected.sort_by(|a, b| crate::update_sign::compare_versions(&b.version, &a.version));
    if selected.is_empty() { WhatsNew::Nothing } else { WhatsNew::Updated { entries: selected } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<ChangelogEntry> {
        parse(
            "# Changelog\n\n## 0.11.0-nitro.76 — 2026-12-29\n\n### Added\n- New window\n- Another thing\n  wrapped onto a second line\n### Fixed\n- A bug\n\n## 0.11.0-nitro.75 — 2026-12-28\n\n### Improved\n- Better pointer\n\n## 0.11.0-nitro.74 — 2026-12-27\n\n### Added\n- Profiles\n",
        )
    }

    #[test]
    fn parses_versions_dates_sections_and_wrapped_bullets() {
        let entries = sample();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].version, "0.11.0-nitro.76");
        assert_eq!(entries[0].date, "2026-12-29");
        assert_eq!(entries[0].sections.len(), 2);
        assert_eq!(entries[0].sections[0].kind, SectionKind::Added);
        assert_eq!(entries[0].sections[0].items[0], "New window");
        assert_eq!(entries[0].sections[0].items[1], "Another thing wrapped onto a second line");
        assert_eq!(entries[0].sections[1].items, vec!["A bug"]);
    }

    #[test]
    fn current_cargo_version_has_a_changelog_entry() {
        let current = env!("CARGO_PKG_VERSION");
        assert!(entry_for(current).is_some(), "CHANGELOG.md is missing a section for current version {current}");
    }

    #[test]
    fn whats_new_skips_first_install_and_equals_nothing_when_current() {
        let entries = sample();
        assert_eq!(whats_new_to_show(None, "0.11.0-nitro.76", &entries, true), WhatsNew::FirstInstall);
        assert_eq!(whats_new_to_show(Some("0.11.0-nitro.76"), "0.11.0-nitro.76", &entries, false), WhatsNew::Nothing);
    }

    #[test]
    fn whats_new_shows_upgrade_and_collapses_skipped_versions() {
        let entries = sample();
        // Existing user upgrading before the first changelog build: last seen unknown, show all up to current.
        let WhatsNew::Updated { entries: all } = whats_new_to_show(None, "0.11.0-nitro.76", &entries, false) else { panic!() };
        assert_eq!(all.iter().map(|e| e.version.as_str()).collect::<Vec<_>>(), ["0.11.0-nitro.76", "0.11.0-nitro.75", "0.11.0-nitro.74"]);
        // One version behind: only the new entry.
        let WhatsNew::Updated { entries: one } = whats_new_to_show(Some("0.11.0-nitro.75"), "0.11.0-nitro.76", &entries, false) else { panic!() };
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].version, "0.11.0-nitro.76");
        // Skipped a version: both entries, newest first.
        let WhatsNew::Updated { entries: skipped } = whats_new_to_show(Some("0.11.0-nitro.74"), "0.11.0-nitro.76", &entries, false) else { panic!() };
        assert_eq!(skipped.iter().map(|e| e.version.as_str()).collect::<Vec<_>>(), ["0.11.0-nitro.76", "0.11.0-nitro.75"]);
    }

    #[test]
    fn whats_new_rollback_shows_notice_and_missing_entry_shows_nothing() {
        let entries = sample();
        assert_eq!(
            whats_new_to_show(Some("0.11.0-nitro.76"), "0.11.0-nitro.75", &entries, false),
            WhatsNew::RolledBack { version: "0.11.0-nitro.75".into() }
        );
        assert_eq!(whats_new_to_show(Some("0.11.0-nitro.75"), "0.11.0-nitro.77", &entries, false), WhatsNew::Nothing);
        assert_eq!(whats_new_to_show(None, "0.11.0-nitro.99", &entries, false), WhatsNew::Nothing);
    }
}

/// Render the What's new dialog body (or a single release-history entry).
/// Plain text only; `https://` links open in the browser.
pub fn render_dialog(
    ui: &mut egui::Ui,
    current: Option<&str>,
    entries: &[ChangelogEntry],
    dismiss: &mut bool,
    open_notes: &mut Option<String>,
    scroll_id: &str,
) {
    use crate::theme::{self, W};
    use crate::ui_kit::{self, Btn};
    let p = theme::pal(ui);
    if let Some(current) = current {
        ui_kit::dialog_title(ui, &format!("What's new in NitroClip {current}"));
        if let Some(first) = entries.first() {
            ui.horizontal(|ui| {
                egui::Frame::new()
                    .fill(p.control)
                    .corner_radius(6)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(theme::text(format!("v{}", first.version), 12.0, W::Semibold).color(p.text));
                    });
                if !first.date.is_empty() {
                    ui.label(theme::text(&first.date, 12.0, W::Regular).color(p.text3));
                }
            });
            ui.add_space(6.0);
        }
    } else if let Some(entry) = entries.first() {
        ui_kit::dialog_title(ui, &format!("NitroClip {}", entry.version));
        if !entry.date.is_empty() {
            ui.label(theme::text(&entry.date, 12.0, W::Regular).color(p.text3));
        }
        ui.add_space(6.0);
    }
    egui::ScrollArea::vertical()
        .id_salt(scroll_id)
        .max_height(250.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, entry) in entries.iter().enumerate() {
                if i == 0 {
                    render_entry(ui, entry);
                } else {
                    let title = if entry.date.is_empty() { format!("NitroClip {}", entry.version) } else { format!("NitroClip {} — {}", entry.version, entry.date) };
                    egui::CollapsingHeader::new(theme::text(title, 13.0, W::Semibold).color(p.text2))
                        .id_salt(format!("{scroll_id}_old_{i}"))
                        .default_open(false)
                        .show(ui, |ui| render_entry(ui, entry));
                }
            }
        });
    ui.add_space(8.0);
    ui_kit::dialog_buttons(ui, |ui| {
        if let Some(first) = entries.first()
            && Btn::ghost("See full release notes").small().show(ui).clicked()
        {
            *open_notes = Some(first.version.clone());
        }
        if Btn::primary("Got it").show(ui).clicked() {
            *dismiss = true;
        }
    });
}

fn render_entry(ui: &mut egui::Ui, entry: &ChangelogEntry) {
    use crate::theme::{self, W};
    let p = theme::pal(ui);
    for section in &entry.sections {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(theme::text(section.kind.icon(), 15.0, W::Regular).color(p.primary));
            ui.label(theme::text(section.kind.label(), 13.0, W::Semibold).color(p.text));
        });
        const HIGHLIGHTS: usize = 6;
        for item in section.items.iter().take(HIGHLIGHTS) {
            render_item(ui, item);
        }
        if section.items.len() > HIGHLIGHTS {
            let rest = &section.items[HIGHLIGHTS..];
            egui::CollapsingHeader::new(theme::text(format!("{} more", rest.len()), 12.5, W::Regular).color(p.text2))
                .id_salt((entry.version.as_str(), section.kind.label(), "more"))
                .default_open(false)
                .show(ui, |ui| {
                    for item in rest {
                        render_item(ui, item);
                    }
                });
        }
    }
    ui.add_space(4.0);
}

fn render_item(ui: &mut egui::Ui, text: &str) {
    use crate::theme::{self, W};
    let p = theme::pal(ui);
    ui.horizontal_wrapped(|ui| {
        ui.label(theme::text("•", 13.0, W::Regular).color(p.primary));
        for (kind, segment) in split_links(text) {
            match kind {
                LinkPart::Text => {
                    ui.label(theme::text(segment, 13.0, W::Regular).color(p.text2));
                }
                LinkPart::Url => {
                    let response = ui.link(theme::text(segment, 13.0, W::Regular).color(p.primary));
                    if response.clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(segment));
                    }
                }
            }
        }
    });
    ui.add_space(2.0);
}

#[derive(Debug, PartialEq, Eq)]
enum LinkPart {
    Text,
    Url,
}

/// Split text into plain and http(s) URL parts for rendering; only http/https
/// links are clickable (no HTML, no other schemes).
fn split_links(text: &str) -> Vec<(LinkPart, &str)> {
    let mut out: Vec<(LinkPart, &str)> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let next = ["https://", "http://"]
            .iter()
            .filter_map(|scheme| rest.find(scheme))
            .min();
        let Some(start) = next else {
            out.push((LinkPart::Text, rest));
            break;
        };
        if start > 0 {
            out.push((LinkPart::Text, &rest[..start]));
        }
        let after = &rest[start..];
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '}' | '<' | '>' | '"'))
            .unwrap_or(after.len());
        let url = &after[..end];
        out.push((LinkPart::Url, url));
        rest = &after[end..];
    }
    out
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn splits_only_http_links() {
        let parts = split_links("see https://nitrocmd.app/releases/ for notes");
        assert_eq!(
            parts,
            vec![
                (LinkPart::Text, "see "),
                (LinkPart::Url, "https://nitrocmd.app/releases/"),
                (LinkPart::Text, " for notes")
            ]
        );
        assert_eq!(split_links("no links <b>here</b>"), vec![(LinkPart::Text, "no links <b>here</b>")]);
    }
}
