use std::cell::Cell;
use std::fs;
use std::path::Path;

use super::*;
use crate::tools::{Event, FakeShell, ZuiRates};

/// Writes a one-byte "APK" and counts the calls.
#[derive(Default)]
struct FakeFetcher {
    calls: Cell<u32>,
    error: Option<&'static str>,
}

impl ApkFetcher for FakeFetcher {
    fn fetch(&self, package: &str, dir: &Path) -> Result<PathBuf, String> {
        self.calls.set(self.calls.get() + 1);
        if let Some(error) = self.error {
            return Err(error.into());
        }
        let path = dir.join(format!("{package}.apk"));
        fs::write(&path, "x").unwrap();
        Ok(path)
    }
}

fn plan(steps: &[SetupStep]) -> SetupPlan {
    SetupPlan {
        steps: steps.iter().copied().collect(),
        refresh_hz: 165,
        lock_refresh: false,
        locale: "vi-VN".into(),
        persist_locale: false,
        laban_kit: None,
        junk: Some(SHOWN.map(String::from).into()),
        downloads: PathBuf::new(),
    }
}

/// The junk the tests' tablets have, as the page listed it.
const SHOWN: [&str; 5] = [
    "com.youku.phone",
    "com.zui.browser",
    "com.zui.game",
    "com.zui.music",
    "com.zui.video",
];

const SERIALNO: &str = "getprop ro.serialno";

/// Run on the tablet "SER". The replies a test queued for the serial are used
/// first; after them the tablet keeps answering.
fn report_with(sh: &mut FakeShell, plan: &SetupPlan, fetch: &dyn ApkFetcher) -> SetupReport {
    for _ in 0..plan.steps.len() * 3 {
        sh.reply(SERIALNO, "SER");
    }
    run(sh, "SER", plan, fetch, &mut |_, _| {}, &mut |_, _| {})
}

fn report(sh: &mut FakeShell, plan: &SetupPlan) -> SetupReport {
    report_with(sh, plan, &FakeFetcher::default())
}

fn run_plan(sh: &mut FakeShell, plan: &SetupPlan) -> Vec<(SetupStep, StepOutcome)> {
    report(sh, plan).steps
}

fn one(sh: &mut FakeShell, plan: &SetupPlan) -> StepOutcome {
    let mut results = run_plan(sh, plan);
    assert_eq!(results.len(), 1);
    results.remove(0).1
}

fn commands(sh: &FakeShell) -> Vec<&str> {
    sh.log
        .iter()
        .filter_map(|event| match event {
            // The check after each step is asserted through `log`.
            Event::Shell(cmd) if cmd != SERIALNO => Some(cmd.as_str()),
            _ => None,
        })
        .collect()
}

#[track_caller]
fn assert_failed_with(outcome: &StepOutcome, text: &str) {
    let StepOutcome::Failed(why) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(why.contains(text), "{why}");
}

fn done(detail: &str) -> StepOutcome {
    StepOutcome::Done(detail.into())
}

#[test]
fn a_colon_is_never_left_without_a_detail() {
    for colon in ["Read back:", "读回：", "Valeur relue :"] {
        let text = with_detail(colon.into(), " ");
        assert_eq!(text, format!("{colon} setup_no_output"));
    }
    assert_eq!(with_detail("Done.".into(), ""), "Done.");
    assert_eq!(with_detail("Read back:".into(), " x\n"), "Read back: x");
}

// ----- runner -----

const AUTO_OFF: &str = "cmd time_zone_detector set_auto_detection_enabled false";
const AUTO_ZONE_OFF: &str = "settings put global auto_time_zone 0";
const SET_ZONE: &str = "cmd alarm set-timezone Asia/Ho_Chi_Minh";
const SUGGEST_ZONE: &str =
    "cmd time_zone_detector suggest_manual_time_zone --zone_id Asia/Ho_Chi_Minh";
const SU_ZONE: &str = "su -c 'setprop persist.sys.timezone Asia/Ho_Chi_Minh'";
const GET_ZONE: &str = "getprop persist.sys.timezone";
const CLOCK_24: &str = "settings put system time_12_24 24";

fn time_replies(sh: &mut FakeShell, zone: &str) {
    sh.reply(AUTO_OFF, "");
    sh.reply(AUTO_ZONE_OFF, "");
    sh.reply(SET_ZONE, "");
    sh.reply(GET_ZONE, zone);
    sh.reply(CLOCK_24, "");
}

const PUT_LOCALE: &str = "settings put system system_locales vi-VN";
const GET_LOCALE: &str = "settings get system system_locales";
const REBOOT: &str = "svc power reboot";

fn language_replies(sh: &mut FakeShell) {
    sh.reply(PUT_LOCALE, "");
    sh.reply(GET_LOCALE, "vi-VN");
    sh.reply(REBOOT, "");
}

#[test]
fn steps_run_in_declaration_order_and_language_reboots_last() {
    let mut sh = FakeShell::default();
    time_replies(&mut sh, "Asia/Ho_Chi_Minh");
    language_replies(&mut sh);
    sh.reply(SERIALNO, "SER");
    sh.reply(SERIALNO, "SER");
    let mut seen = Vec::new();
    let results = run(
        &mut sh,
        "SER",
        &plan(&[SetupStep::Language, SetupStep::Time]),
        &FakeFetcher::default(),
        &mut |step, outcome| seen.push((step, outcome.clone())),
        &mut |_, _| {},
    )
    .steps;
    assert_eq!(
        results,
        [
            (SetupStep::Time, done("Asia/Ho_Chi_Minh")),
            (SetupStep::Language, done("vi-VN")),
        ]
    );
    assert_eq!(seen, results);
    assert_eq!(commands(&sh).last(), Some(&REBOOT));
}

