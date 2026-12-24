//! Apps-page state: what to install, and the scanned packages with their
//! filters and selection.

use std::collections::BTreeSet;
use std::path::PathBuf;

use ltbox_core::{i18n::tr, tr_args};

use crate::device_tools_settings::DeviceToolsSettings;
pub(crate) use ltbox_device::tools::install::{InstallFlags, InstallItem, InstallOutcome, KitApp};
pub(crate) use ltbox_device::tools::packages::{
    ApplyReport, PackageAction, PackageEntry, PackageOutcome, PackageState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AppsTab {
    #[default]
    Install,
    Remove,
}

pub(crate) const INSTALL_EXTENSIONS: [&str; 4] = ["apk", "xapk", "apks", "apkm"];

/// Result of an install run. `results` lines up with `items`.
#[derive(Debug, Clone)]
pub(crate) struct AppsInstalled {
    pub(crate) items: Vec<InstallItem>,
    pub(crate) results: Vec<(String, InstallOutcome)>,
    pub(crate) connection_lost: bool,
}

/// The buttons under the list. [`PackageAction`] adds the keep-data choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppsAction {
    Remove,
    Disable,
    Restore,
}

impl AppsAction {
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::Remove => "apps_remove",
            Self::Disable => "apps_disable",
            Self::Restore => "apps_restore",
        }
    }

    fn fits(self, entry: &PackageEntry) -> bool {
        !entry.protected
            && match self {
                Self::Remove => entry.state != PackageState::Removed,
                Self::Disable => entry.state == PackageState::Installed,
                Self::Restore => entry.state != PackageState::Installed,
            }
    }
}

/// What the open confirm dialog will run.
#[derive(Debug, Clone)]
pub(crate) struct AppsConfirm {
    pub(crate) action: PackageAction,
    pub(crate) packages: Vec<String>,
}

/// Result of a confirmed action. `rescan` is `None` after a lost connection.
#[derive(Debug, Clone)]
pub(crate) struct AppsApplied {
    pub(crate) serial: String,
    pub(crate) report: ApplyReport,
    pub(crate) rescan: Option<Result<Vec<PackageEntry>, String>>,
}

pub(crate) struct AppsState {
    pub(crate) tab: AppsTab,
    /// Serial of the scanned tablet; empty before the first scan.
    pub(crate) serial: String,
    pub(crate) entries: Vec<PackageEntry>,
    pub(crate) selected: BTreeSet<String>,
    pub(crate) search: String,
    pub(crate) bloat_only: bool,
    pub(crate) hide_system: bool,
    pub(crate) keep_data: bool,
    pub(crate) confirm: Option<AppsConfirm>,
    pub(crate) results: Vec<(String, PackageOutcome)>,
    /// Apps in the kit folder, and the names ticked for install.
    pub(crate) kit: Vec<KitApp>,
    pub(crate) ticked: BTreeSet<String>,
    /// Files waiting to be installed.
    pub(crate) queue: Vec<PathBuf>,
    pub(crate) flags: InstallFlags,
    pub(crate) install_results: Vec<(String, InstallOutcome)>,
}

impl AppsState {
    pub(crate) fn new(saved: &DeviceToolsSettings) -> Self {
        Self {
            tab: AppsTab::default(),
            serial: String::new(),
            entries: Vec::new(),
            selected: BTreeSet::new(),
            search: String::new(),
            bloat_only: saved.apps_bloat_only,
            hide_system: saved.apps_hide_system,
            keep_data: saved.apps_keep_data,
            confirm: None,
            results: Vec::new(),
            kit: Vec::new(),
            ticked: BTreeSet::new(),
            queue: Vec::new(),
            flags: InstallFlags {
                replace: saved.apps_replace,
                grant: saved.apps_grant,
                ..InstallFlags::default()
            },
            install_results: Vec::new(),
        }
    }

    /// Drop everything read from a device; filters and choices stay.
    pub(crate) fn forget_device(&mut self) {
        self.forget_scan();
        self.install_results.clear();
    }

    /// Drop the Remove tab's list.
    pub(crate) fn forget_scan(&mut self) {
        self.serial.clear();
        self.entries.clear();
        self.selected.clear();
        self.confirm = None;
        self.results.clear();
    }

    /// Add `file` unless it is already waiting. False if it is not a package.
    pub(crate) fn queue_file(&mut self, file: PathBuf) -> bool {
        let installable = file.extension().is_some_and(|extension| {
            INSTALL_EXTENSIONS
                .iter()
                .any(|e| extension.eq_ignore_ascii_case(e))
        });
        if installable && !self.queue.contains(&file) {
            self.queue.push(file);
        }
        installable
    }

    pub(crate) fn load_kit(&mut self, kit: Vec<KitApp>) {
        self.ticked
            .retain(|name| kit.iter().any(|app| &app.name == name));
        self.kit = kit;
    }

