//! Apps-page state: the scanned packages, filters and selection.

use std::collections::BTreeSet;

use ltbox_core::{i18n::tr, tr_args};
pub(crate) use ltbox_device::tools::packages::{
    ApplyReport, PackageAction, PackageEntry, PackageOutcome, PackageState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AppsTab {
    #[default]
    Remove,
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
}

impl AppsState {
    pub(crate) fn new(hide_system: bool, bloat_only: bool, keep_data: bool) -> Self {
        Self {
            tab: AppsTab::default(),
            serial: String::new(),
            entries: Vec::new(),
            selected: BTreeSet::new(),
            search: String::new(),
            bloat_only,
            hide_system,
            keep_data,
            confirm: None,
            results: Vec::new(),
        }
    }

    /// Drop everything read from a device; filters and choices stay.
    pub(crate) fn forget_device(&mut self) {
        self.serial.clear();
        self.entries.clear();
        self.selected.clear();
        self.confirm = None;
        self.results.clear();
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
        PackageOutcome::Failed(why) => {
            // `pm` can answer with nothing, leaving only the joining "; ".
            let why = why.trim_matches(|c: char| c == ';' || c.is_whitespace());
            let reason = if why.is_empty() {
                tr("apps_no_reason")
            } else {
                why.to_string()
            };
            tr_args!("apps_result_failed", reason = reason)
        }
    }
}