#[test]
fn a_failed_step_does_not_stop_the_next() {
    let mut sh = FakeShell::default();
    time_replies(&mut sh, "Asia/Shanghai");
    sh.reply(SUGGEST_ZONE, "");
    sh.reply(SU_ZONE, "");
    sh.reply(GET_ZONE, "Asia/Shanghai");
    sh.reply(GET_ZONE, "Asia/Shanghai");
    language_replies(&mut sh);
    let results = run_plan(&mut sh, &plan(&[SetupStep::Time, SetupStep::Language]));
    assert_failed_with(&results[0].1, "Asia/Shanghai");
    assert_eq!(results[1].1, done("vi-VN"));
}

#[test]
fn a_lost_connection_fails_that_step_and_skips_the_rest() {
    let mut sh = FakeShell::default();
    sh.fail(AUTO_OFF);
    sh.fail(SERIALNO);
    let mut seen = Vec::new();
    let results = run(
        &mut sh,
        "SER",
        &plan(&[SetupStep::Time, SetupStep::Refresh, SetupStep::Language]),
        &FakeFetcher::default(),
        &mut |step, outcome| seen.push((step, outcome.clone())),
        &mut |_, _| {},
    )
    .steps;
    assert_failed_with(&results[0].1, "device gone");
    assert_eq!(results[1].1, StepOutcome::NotRun);
    assert_eq!(results[2].1, StepOutcome::NotRun);
    assert_eq!(seen, results);
    assert_eq!(sh.log.len(), 2);
}

// ----- debloat -----

fn scan_replies(sh: &mut FakeShell, files: &str, disabled: &str, all_system: &str) {
    sh.reply("pm list packages -f --user 0", files);
    sh.reply("pm list packages -s --user 0", "");
    sh.reply("pm list packages -d --user 0", disabled);
    sh.reply("pm list packages -s -u --user 0", all_system);
}

#[test]
fn debloat_removes_installed_bloat_only_and_keeps_data() {
    let mut sh = FakeShell::default();
    scan_replies(
        &mut sh,
        "package:/a=com.zui.game\npackage:/a=com.zui.video\npackage:/a=com.lenovo.lsf.device\n\
         package:/a=com.zui.launcher\npackage:/a=com.user.app\npackage:/a=com.zui.music",
        "package:com.zui.music",
        "package:com.zui.browser",
    );
    sh.reply("pm uninstall -k --user 0 com.zui.game", "Success");
    sh.reply("pm uninstall -k --user 0 com.zui.video", "Success");
    assert_eq!(one(&mut sh, &plan(&[SetupStep::Debloat])), done("2"));
    assert_eq!(
        commands(&sh)[4..],
        [
            "pm uninstall -k --user 0 com.zui.game",
            "pm uninstall -k --user 0 com.zui.video",
        ]
    );
}

#[test]
fn debloat_takes_only_what_was_listed_and_is_still_junk() {
    let mut sh = FakeShell::default();
    // The browser turned up after the list was read; the video app was listed
    // and has since been removed for the user.
    scan_replies(
        &mut sh,
        "package:/a=com.zui.game\npackage:/a=com.zui.browser",
        "",
        "package:com.zui.video",
    );
    sh.reply("pm uninstall -k --user 0 com.zui.game", "Success");
    let mut plan = plan(&[SetupStep::Debloat]);
    plan.junk = Some(["com.zui.game", "com.zui.video"].map(String::from).into());
    assert_eq!(one(&mut sh, &plan), done("1"));
    assert_eq!(
        commands(&sh)[4..],
        ["pm uninstall -k --user 0 com.zui.game"]
    );
}

#[test]
fn debloat_without_a_read_list_removes_nothing() {
    let mut sh = FakeShell::default();
    let mut plan = plan(&[SetupStep::Debloat]);
    plan.junk = None;
    assert_failed_with(&one(&mut sh, &plan), "setup_debloat_unread");
    assert!(commands(&sh).is_empty());
}

#[test]
fn debloat_leaves_the_users_games_alone() {
    let mut sh = FakeShell::default();
    scan_replies(
        &mut sh,
        "package:/a=com.tencent.ig\npackage:/a=com.tencent.igce\n\
         package:/a=com.supercell.clashofclans\npackage:/a=com.youku.phone",
        "",
        "",
    );
    sh.reply("pm uninstall -k --user 0 com.youku.phone", "Success");
    assert_eq!(one(&mut sh, &plan(&[SetupStep::Debloat])), done("1"));
    assert_eq!(
        commands(&sh)[4..],
        ["pm uninstall -k --user 0 com.youku.phone"]
    );
}

#[test]
fn only_what_scan_labels_is_junk() {
    let mut sh = FakeShell::default();
    scan_replies(
        &mut sh,
        "package:/a=com.tencent.ig\npackage:/a=com.youku.phone\npackage:/a=com.lenovo.lsf.device",
        "",
        "package:com.lenovo.lsf.device",
    );
    let junk: Vec<String> = scan(&mut sh)
        .unwrap()
        .into_iter()
        .filter(is_junk)
        .map(|p| p.name)
        .collect();
    assert_eq!(junk, ["com.youku.phone"]);
}

#[test]
fn debloat_reports_what_could_not_be_removed() {
    let mut sh = FakeShell::default();
    scan_replies(&mut sh, "package:/a=com.zui.game", "", "");
    sh.reply("pm uninstall -k --user 0 com.zui.game", "Failure [NOPE]");
    sh.reply("pm disable-user --user 0 com.zui.game", "SecurityException");
    let outcome = one(&mut sh, &plan(&[SetupStep::Debloat]));
    assert_failed_with(&outcome, "com.zui.game");
    assert_failed_with(&outcome, "Failure [NOPE]");
}

#[test]
fn a_silent_removal_failure_does_not_end_in_a_colon() {
    let mut sh = FakeShell::default();
    scan_replies(&mut sh, "package:/a=com.zui.game", "", "");
    sh.reply("pm uninstall -k --user 0 com.zui.game", "");
    sh.reply("pm disable-user --user 0 com.zui.game", "");
    let outcome = one(&mut sh, &plan(&[SetupStep::Debloat]));
    assert_failed_with(&outcome, "com.zui.game: setup_no_output");
}

