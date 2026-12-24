//! Setup-page workers: the probe and the run. Each runs on a blocking thread.

use ltbox_core::i18n::tr;
use ltbox_core::tr_args;
use ltbox_device::tools::DeviceShell;
use ltbox_device::tools::install::{ApkSet, KitApp, read_kit};
use ltbox_device::tools::packages::{PackageOutcome, scan};
use ltbox_device::tools::setup::{
    ApkFetcher, HttpApkFetcher, SetupReport, is_junk, run, supported_rates,
};

use crate::{
    JunkApp, RemovedList, SetupDevice, SetupPlan, SetupRun, SetupStep, StepOutcome, TABLET_CHANGED,
    apps_dir, connect_to, setup_outcome_text, setup_step_key,
};

pub(crate) fn setup_probe_worker(serial: &str) -> Result<SetupDevice, String> {
    let mut adb = connect_to(serial, TABLET_CHANGED)?;
    let rates = supported_rates(&mut adb);
    let mut user_bloat = false;
    let bloat = scan(&mut adb)
        .map(|packages| {
            packages
                .into_iter()
                .filter(is_junk)
                .inspect(|p| user_bloat |= !p.system)
                .filter_map(|p| {
                    p.bloat.map(|label| JunkApp {
                        shown: format!("{label} ({})", p.name),
                        package: p.name,
                    })
                })
                .collect()
        })
        .map_err(|e| tr_args!("err_apps_scan_failed", error = e));
    Ok(SetupDevice {
        rates,
        bloat,
        user_bloat,
    })
}

/// The kit folder named `labankey`, in any case, supplies Laban Key.
pub(crate) fn add_laban_kit(plan: &mut SetupPlan, kit: Vec<KitApp>) {
    plan.laban_kit = kit
        .into_iter()
        .find(|app| app.name.eq_ignore_ascii_case("labankey"))
        .map(|app| ApkSet {
            apks: app.apks,
            obbs: Vec::new(),
        });
}

pub(crate) fn setup_run_worker(serial: String, mut plan: SetupPlan) -> Result<SetupRun, String> {
    let mut adb = connect_to(&serial, TABLET_CHANGED)?;
    add_laban_kit(&mut plan, read_kit(&apps_dir()));
    let mut removed = RemovedList::new();
    let report = run_on(&mut adb, &serial, &plan, &HttpApkFetcher, &mut removed);
    if let Some(path) = &removed.saved {
        ltbox_core::live!(
            "[Apps] {}",
            tr_args!("log_apps_list_saved", path = path.display())
        );
    }
    Ok(SetupRun {
        serial,
        outcomes: report.steps,
        connection_lost: report.connection_lost,
    })
}

/// The run itself, on any shell.
fn run_on(
    sh: &mut dyn DeviceShell,
    serial: &str,
    plan: &SetupPlan,
    fetch: &dyn ApkFetcher,
    removed: &mut RemovedList,
) -> SetupReport {
    let mut on_step = |step: SetupStep, outcome: &StepOutcome| {
        ltbox_core::live!(
            "[Setup] {}",
            tr_args!(
                "log_apps_item",
                package = tr(setup_step_key(step)),
                result = setup_outcome_text(outcome)
            )
        );
    };
    let mut on_package = |name: &str, outcome: &PackageOutcome| removed.note(name, outcome);
    run(sh, serial, plan, fetch, &mut on_step, &mut on_package)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use ltbox_device::adb::AdbError;

    use super::*;

    /// A tablet "SER" with two junk apps, which notes what `list` holds when
    /// the second one is removed.
    struct Tablet {
        list: PathBuf,
        seen: String,
    }

    impl DeviceShell for Tablet {
        fn shell(&mut self, cmd: &str) -> Result<String, AdbError> {
            Ok(match cmd {
                "pm list packages -f --user 0" => {
                    "package:/a=com.zui.game\npackage:/a=com.zui.video".into()
                }
                "pm uninstall -k --user 0 com.zui.game" => "Success".into(),
                "pm uninstall -k --user 0 com.zui.video" => {
                    let file = std::fs::read_dir(&self.list)
                        .ok()
                        .and_then(|mut d| d.next());
                    if let Some(file) = file {
                        self.seen = std::fs::read_to_string(file.unwrap().path()).unwrap();
                    }
                    "Success".into()
                }
                "getprop ro.serialno" => "SER".into(),
                _ => String::new(),
            })
        }

        fn push_file(&mut self, _: &std::path::Path, _: &str) -> Result<(), AdbError> {
            unreachable!("nothing is pushed")
        }

        fn pause(&mut self, _: Duration) {}

        fn connection_serial(&self) -> Option<String> {
            Some("SER".into())
        }
    }

    #[test]
    fn debloat_saves_each_removed_name_as_it_happens() {
        let _app = crate::App::default(); // installs the translator
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("debloat");
        let mut tablet = Tablet {
            list: list.clone(),
            seen: String::new(),
        };
        let mut removed = RemovedList::in_dir(list);
        let plan = SetupPlan {
            steps: [SetupStep::Debloat].into(),
            refresh_hz: 60,
            lock_refresh: false,
            locale: "vi-VN".into(),
            persist_locale: false,
            laban_kit: None,
            junk: Some(["com.zui.game", "com.zui.video"].map(String::from).into()),
            downloads: PathBuf::new(),
        };
        let report = run_on(&mut tablet, "SER", &plan, &HttpApkFetcher, &mut removed);
        assert!(!report.connection_lost);
        assert_eq!(tablet.seen, "com.zui.game\n", "saved before the next one");
        assert_eq!(
            std::fs::read_to_string(removed.saved.unwrap()).unwrap(),
            "com.zui.game\ncom.zui.video\n"
        );
    }
}
