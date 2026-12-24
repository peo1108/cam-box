//! Apps-page workers: scan and apply over ADB. Each runs on a blocking thread.

use std::path::{Path, PathBuf};

use ltbox_core::{i18n::tr, tr_args};
use ltbox_device::adb::AdbManager;
use ltbox_device::tools::packages::{apply, scan};

use crate::{ApplyReport, AppsApplied, PackageAction, PackageEntry, PackageOutcome, outcome_text};

/// Connect to the tablet whose serial the caller showed the user, and to no
/// other one.
pub(crate) fn connect_expected(serial: &str) -> Result<AdbManager, String> {
    let mut adb = AdbManager::new();
    if !adb.check_device().unwrap_or(false) {
        return Err(tr("err_no_adb_device_replug"));
    }
    if adb.serial() != Some(serial) {
        return Err(tr("err_tools_other_device"));
    }
    Ok(adb)
}

fn scan_packages(adb: &mut AdbManager) -> Result<Vec<PackageEntry>, String> {
    let entries = scan(adb).map_err(|e| tr_args!("err_apps_scan_failed", error = e))?;
    ltbox_core::live!(
        "[Apps] {}",
        tr_args!("log_apps_scanned", count = entries.len())
    );
    Ok(entries)
}

pub(crate) fn apps_scan_worker(serial: &str) -> Result<Vec<PackageEntry>, String> {
    scan_packages(&mut connect_expected(serial)?)
}

pub(crate) fn apps_apply_worker(
    serial: String,
    action: PackageAction,
    packages: Vec<String>,
) -> Result<AppsApplied, String> {
    let mut adb = connect_expected(&serial)?;
    let report = apply(&mut adb, &packages, action, &mut |package, outcome| {
        ltbox_core::live!(
            "[Apps] {}",
            tr_args!(
                "log_apps_item",
                package = package,
                result = outcome_text(outcome)
            )
        );
    });
    if matches!(action, PackageAction::Remove { .. }) {
        record_removed(&report);
    }
    let rescan = (!report.connection_lost).then(|| scan_packages(&mut adb));
    Ok(AppsApplied {
        serial,
        report,
        rescan,
    })
}

/// Keep the names a removal took away, including the ones it could only
/// disable, so they can be restored later. Outside `outputs`, which the
/// temp-file cleanup deletes.
fn record_removed(report: &ApplyReport) {
    let names: Vec<&str> = report
        .items
        .iter()
        .filter(|(_, o)| matches!(o, PackageOutcome::Removed | PackageOutcome::Disabled))
        .map(|(name, _)| name.as_str())
        .collect();
    if names.is_empty() {
        return;
    }
    let dir = ltbox_core::app_paths::auto_output_root().join("debloat");
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
    match append_names(&dir, &stamp, &names) {
        Ok(path) => ltbox_core::live!(
            "[Apps] {}",
            tr_args!("log_apps_list_saved", path = path.display())
        ),
        Err(e) => ltbox_core::live!("[Apps] {}", tr_args!("log_apps_list_failed", error = e)),
    }
}

fn append_names(dir: &Path, stamp: &str, names: &[&str]) -> std::io::Result<PathBuf> {
    use std::io::Write;

    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{stamp}.txt"));
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    for name in names {
        writeln!(file, "{name}")?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_names_are_appended_one_per_line() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().join("debloat");
        append_names(&dir, "s", &["com.a", "com.b"]).unwrap();
        let path = append_names(&dir, "s", &["com.c"]).unwrap();
        assert_eq!(path, dir.join("s.txt"));
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "com.a\ncom.b\ncom.c\n"
        );
    }
}