#[test]
fn a_connection_lost_while_debloating_stops_the_run() {
    let mut sh = FakeShell::default();
    scan_replies(&mut sh, "package:/a=com.zui.game", "", "");
    sh.fail("pm uninstall -k --user 0 com.zui.game");
    sh.fail(SERIALNO);
    let results = run_plan(&mut sh, &plan(&[SetupStep::Debloat, SetupStep::Time]));
    assert_failed_with(&results[0].1, "device gone");
    assert_eq!(results[1].1, StepOutcome::NotRun);
}

#[test]
fn a_refused_debloat_command_does_not_stop_the_rest() {
    let mut sh = FakeShell::default();
    scan_replies(
        &mut sh,
        "package:/a=com.zui.game\npackage:/a=com.zui.video",
        "",
        "",
    );
    sh.fail("pm uninstall -k --user 0 com.zui.game");
    sh.reply("pm uninstall -k --user 0 com.zui.video", "Success");
    let got = report(&mut sh, &plan(&[SetupStep::Debloat]));
    assert_failed_with(&got.steps[0].1, "setup_debloat_failed");
    assert_failed_with(&got.steps[0].1, "com.zui.game");
    assert!(!got.connection_lost);
}

#[test]
fn a_tablet_swapped_while_debloating_is_sent_nothing_more() {
    let mut sh = FakeShell::default();
    scan_replies(
        &mut sh,
        "package:/a=com.zui.game\npackage:/a=com.zui.video",
        "",
        "",
    );
    sh.reply("pm uninstall -k --user 0 com.zui.game", "Success");
    sh.reply(SERIALNO, "OTHER");
    let got = report(&mut sh, &plan(&[SetupStep::Debloat, SetupStep::Time]));
    assert_failed_with(&got.steps[0].1, "setup_connection_lost");
    assert_eq!(got.steps[1].1, StepOutcome::NotRun);
    assert!(got.connection_lost);
    assert_eq!(sh.log.last(), Some(&Event::Shell(SERIALNO.into())));
}

#[test]
fn a_refusal_is_not_given_as_the_reason_for_a_later_loss() {
    const GAME: &str = "pm uninstall -k --user 0 com.zui.game";
    for more_to_do in [true, false] {
        let mut sh = FakeShell::default();
        let mut files = "package:/a=com.zui.game\npackage:/a=com.zui.music".to_string();
        if more_to_do {
            files.push_str("\npackage:/a=com.zui.video");
        }
        scan_replies(&mut sh, &files, "", "");
        sh.reply(GAME, "Failure [NOPE]");
        sh.reply("pm disable-user --user 0 com.zui.game", "SecurityException");
        sh.reply(SERIALNO, "SER");
        sh.reply("pm uninstall -k --user 0 com.zui.music", "Success");
        sh.reply(SERIALNO, "OTHER");
        let got = report(&mut sh, &plan(&[SetupStep::Debloat]));
        assert!(got.connection_lost);
        let StepOutcome::Failed(why) = &got.steps[0].1 else {
            panic!("{:?}", got.steps);
        };
        if more_to_do {
            assert!(why.contains("setup_connection_lost"), "{why}");
            assert!(why.contains("err_tools_tablet_gone"), "{why}");
            assert!(!why.contains("NOPE"), "{why}");
        } else {
            // Everything was sent, so the step only failed on what was refused.
            assert!(why.contains("setup_debloat_failed"), "{why}");
            assert!(why.contains("NOPE"), "{why}");
        }
    }
}

#[test]
fn an_empty_package_list_fails_debloat_and_the_run_goes_on() {
    let mut sh = FakeShell::default();
    scan_replies(&mut sh, "", "", "");
    time_replies(&mut sh, "Asia/Ho_Chi_Minh");
    let results = run_plan(&mut sh, &plan(&[SetupStep::Debloat, SetupStep::Time]));
    assert_failed_with(&results[0].1, "setup_debloat_scan");
    assert_failed_with(&results[0].1, "no packages");
    let StepOutcome::Failed(why) = &results[0].1 else {
        unreachable!();
    };
    assert!(!why.trim_end().ends_with(':'), "{why}");
    assert_eq!(results[1].1, done("Asia/Ho_Chi_Minh"));
}

#[test]
fn a_scan_that_fails_on_a_dead_shell_is_a_lost_connection() {
    let mut sh = FakeShell::default();
    sh.fail("pm list packages -f --user 0");
    sh.fail(SERIALNO);
    let results = run_plan(&mut sh, &plan(&[SetupStep::Debloat, SetupStep::Time]));
    assert_failed_with(&results[0].1, "setup_connection_lost");
    assert_eq!(results[1].1, StepOutcome::NotRun);
}

// ----- time -----

#[test]
fn time_sets_the_zone_and_the_24_hour_clock() {
    let mut sh = FakeShell::default();
    time_replies(&mut sh, "Asia/Ho_Chi_Minh");
    let outcome = one(&mut sh, &plan(&[SetupStep::Time]));
    assert_eq!(outcome, done("Asia/Ho_Chi_Minh"));
    assert_eq!(
        commands(&sh),
        [AUTO_OFF, AUTO_ZONE_OFF, SET_ZONE, GET_ZONE, CLOCK_24]
    );
}

#[test]
fn time_tries_the_root_fallback_last() {
    let mut sh = FakeShell::default();
    time_replies(&mut sh, "Asia/Shanghai");
    sh.reply(SUGGEST_ZONE, "");
    sh.reply(GET_ZONE, "Asia/Shanghai");
    sh.reply(SU_ZONE, "");
    sh.reply(GET_ZONE, "Asia/Ho_Chi_Minh");
    let outcome = one(&mut sh, &plan(&[SetupStep::Time]));
    assert_eq!(outcome, done("Asia/Ho_Chi_Minh"));
    assert_eq!(
        commands(&sh),
        [
            AUTO_OFF,
            AUTO_ZONE_OFF,
            SET_ZONE,
            GET_ZONE,
            SUGGEST_ZONE,
            GET_ZONE,
            SU_ZONE,
            GET_ZONE,
            CLOCK_24,
        ]
    );
}

