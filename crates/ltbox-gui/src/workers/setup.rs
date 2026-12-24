//! Setup-page workers: the probe and the run. Each runs on a blocking thread.

use ltbox_core::i18n::tr;
use ltbox_core::tr_args;
use ltbox_device::tools::install::{ApkSet, KitApp, read_kit};
use ltbox_device::tools::packages::{PackageState, scan};
use ltbox_device::tools::setup::{HttpApkFetcher, run, supported_rates};

use crate::{
    SetupDevice, SetupPlan, SetupRun, SetupStep, StepOutcome, apps_dir, connect_expected,
    setup_outcome_text, setup_step_key,
};

pub(crate) fn setup_probe_worker(serial: &str) -> Result<SetupDevice, String> {
    let mut adb = connect_expected(serial)?;
    let rates = supported_rates(&mut adb);
    // The same choice the debloat step makes.
    let bloat = scan(&mut adb)
        .map(|packages| {
            packages
                .into_iter()
                .filter(|p| p.state == PackageState::Installed && !p.protected)
                .filter_map(|p| p.bloat.map(|label| format!("{label} ({})", p.name)))
                .collect()
        })
        .map_err(|e| tr_args!("err_apps_scan_failed", error = e));
    Ok(SetupDevice { rates, bloat })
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
    let mut adb = connect_expected(&serial)?;
    add_laban_kit(&mut plan, read_kit(&apps_dir()));
    let outcomes = run(&mut adb, &plan, &HttpApkFetcher, &mut |step, outcome| {
        ltbox_core::live!(
            "[Setup] {}",
            tr_args!(
                "log_apps_item",
                package = tr(setup_step_key(step)),
                result = setup_outcome_text(outcome)
            )
        );
    });
    let connection_lost = connection_lost(&outcomes, || adb.shell("true").is_ok());
    Ok(SetupRun {
        serial,
        outcomes,
        connection_lost,
    })
}

/// Only the last step has no `NotRun` behind it to show a loss, so ask the
/// tablet. A failed last step never rebooted it.
fn connection_lost(outcomes: &[(SetupStep, StepOutcome)], alive: impl FnOnce() -> bool) -> bool {
    outcomes.iter().any(|(_, o)| *o == StepOutcome::NotRun)
        || (matches!(outcomes.last(), Some((_, StepOutcome::Failed(_)))) && !alive())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_counts_as_lost_only_when_the_run_or_the_probe_says_so() {
        use SetupStep::{Language, Time};
        let done = || StepOutcome::Done(String::new());
        let failed = || StepOutcome::Failed("x".into());
        let unprobed = || -> bool { panic!("no probe needed") };
        assert!(!connection_lost(&[(Time, done())], unprobed));
        // A finished Language step has rebooted the tablet, so nothing is asked.
        assert!(!connection_lost(
            &[(Time, failed()), (Language, done())],
            unprobed
        ));
        assert!(connection_lost(
            &[(Time, failed()), (Language, StepOutcome::NotRun)],
            unprobed
        ));
        assert!(connection_lost(&[(Time, failed())], || false));
        assert!(!connection_lost(&[(Time, failed())], || true));
    }
}