    pub(crate) fn toggle_kit(&mut self, name: &str) {
        if !self.ticked.remove(name) && self.kit.iter().any(|app| app.name == name) {
            self.ticked.insert(name.to_string());
        }
    }

    pub(crate) fn ticked_items(&self) -> Vec<InstallItem> {
        self.kit
            .iter()
            .filter(|app| self.ticked.contains(&app.name))
            .map(|app| InstallItem::Kit(app.clone()))
            .collect()
    }

    pub(crate) fn queued_items(&self) -> Vec<InstallItem> {
        self.queue.iter().cloned().map(InstallItem::File).collect()
    }

    /// Take what installed off the queue and untick it; the rest stays.
    pub(crate) fn finish_install(&mut self, done: AppsInstalled) {
        for (item, (_, outcome)) in done.items.iter().zip(&done.results) {
            if *outcome != InstallOutcome::Done {
                continue;
            }
            match item {
                InstallItem::Kit(app) => {
                    self.ticked.remove(&app.name);
                }
                InstallItem::File(file) => self.queue.retain(|f| f != file),
            }
        }
        self.install_results = done.results;
        // The installed apps are not in the scanned list.
        self.forget_scan();
    }

    pub(crate) fn load_scan(&mut self, serial: String, entries: Vec<PackageEntry>) {
        self.serial = serial;
        self.selected = entries
            .iter()
            .filter(|e| e.bloat.is_some() && e.state == PackageState::Installed && !e.protected)
            .map(|e| e.name.clone())
            .collect();
        self.entries = entries;
    }

    pub(crate) fn toggle(&mut self, name: &str) {
        if self.selected.remove(name) {
            return;
        }
        if self.entries.iter().any(|e| e.name == name && !e.protected) {
            self.selected.insert(name.to_string());
        }
    }

    /// Entries the filters leave on screen, in scan order. "Hide system" keeps
    /// bloat (mostly system apps) and anything removed or disabled, so it can
    /// still be restored.
    pub(crate) fn visible(&self) -> impl Iterator<Item = &PackageEntry> {
        let needle = self.search.trim().to_lowercase();
        self.entries.iter().filter(move |e| {
            (!self.bloat_only || e.bloat.is_some())
                && (!self.hide_system
                    || !e.system
                    || e.bloat.is_some()
                    || e.state != PackageState::Installed)
                && (needle.is_empty()
                    || e.name.to_lowercase().contains(&needle)
                    || e.bloat
                        .is_some_and(|label| label.to_lowercase().contains(&needle)))
        })
    }

    /// Whether [`Self::targets`] would be non-empty, over an already filtered
    /// list.
    pub(crate) fn has_target(&self, visible: &[&PackageEntry], action: AppsAction) -> bool {
        visible
            .iter()
            .any(|e| self.selected.contains(&e.name) && action.fits(e))
    }

    /// Selected, visible packages that `action` can act on.
    pub(crate) fn targets(&self, action: AppsAction) -> Vec<String> {
        self.visible()
            .filter(|e| self.selected.contains(&e.name) && action.fits(e))
            .map(|e| e.name.clone())
            .collect()
    }

    /// Package name, led by the English app name for known bloat.
    pub(crate) fn display_name(&self, name: &str) -> String {
        match self
            .entries
            .iter()
            .find(|e| e.name == name)
            .and_then(|e| e.bloat)
        {
            Some(label) => format!("{label} ({name})"),
            None => name.to_string(),
        }
    }
}

/// The one label shown beside an entry.
pub(crate) fn entry_label_key(entry: &PackageEntry) -> &'static str {
    if entry.protected {
        "apps_label_protected"
    } else if entry.state == PackageState::Removed {
        "apps_label_removed"
    } else if entry.state == PackageState::Disabled {
        "apps_label_disabled"
    } else if entry.bloat.is_some() {
        "apps_label_bloat"
    } else if entry.system {
        "apps_label_system"
    } else {
        "apps_label_app"
    }
}

pub(crate) fn outcome_text(outcome: &PackageOutcome) -> String {
    match outcome {
        PackageOutcome::Removed => tr("apps_result_removed"),
        PackageOutcome::Disabled => tr("apps_result_disabled"),
        PackageOutcome::Restored => tr("apps_result_restored"),
        PackageOutcome::NotRun => tr("apps_result_not_run"),
        PackageOutcome::Failed(why) => failed_text(why),
    }
}

pub(crate) fn install_outcome_text(outcome: &InstallOutcome) -> String {
    match outcome {
        InstallOutcome::Done => tr("apps_result_installed"),
        InstallOutcome::NotRun => tr("apps_result_not_run"),
        InstallOutcome::Failed(why) => failed_text(why),
    }
}

fn failed_text(why: &str) -> String {
    // `pm` can answer with nothing, leaving only the joining "; ".
    let why = why.trim_matches(|c: char| c == ';' || c.is_whitespace());
    let reason = if why.is_empty() {
        tr("apps_no_reason")
    } else {
        why.to_string()
    };
    tr_args!("apps_result_failed", reason = reason)
}