// ----- refresh -----

const PUT_PEAK: &str = "settings put system peak_refresh_rate 165.0";
const PUT_ALL: &str = "settings put system key_all_rates 165.0";
const PUT_MIN: &str = "settings put system min_refresh_rate 165.0";
const DELETE_MIN: &str = "settings delete system min_refresh_rate";
const GET_PEAK: &str = "settings get system peak_refresh_rate";
const WAKE: &str = "input keyevent KEYCODE_WAKEUP";
const ACTIVE: &str = "dumpsys display | grep -m1 mActiveSfDisplayMode";

#[test]
fn refresh_writes_the_rate_keys_in_the_order_zui_keeps() {
    for (lock, minimum) in [(false, DELETE_MIN), (true, PUT_MIN)] {
        let mut sh = FakeShell::default();
        for cmd in [PUT_ALL, minimum, PUT_PEAK, WAKE] {
            sh.reply(cmd, "");
        }
        sh.reply(GET_PEAK, "165.0");
        sh.reply(ACTIVE, "mActiveSfDisplayMode={peakRefreshRate=165.0}");
        let mut plan = plan(&[SetupStep::Refresh]);
        plan.lock_refresh = lock;
        assert_eq!(one(&mut sh, &plan), done("165 Hz"));
        assert_eq!(sh.log.pop(), Some(Event::Shell(SERIALNO.into())));
        let shell = |cmd: &str| Event::Shell(cmd.into());
        assert_eq!(
            sh.log,
            [
                shell(PUT_ALL),
                shell(minimum),
                Event::Pause(Duration::from_secs(1)),
                shell(PUT_PEAK),
                shell(WAKE),
                Event::Pause(Duration::from_secs(2)),
                shell(GET_PEAK),
                shell(ACTIVE),
            ]
        );
    }
}

/// A 120 Hz run on a tablet whose ZUI resets the peak rate.
fn refresh_on_zui(delay: u32, again: bool) -> (StepOutcome, FakeShell) {
    let mut sh = FakeShell {
        zui: Some(ZuiRates::new(delay, again)),
        ..FakeShell::default()
    };
    sh.reply(DELETE_MIN, "");
    sh.reply(WAKE, "");
    sh.reply(ACTIVE, "peakRefreshRate=120.0,");
    let mut plan = plan(&[SetupStep::Refresh]);
    plan.refresh_hz = 120;
    (one(&mut sh, &plan), sh)
}

fn peak_writes(sh: &FakeShell) -> usize {
    commands(sh)
        .iter()
        .filter(|cmd| cmd.starts_with("settings put system peak_refresh_rate "))
        .count()
}

#[test]
fn a_rate_below_the_highest_survives_the_zui_reset() {
    // The reset lands before the peak write, or only after it.
    for (delay, writes) in [(1, 1), (2, 2)] {
        let (outcome, sh) = refresh_on_zui(delay, false);
        assert_eq!(outcome, done("120 Hz"), "{delay}");
        assert_eq!(sh.zui.as_ref().unwrap().peak, "120.0", "{delay}");
        assert_eq!(peak_writes(&sh), writes, "{delay}");
    }
}

#[test]
fn a_reset_that_persists_fails_after_one_more_write() {
    let (outcome, sh) = refresh_on_zui(1, true);
    assert_failed_with(&outcome, "165.0");
    assert_eq!(peak_writes(&sh), 2);
}

#[test]
fn refresh_shows_a_different_running_rate() {
    let mut sh = FakeShell::default();
    for cmd in [PUT_ALL, DELETE_MIN, PUT_PEAK, WAKE] {
        sh.reply(cmd, "");
    }
    sh.reply(GET_PEAK, "165.0");
    sh.reply(ACTIVE, "peakRefreshRate=120.00001,");
    let outcome = one(&mut sh, &plan(&[SetupStep::Refresh]));
    assert_eq!(outcome, done("165 Hz (120 Hz)"));
}

#[test]
fn supported_rates_reads_the_display_modes() {
    let mut sh = FakeShell::default();
    sh.reply(
        "dumpsys display",
        "{id=1, fps=59.999996, x}\n{id=2, fps=165.0}\n{id=3, fps=30.0}\nfps=,",
    );
    assert_eq!(supported_rates(&mut sh), [165, 60]);
}

#[test]
fn supported_rates_offers_everything_when_nothing_can_be_read() {
    let mut sh = FakeShell::default();
    sh.reply("dumpsys display", "Permission Denial");
    sh.fail("dumpsys display");
    for _ in 0..2 {
        assert_eq!(supported_rates(&mut sh), [165, 144, 120, 90, 60]);
    }
}

// ----- language -----

const SU_LOCALE: &str = "su -c 'setprop persist.sys.locale vi-VN'";
const GET_PERSIST: &str = "getprop persist.sys.locale";

#[test]
fn locale_tags_are_validated() {
    for good in ["vi-VNzhzhzh", "en-US", "zh_CN", "vi-VN,en-US"] {
        assert!(is_locale_tag(good), "{good}");
    }
    for bad in ["", "vi;reboot", "vi VN", "vi$(id)", "tiếng", "vi\n"] {
        assert!(!is_locale_tag(bad), "{bad:?}");
    }
}

#[test]
fn a_bad_locale_sends_no_command() {
    let mut sh = FakeShell::default();
    let mut plan = plan(&[SetupStep::Language]);
    plan.locale = "vi;reboot".into();
    assert_failed_with(&one(&mut sh, &plan), "vi;reboot");
    assert!(commands(&sh).is_empty());
}

