//! Apps-page workers: install, scan and apply over ADB. Each runs on a blocking thread.

use std::path::{Path, PathBuf};

use ltbox_core::{i18n::tr, tr_args};
use ltbox_device::adb::{AdbError, AdbManager};
use ltbox_device::tools::install::install_batch;
use ltbox_device::tools::packages::{apply, rescan, scan};

use crate::{
    AppsApplied, AppsInstalled, InstallFlags, InstallItem, PackageAction, PackageEntry,
    PackageOutcome, install_outcome_text, outcome_text,
};

pub(crate) const TABLET_CHANGED: &str = "err_tools_tablet_changed";

/// The app kit: one subfolder per app.
pub(crate) fn apps_dir() -> PathBuf {
    ltbox_core::app_paths::auto_output_root().join("apps")
}

/// Connect to the tablet whose serial the caller showed the user, and to no
/// other one.
pub(crate) fn connect_expected(serial: &str) -> Result<AdbManager, String> {
    connect_to(serial, "err_tools_other_device")
}

/// [`connect_expected`] with the caller's words for another tablet.
pub(crate) fn connect_to(serial: &str, other_key: &str) -> Result<AdbManager, String> {
    let mut adb = AdbManager::new();
    check_probe(adb.check_device())?;
    check_serial(adb.serial(), serial, other_key)?;
    Ok(adb)
}

/// `Err` from the probe means the target could not be chosen; its text says why.
fn check_probe(probe: Result<bool, AdbError>) -> Result<(), String> {
    match probe {
        Ok(true) => Ok(()),
        Ok(false) => Err(tr("err_no_adb_device_replug")),
        Err(e) => Err(e.to_string()),
    }
}

fn scanned(listed: Result<Vec<PackageEntry>, AdbError>) -> Result<Vec<PackageEntry>, String> {
    let entries = listed.map_err(|e| tr_args!("err_apps_scan_failed", error = e))?;
    ltbox_core::live!(
        "[Apps] {}",
        tr_args!("log_apps_scanned", count = entries.len())
    );
    Ok(entries)
}

pub(crate) fn apps_scan_worker(serial: &str) -> Result<Vec<PackageEntry>, String> {
    scanned(scan(&mut connect_expected(serial)?))
}

pub(crate) fn apps_apply_worker(
    serial: String,
    action: PackageAction,
    packages: Vec<String>,
) -> Result<AppsApplied, String> {
    let mut adb = connect_expected(&serial)?;
    let mut removed = matches!(action, PackageAction::Remove { .. }).then(RemovedList::new);
    let report = apply(
        &mut adb,
        &serial,
        &packages,
        action,
        &mut |package, outcome| {
            if let Some(list) = &mut removed {
                list.note(package, outcome);
            }
            ltbox_core::live!(
                "[Apps] {}",
                tr_args!(
                    "log_apps_item",
                    package = package,
                    result = outcome_text(outcome)
                )
            );
        },
    );
    if let Some(path) = removed.and_then(|list| list.saved) {
        ltbox_core::live!(
            "[Apps] {}",
            tr_args!("log_apps_list_saved", path = path.display())
        );
    }
    let rescan = (!report.connection_lost)
        .then(|| rescan(&mut adb, &serial))
        .flatten()
        .map(scanned);
    Ok(AppsApplied {
        serial,
        report,
        rescan,
    })
}

pub(crate) fn apps_install_worker(
    serial: &str,
    items: Vec<InstallItem>,
    flags: InstallFlags,
) -> Result<AppsInstalled, String> {
    let mut adb = connect_to(serial, TABLET_CHANGED)?;
    let total = items.len();
    let scratch = ltbox_core::app_paths::work_dir_for("apps");
    let report = install_batch(
        &mut adb,
        serial,
        &items,
        flags,
        &scratch,
        &mut |n, name, outcome| match outcome {
            None => ltbox_core::live!(
                "[Apps] {}",
                tr_args!("log_apps_installing", n = n + 1, total = total, name = name)
            ),
            Some(outcome) => ltbox_core::live!(
                "[Apps] {}",
                tr_args!(
                    "log_apps_item",
                    package = name,
                    result = install_outcome_text(outcome)
                )
            ),
        },
    );
    Ok(AppsInstalled {
        items,
        results: report.items,
        connection_lost: report.connection_lost,
    })
}

fn check_serial(found: Option<&str>, expected: &str, other_key: &str) -> Result<(), String> {
    if found != Some(expected) {
        return Err(tr(other_key));
    }
    Ok(())
}

/// The names a removal took away, including the ones it could only disable, so
/// they can be restored later. Each is written as it happens, so a crash keeps
/// it. Outside `outputs`, which the temp-file cleanup deletes.
pub(crate) struct RemovedList {
    dir: PathBuf,
    stamp: String,
    pub(crate) saved: Option<PathBuf>,
}

impl RemovedList {
    pub(crate) fn new() -> Self {
        Self::in_dir(ltbox_core::app_paths::auto_output_root().join("debloat"))
    }

    pub(crate) fn in_dir(dir: PathBuf) -> Self {
        Self {
            dir,
            stamp: chrono::Local::now().format("%Y%m%d_%H%M%S").to_string(),
            saved: None,
        }
    }

    pub(crate) fn note(&mut self, name: &str, outcome: &PackageOutcome) {
        if !matches!(outcome, PackageOutcome::Removed | PackageOutcome::Disabled) {
            return;
        }
        match append_name(&self.dir, &self.stamp, name) {
            Ok(path) => self.saved = Some(path),
            Err(e) => {
                ltbox_core::live!("[Apps] {}", tr_args!("log_apps_list_failed", error = e))
            }
        }
    }
}

fn append_name(dir: &Path, stamp: &str, name: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;

    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{stamp}.txt"));
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    writeln!(file, "{name}")?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_removed_name_is_on_disk_as_soon_as_it_is_noted() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().join("debloat");
        let mut list = RemovedList {
            dir: dir.clone(),
            stamp: "s".into(),
            saved: None,
        };
        let path = dir.join("s.txt");
        list.note("com.failed", &PackageOutcome::Failed("no".into()));
        list.note("com.skipped", &PackageOutcome::NotRun);
        assert!(!path.exists());
        list.note("com.a", &PackageOutcome::Removed);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "com.a\n");
        list.note("com.b", &PackageOutcome::Disabled);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "com.a\ncom.b\n");
        assert_eq!(list.saved, Some(path));
    }

    #[test]
    fn a_selection_error_is_not_reported_as_no_device() {
        let _app = crate::App::default(); // installs the translator
        assert_eq!(check_probe(Ok(true)), Ok(()));
        assert_eq!(check_probe(Ok(false)), Err(tr("err_no_adb_device_replug")));
        for error in [
            AdbError::MultipleDevices,
            AdbError::AmbiguousTarget,
            AdbError::TargetMismatch {
                expected: "A".into(),
                found: "B".into(),
            },
        ] {
            let text = error.to_string();
            assert_eq!(check_probe(Err(error)), Err(text));
        }
    }

    #[test]
    fn another_tablet_is_worded_for_the_tab_that_asked() {
        let _app = crate::App::default(); // installs the translator
        for key in ["err_tools_other_device", TABLET_CHANGED] {
            assert_eq!(check_serial(Some("A"), "A", key), Ok(()));
            assert_eq!(check_serial(Some("B"), "A", key), Err(tr(key)));
        }
    }
}