#[test]
fn language_waits_for_the_settings_then_reboots() {
    let mut sh = FakeShell::default();
    language_replies(&mut sh);
    assert_eq!(one(&mut sh, &plan(&[SetupStep::Language])), done("vi-VN"));
    assert_eq!(
        sh.log,
        [
            Event::Shell(PUT_LOCALE.into()),
            Event::Shell(GET_LOCALE.into()),
            Event::Pause(Duration::from_secs(3)),
            Event::Shell(SERIALNO.into()),
            Event::Shell(REBOOT.into()),
        ]
    );
}

#[test]
fn a_reboot_that_drops_the_connection_is_a_success() {
    let mut sh = FakeShell::default();
    sh.reply(PUT_LOCALE, "");
    sh.reply(GET_LOCALE, "vi-VN");
    sh.fail(REBOOT);
    assert_eq!(one(&mut sh, &plan(&[SetupStep::Language])), done("vi-VN"));
}

#[test]
fn a_wrong_locale_read_back_does_not_reboot() {
    let mut sh = FakeShell::default();
    sh.reply(PUT_LOCALE, "");
    sh.reply(GET_LOCALE, "zh-CN");
    assert_failed_with(&one(&mut sh, &plan(&[SetupStep::Language])), "zh-CN");
    assert_eq!(commands(&sh), [PUT_LOCALE, GET_LOCALE]);
}

#[test]
fn the_persistent_locale_takes_the_first_tag_and_its_failure_is_a_note() {
    for (read_back, noted) in [("vi-VN", false), ("", true)] {
        let mut sh = FakeShell::default();
        let put = "settings put system system_locales vi-VN,en-US";
        sh.reply(put, "");
        sh.reply(GET_LOCALE, "vi-VN,en-US");
        sh.reply(SU_LOCALE, "su: not found");
        sh.reply(GET_PERSIST, read_back);
        sh.reply(REBOOT, "");
        let mut plan = plan(&[SetupStep::Language]);
        plan.locale = "vi-VN,en-US".into();
        plan.persist_locale = true;
        let StepOutcome::Done(detail) = one(&mut sh, &plan) else {
            panic!("not done");
        };
        assert_eq!(detail.contains("su: not found"), noted, "{detail}");
        assert_eq!(commands(&sh).last(), Some(&REBOOT));
    }
}

// ----- Google Play -----

const PLAY_PATH: &str = "pm path com.android.vending";
const STUB: &str = "package:/product/priv-app/Phonesky/Phonesky.apk";
const REAL: &str = "package:/data/app/~~a==/com.android.vending-b==/base.apk";
const PLAY_VERSION: &str = "dumpsys package com.android.vending | grep -m1 versionName";
const APPS_SCREEN: &str = "am start -n 'com.android.settings/.Settings$AppDashboardActivity'";
const GOOGLE: [&str; 7] = [
    "com.google.android.gsf",
    "com.google.android.gms",
    "com.android.vending",
    "com.google.android.ext.shared",
    "com.google.android.configupdater",
    "com.google.android.onetimeinitializer",
    "com.google.android.partnersetup",
];

/// Every Google package present and enabled.
fn enabled_replies(sh: &mut FakeShell) {
    for package in GOOGLE {
        sh.reply(&format!("pm path {package}"), STUB);
        sh.reply(
            &format!("pm enable --user 0 {package}"),
            &format!("Package {package} new state: enabled"),
        );
    }
}

fn opened_replies(sh: &mut FakeShell) {
    sh.reply(PLAY_VERSION, "    versionName=48.1 [0] [PR] 1");
    sh.reply(APPS_SCREEN, "");
}

fn play_plan(downloads: &Path) -> SetupPlan {
    let mut plan = plan(&[SetupStep::Play]);
    plan.downloads = downloads.into();
    plan
}

/// The session for the fetcher's one-byte APK, up to `commit`.
fn install_replies(sh: &mut FakeShell, commit: &str) {
    session_replies(sh, "-r ", commit);
}

/// The same for the Play step, which names the package it expects.
fn play_replies(sh: &mut FakeShell, commit: &str) {
    session_replies(sh, "-r --pkg com.android.vending ", commit);
}

/// The same for a downloaded Laban Key.
fn laban_replies(sh: &mut FakeShell, commit: &str) {
    session_replies(sh, "-r --pkg com.vng.inputmethod.labankey ", commit);
}

fn session_replies(sh: &mut FakeShell, options: &str, commit: &str) {
    let remote = format!("/data/local/tmp/cambox-{}-0.apk", std::process::id());
    sh.reply(
        &format!("pm install-create {options}--user 0 -S 1"),
        "Success: created install session [7]",
    );
    sh.reply(
        &format!("pm install-write -S 1 7 0.apk {remote}"),
        "Success",
    );
    sh.reply("pm install-commit 7", commit);
    sh.reply(&format!("rm -f {remote}"), "");
}

#[test]
fn a_real_play_is_not_downloaded_again() {
    let mut sh = FakeShell::default();
    enabled_replies(&mut sh);
    sh.reply(PLAY_PATH, REAL);
    opened_replies(&mut sh);
    let fetcher = FakeFetcher::default();
    let results = report_with(&mut sh, &plan(&[SetupStep::Play]), &fetcher).steps;
    assert_eq!(results[0].1, done("48.1"));
    assert_eq!(fetcher.calls.get(), 0);
    assert_eq!(commands(&sh).last(), Some(&APPS_SCREEN));
}

#[test]
fn a_stub_play_is_replaced_by_a_download() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = FakeShell::default();
    enabled_replies(&mut sh);
    sh.reply(PLAY_PATH, STUB);
    play_replies(&mut sh, "Success");
    sh.reply(PLAY_PATH, REAL);
    opened_replies(&mut sh);
    assert_eq!(one(&mut sh, &play_plan(dir.path())), done("48.1"));
}

fn offline() -> FakeFetcher {
    FakeFetcher {
        error: Some("GET x: offline"),
        ..FakeFetcher::default()
    }
}

/// A bundle with an OBB beside its APK.
struct BundleFetcher;

impl ApkFetcher for BundleFetcher {
    fn fetch(&self, package: &str, dir: &Path) -> Result<PathBuf, String> {
        let path = dir.join(format!("{package}.xapk"));
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let obb = format!("Android/obb/{package}/main.1.{package}.obb");
        for name in ["base.apk", obb.as_str()] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, b"x").unwrap();
        }
        zip.finish().unwrap();
        Ok(path)
    }
}

#[test]
fn the_play_step_sends_no_obb() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = FakeShell::default();
    enabled_replies(&mut sh);
    sh.reply(PLAY_PATH, STUB);
    play_replies(&mut sh, "Success");
    sh.reply(PLAY_PATH, REAL);
    opened_replies(&mut sh);
    // An OBB push would ask for its folder first, which has no reply here.
    let got = report_with(&mut sh, &play_plan(dir.path()), &BundleFetcher);
    assert_eq!(got.steps[0].1, done("48.1"));
    let pushed = sh
        .log
        .iter()
        .filter(|event| matches!(event, Event::Push(..)))
        .count();
    assert_eq!(pushed, 1, "only the APK");
}

#[test]
fn a_rejected_play_is_deleted_and_the_device_text_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = FakeShell::default();
    enabled_replies(&mut sh);
    sh.reply(PLAY_PATH, STUB);
    play_replies(&mut sh, "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE]");
    let outcome = one(&mut sh, &play_plan(dir.path()));
    assert_failed_with(&outcome, "INSTALL_FAILED_UPDATE_INCOMPATIBLE");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_play_still_outside_data_app_is_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = FakeShell::default();
    enabled_replies(&mut sh);
    sh.reply(PLAY_PATH, STUB);
    play_replies(&mut sh, "Success");
    sh.reply(PLAY_PATH, STUB);
    sh.reply(PLAY_PATH, STUB);
    assert_failed_with(&one(&mut sh, &play_plan(dir.path())), "priv-app");
}

#[test]
fn a_failed_download_is_reported() {
    let mut sh = FakeShell::default();
    enabled_replies(&mut sh);
    sh.reply(PLAY_PATH, STUB);
    let results = report_with(&mut sh, &plan(&[SetupStep::Play]), &offline()).steps;
    assert_failed_with(&results[0].1, "offline");
}

#[test]
fn a_core_package_that_cannot_be_enabled_is_a_failure() {
    let mut sh = FakeShell::default();
    let gsf = GOOGLE[0];
    // Missing even after install-existing.
    sh.reply(&format!("pm path {gsf}"), "");
    sh.reply(&format!("cmd package install-existing --user 0 {gsf}"), "");
    sh.reply(&format!("pm path {gsf}"), "");
    // Refused to the shell user, allowed to root.
    let gms = GOOGLE[1];
    sh.reply(&format!("pm path {gms}"), STUB);
    sh.reply(&format!("pm enable --user 0 {gms}"), "SecurityException");
    sh.reply(
        &format!("su -c 'pm enable --user 0 {gms}'"),
        "Package x new state: enabled",
    );
    for package in &GOOGLE[2..] {
        sh.reply(&format!("pm path {package}"), STUB);
        sh.reply(
            &format!("pm enable --user 0 {package}"),
            "new state: enabled",
        );
    }
    let outcome = one(&mut sh, &plan(&[SetupStep::Play]));
    assert_failed_with(&outcome, gsf);
    assert!(!format!("{outcome:?}").contains(gms));
}

// ----- Laban Key -----

const LABAN_PATH: &str = "pm path com.vng.inputmethod.labankey";
const LABAN_PAGE: &str = "am start -a android.intent.action.VIEW -p com.android.vending \
                          -d 'market://details?id=com.vng.inputmethod.labankey'";
const IME: &str = "com.vng.inputmethod.labankey/.LatinIME";
const IME_LIST: &str = "ime list -a -s";
const DEFAULT_IME: &str = "settings get secure default_input_method";

fn keyboard_replies(sh: &mut FakeShell, current: &str) {
    sh.reply(IME_LIST, &format!("com.zui.ime/.Ime\r\n{IME}\r"));
    sh.reply(&format!("ime enable {IME}"), "");
    sh.reply(&format!("ime set {IME}"), "");
    sh.reply(DEFAULT_IME, current);
}

#[test]
fn laban_from_the_kit_is_installed_and_made_default() {
    let dir = tempfile::tempdir().unwrap();
    let apk = dir.path().join("base.apk");
    fs::write(&apk, "x").unwrap();
    let mut plan = plan(&[SetupStep::Laban]);
    plan.laban_kit = Some(ApkSet {
        apks: vec![apk],
        obbs: Vec::new(),
    });
    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    install_replies(&mut sh, "Success");
    sh.reply(LABAN_PATH, "package:/data/app/x/base.apk");
    keyboard_replies(&mut sh, IME);
    assert_eq!(one(&mut sh, &plan), done(IME));
}

#[test]
fn a_rejected_laban_kit_is_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    let apk = dir.path().join("base.apk");
    fs::write(&apk, "x").unwrap();
    let mut plan = plan(&[SetupStep::Laban]);
    plan.laban_kit = Some(ApkSet {
        apks: vec![apk],
        obbs: Vec::new(),
    });
    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    install_replies(&mut sh, "Failure [INSTALL_FAILED_NO_MATCHING_ABIS]");
    assert_failed_with(&one(&mut sh, &plan), "INSTALL_FAILED_NO_MATCHING_ABIS");
}

#[test]
fn laban_without_a_usable_keyboard_id_sets_nothing() {
    for list in [
        "com.zui.ime/.Ime",
        "com.vng.inputmethod.labankey/.A$B",
        "com.vng.inputmethod.labankey/.A;reboot",
        "com.vng.inputmethod.labankey/.A B",
    ] {
        let mut sh = FakeShell::default();
        sh.reply(LABAN_PATH, "package:/data/app/x/base.apk");
        sh.reply(IME_LIST, list);
        assert_failed_with(&one(&mut sh, &plan(&[SetupStep::Laban])), list);
        assert_eq!(commands(&sh), [LABAN_PATH, IME_LIST]);
    }
}

/// The Laban step with no kit and no download.
fn laban_offline(sh: &mut FakeShell) -> StepOutcome {
    let plan = plan(&[SetupStep::Laban]);
    report_with(sh, &plan, &offline()).steps.remove(0).1
}

fn laban_plan(downloads: &Path) -> SetupPlan {
    let mut plan = plan(&[SetupStep::Laban]);
    plan.downloads = downloads.into();
    plan
}

#[test]
fn laban_without_a_kit_is_downloaded_and_made_default() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    laban_replies(&mut sh, "Success");
    sh.reply(LABAN_PATH, "package:/data/app/x/base.apk");
    keyboard_replies(&mut sh, IME);
    let fetcher = FakeFetcher::default();
    let got = report_with(&mut sh, &laban_plan(dir.path()), &fetcher);
    assert_eq!(got.steps[0].1, done(IME));
    assert_eq!(fetcher.calls.get(), 1);
    assert!(!commands(&sh).contains(&LABAN_PAGE));
}

#[test]
fn an_installed_laban_or_a_kit_downloads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let fetcher = FakeFetcher::default();

    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "package:/data/app/x/base.apk");
    keyboard_replies(&mut sh, IME);
    let got = report_with(&mut sh, &laban_plan(dir.path()), &fetcher);
    assert_eq!(got.steps[0].1, done(IME));

    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    install_replies(&mut sh, "Success");
    sh.reply(LABAN_PATH, "package:/data/app/x/base.apk");
    keyboard_replies(&mut sh, IME);
    let plan = laban_kit_plan(dir.path(), &[SetupStep::Laban]);
    let got = report_with(&mut sh, &plan, &fetcher);
    assert_eq!(got.steps[0].1, done(IME));

    assert_eq!(fetcher.calls.get(), 0);
}

#[test]
fn a_rejected_laban_download_is_deleted_and_the_device_text_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    laban_replies(&mut sh, "Failure [INSTALL_FAILED_NO_MATCHING_ABIS]");
    let outcome = one(&mut sh, &laban_plan(dir.path()));
    assert_failed_with(&outcome, "INSTALL_FAILED_NO_MATCHING_ABIS");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn laban_that_cannot_be_downloaded_waits_for_the_play_install() {
    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    sh.reply(PLAY_PATH, REAL);
    sh.reply(LABAN_PAGE, "");
    sh.reply(LABAN_PATH, "");
    sh.reply(LABAN_PATH, "package:/data/app/x/base.apk");
    keyboard_replies(&mut sh, "com.zui.ime/.Ime");
    let outcome = laban_offline(&mut sh);
    assert_failed_with(&outcome, "com.zui.ime/.Ime");
    let pauses = sh
        .log
        .iter()
        .filter(|e| **e == Event::Pause(Duration::from_secs(3)))
        .count();
    assert_eq!(pauses, 2);
}

#[test]
fn laban_gives_up_after_five_minutes() {
    let mut sh = FakeShell::default();
    sh.reply(PLAY_PATH, REAL);
    sh.reply(LABAN_PAGE, "");
    for _ in 0..101 {
        sh.reply(LABAN_PATH, "");
    }
    let outcome = laban_offline(&mut sh);
    assert!(matches!(outcome, StepOutcome::Failed(_)), "{outcome:?}");
    let waited: Duration = sh
        .log
        .iter()
        .filter_map(|e| match e {
            Event::Pause(d) => Some(*d),
            _ => None,
        })
        .sum();
    assert_eq!(waited, Duration::from_secs(300));
}

#[test]
fn a_lost_connection_ends_the_laban_wait() {
    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    sh.reply(PLAY_PATH, REAL);
    sh.reply(LABAN_PAGE, "");
    sh.fail(LABAN_PATH);
    sh.fail(SERIALNO);
    let plan = plan(&[SetupStep::Laban, SetupStep::Language]);
    let results = report_with(&mut sh, &plan, &offline()).steps;
    assert_failed_with(&results[0].1, "device gone");
    assert_eq!(results[1].1, StepOutcome::NotRun);
}

#[test]
fn laban_needs_the_real_play_when_it_cannot_be_downloaded() {
    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    sh.reply(PLAY_PATH, STUB);
    let outcome = laban_offline(&mut sh);
    assert_failed_with(&outcome, "offline");
    assert_eq!(commands(&sh), [LABAN_PATH, PLAY_PATH]);
}

// ----- staying on the same tablet -----

fn laban_kit_plan(dir: &Path, steps: &[SetupStep]) -> SetupPlan {
    let apk = dir.join("base.apk");
    fs::write(&apk, "x").unwrap();
    let mut plan = plan(steps);
    plan.laban_kit = Some(ApkSet {
        apks: vec![apk],
        obbs: Vec::new(),
    });
    plan
}

fn apk_remote() -> String {
    format!("/data/local/tmp/cambox-{}-0.apk", std::process::id())
}

#[test]
fn a_failed_push_fails_its_step_and_the_next_one_runs() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    install_replies(&mut sh, "Success");
    sh.fail_push(&apk_remote());
    sh.reply("pm install-abandon 7", "Success");
    language_replies(&mut sh);
    let got = report(
        &mut sh,
        &laban_kit_plan(dir.path(), &[SetupStep::Laban, SetupStep::Language]),
    );
    assert_failed_with(&got.steps[0].1, "push failed");
    assert!(
        !format!("{got:?}").contains("setup_connection_lost"),
        "{got:?}"
    );
    assert_eq!(got.steps[1].1, done("vi-VN"));
    assert!(!got.connection_lost);
}

#[test]
fn a_refused_command_on_a_live_tablet_fails_only_its_step() {
    let mut sh = FakeShell::default();
    sh.fail(AUTO_OFF);
    language_replies(&mut sh);
    let got = report(&mut sh, &plan(&[SetupStep::Time, SetupStep::Language]));
    assert_failed_with(&got.steps[0].1, "device gone");
    assert_eq!(got.steps[1].1, done("vi-VN"));
    assert!(!got.connection_lost);
}

#[test]
fn a_drop_in_the_middle_of_a_step_stops_the_run() {
    let mut sh = FakeShell::default();
    sh.fail(AUTO_OFF);
    sh.fail(SERIALNO);
    let got = report(&mut sh, &plan(&[SetupStep::Time, SetupStep::Language]));
    assert_failed_with(&got.steps[0].1, "setup_connection_lost");
    assert_eq!(got.steps[1].1, StepOutcome::NotRun);
    assert!(got.connection_lost);
    assert_eq!(sh.log, [AUTO_OFF, SERIALNO].map(|c| Event::Shell(c.into())));
}

#[test]
fn a_drop_after_a_finished_step_keeps_it_done() {
    // Also on the last step, with nothing left to skip.
    for steps in [
        &[SetupStep::Time][..],
        &[SetupStep::Time, SetupStep::Language],
    ] {
        let mut sh = FakeShell::default();
        time_replies(&mut sh, "Asia/Ho_Chi_Minh");
        sh.fail(SERIALNO);
        let got = report(&mut sh, &plan(steps));
        assert_eq!(got.steps[0].1, done("Asia/Ho_Chi_Minh"));
        assert!(got.steps[1..].iter().all(|s| s.1 == StepOutcome::NotRun));
        assert!(got.connection_lost);
        assert_eq!(sh.log.last(), Some(&Event::Shell(SERIALNO.into())));
    }
}

#[test]
fn a_replacement_tablet_is_sent_nothing() {
    let dir = tempfile::tempdir().unwrap();

    // Between two steps.
    let mut sh = FakeShell::default();
    time_replies(&mut sh, "Asia/Ho_Chi_Minh");
    sh.reply(SERIALNO, "OTHER");
    let got = report(&mut sh, &plan(&[SetupStep::Time, SetupStep::Language]));
    assert_eq!(got.steps[1].1, StepOutcome::NotRun);
    assert!(got.connection_lost);
    assert_eq!(sh.log.last(), Some(&Event::Shell(SERIALNO.into())));

    // In an install: not even its cleanup follows.
    let mut sh = FakeShell::default();
    sh.reply(LABAN_PATH, "");
    install_replies(&mut sh, "Success");
    sh.fail_push(&apk_remote());
    sh.reply(SERIALNO, "OTHER");
    let got = report(&mut sh, &laban_kit_plan(dir.path(), &[SetupStep::Laban]));
    assert_failed_with(&got.steps[0].1, "setup_connection_lost");
    assert_failed_with(&got.steps[0].1, "push failed");
    assert!(got.connection_lost);
    assert_eq!(sh.log.last(), Some(&Event::Shell(SERIALNO.into())));
    assert_eq!(sh.log.len(), 4);

    // After a failed scan.
    let mut sh = FakeShell::default();
    sh.fail("pm list packages -f --user 0");
    sh.reply(SERIALNO, "OTHER");
    let got = report(&mut sh, &plan(&[SetupStep::Debloat, SetupStep::Time]));
    assert!(got.connection_lost);
    assert_eq!(sh.log.len(), 2);
}

#[test]
fn an_unreadable_serial_is_judged_by_the_one_the_connection_holds() {
    for (held, lost) in [(Some("SER"), false), (Some("OTHER"), true), (None, true)] {
        let mut sh = FakeShell {
            serial: held.map(Into::into),
            ..FakeShell::default()
        };
        time_replies(&mut sh, "Asia/Ho_Chi_Minh");
        sh.reply(SERIALNO, "");
        let got = report(&mut sh, &plan(&[SetupStep::Time]));
        assert_eq!(got.connection_lost, lost, "{held:?}");
    }
}

#[test]
fn a_drop_before_the_restart_is_not_reported_as_done() {
    let mut sh = FakeShell::default();
    sh.reply(PUT_LOCALE, "");
    sh.reply(GET_LOCALE, "vi-VN");
    sh.fail(SERIALNO);
    let got = report(&mut sh, &plan(&[SetupStep::Language]));
    assert_failed_with(&got.steps[0].1, "setup_connection_lost");
    assert_failed_with(&got.steps[0].1, "setup_locale_not_restarted vi-VN");
    assert!(got.connection_lost);
    assert!(!commands(&sh).contains(&REBOOT));
}

#[test]
fn the_language_restart_is_neither_a_loss_nor_a_failure() {
    for reboot_drops in [false, true] {
        let mut sh = FakeShell::default();
        sh.reply(PUT_LOCALE, "");
        sh.reply(GET_LOCALE, "vi-VN");
        if reboot_drops {
            sh.fail(REBOOT);
        } else {
            sh.reply(REBOOT, "");
        }
        // Asked before the restart; asking the restarting tablet would fail.
        sh.reply(SERIALNO, "SER");
        sh.fail(SERIALNO);
        let got = report(&mut sh, &plan(&[SetupStep::Language]));
        assert_eq!(got.steps[0].1, done("vi-VN"));
        assert!(!got.connection_lost);
        assert_eq!(sh.log.last(), Some(&Event::Shell(REBOOT.into())));
    }
}

#[test]
fn each_debloated_package_is_passed_on_as_it_is_decided() {
    let mut sh = FakeShell::default();
    scan_replies(&mut sh, "package:/a=com.zui.game", "", "");
    sh.reply("pm uninstall -k --user 0 com.zui.game", "Success");
    // After the package, and after the step.
    sh.reply(SERIALNO, "SER");
    sh.reply(SERIALNO, "SER");
    let mut seen = Vec::new();
    run(
        &mut sh,
        "SER",
        &plan(&[SetupStep::Debloat]),
        &FakeFetcher::default(),
        &mut |_, _| {},
        &mut |name, outcome| seen.push((name.to_string(), outcome.clone())),
    );
    assert_eq!(
        seen,
        [("com.zui.game".to_string(), PackageOutcome::Removed)]
    );
}
