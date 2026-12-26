//! Scan the tablet's packages and remove, disable or restore them for user 0.
//! `adb_client` returns no exit code, so every step is judged by its output or
//! by listing the package again.

use std::collections::{HashMap, HashSet};

use crate::adb::AdbError;
use crate::tools::package_rules::{bloat_label, is_protected};
use crate::tools::{DeviceShell, SameTablet, is_package_name};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageState {
    Installed,
    Disabled,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageEntry {
    pub name: String,
    pub state: PackageState,
    pub system: bool,
    pub protected: bool,
    pub bloat: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageAction {
    Remove { keep_data: bool },
    Disable,
    Restore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageOutcome {
    Removed,
    Disabled,
    Restored,
    Failed(String),
    NotRun,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub items: Vec<(String, PackageOutcome)>,
    pub connection_lost: bool,
}

/// The names in `pm list packages` output. With `-f` a line is
/// `package:<apk path>=<name>`, and the path itself may contain `=`.
fn package_names(output: &str) -> impl Iterator<Item = &str> {
    output
        .lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .map(|rest| rest.rsplit_once('=').map_or(rest, |(_, name)| name))
}

/// Every package on the tablet, including system ones removed for user 0,
/// ordered: bloat, removed or disabled, user, system, protected.
pub fn scan(sh: &mut dyn DeviceShell) -> Result<Vec<PackageEntry>, AdbError> {
    let files = sh.shell("pm list packages -f --user 0")?;
    let system = sh.shell("pm list packages -s --user 0")?;
    let disabled = sh.shell("pm list packages -d --user 0")?;
    let all_system = sh.shell("pm list packages -s -u --user 0")?;

    let installed: HashSet<&str> = package_names(&files).collect();
    if installed.is_empty() {
        let why = "pm list packages returned no packages";
        return Err(AdbError::CommandFailed(match files.trim() {
            "" => why.to_string(),
            output => format!("{why}: {output}"),
        }));
    }
    let disabled: HashSet<&str> = package_names(&disabled).collect();

    // Name to "is a system package".
    let mut packages: HashMap<&str, bool> = installed.iter().map(|&name| (name, false)).collect();
    for name in package_names(&system).chain(package_names(&all_system)) {
        packages.insert(name, true);
    }

    let mut entries: Vec<PackageEntry> = packages
        .into_iter()
        .map(|(name, system)| PackageEntry {
            name: name.to_string(),
            state: if !installed.contains(name) {
                PackageState::Removed
            } else if disabled.contains(name) {
                PackageState::Disabled
            } else {
                PackageState::Installed
            },
            system,
            protected: is_protected(name),
            bloat: bloat_label(name, system),
        })
        .collect();
    entries.sort_by(|a, b| (group(a), &a.name).cmp(&(group(b), &b.name)));
    Ok(entries)
}

/// [`scan`] again after a run, for the tablet with `serial` only. `None` when
/// that tablet no longer answers, so another one's list is never shown.
pub fn rescan(
    sh: &mut dyn DeviceShell,
    serial: &str,
) -> Option<Result<Vec<PackageEntry>, AdbError>> {
    let mut sh = SameTablet::new(sh, serial);
    if !sh.answers() {
        return None;
    }
    let listed = scan(&mut sh);
    sh.answers().then_some(listed)
}

fn group(entry: &PackageEntry) -> u8 {
    if entry.protected {
        4
    } else if entry.bloat.is_some() {
        0
    } else if entry.state != PackageState::Installed {
        1
    } else if !entry.system {
        2
    } else {
        3
    }
}

/// Run `action` on each package in turn. After each one the tablet with
/// `serial` must still answer; once it does not, nothing more is sent and the
/// rest are `NotRun`. `on_item` sees every outcome as it is decided.
pub fn apply(
    sh: &mut dyn DeviceShell,
    serial: &str,
    pkgs: &[String],
    action: PackageAction,
    on_item: &mut dyn FnMut(&str, &PackageOutcome),
) -> ApplyReport {
    apply_checked(&mut SameTablet::new(sh, serial), pkgs, action, on_item)
}

/// [`apply`] inside a run that already holds its tablet.
pub(crate) fn apply_checked(
    sh: &mut SameTablet<'_>,
    pkgs: &[String],
    action: PackageAction,
    on_item: &mut dyn FnMut(&str, &PackageOutcome),
) -> ApplyReport {
    let mut report = ApplyReport {
        items: Vec::with_capacity(pkgs.len()),
        connection_lost: false,
    };
    for pkg in pkgs {
        let outcome = if sh.lost() {
            PackageOutcome::NotRun
        } else if !is_package_name(pkg) {
            PackageOutcome::Failed("invalid package name".into())
        } else if is_protected(pkg) {
            PackageOutcome::Failed("protected package".into())
        } else {
            let result = match action {
                PackageAction::Remove { keep_data } => remove(sh, pkg, keep_data),
                PackageAction::Disable => disable(sh, pkg),
                PackageAction::Restore => restore(sh, pkg),
            };
            sh.answers();
            result.unwrap_or_else(|e| PackageOutcome::Failed(e.to_string()))
        };
        on_item(pkg, &outcome);
        report.items.push((pkg.clone(), outcome));
    }
    report.connection_lost = sh.lost();
    report
}

fn remove(
    sh: &mut dyn DeviceShell,
    pkg: &str,
    keep_data: bool,
) -> Result<PackageOutcome, AdbError> {
    let keep = if keep_data { "-k " } else { "" };
    let uninstall = sh.shell(&format!("pm uninstall {keep}--user 0 {pkg}"))?;
    if uninstall.trim() == "Success" {
        return Ok(PackageOutcome::Removed);
    }
    Ok(match disable(sh, pkg)? {
        // Only what pm said; left empty when it said nothing, for the caller
        // to word.
        PackageOutcome::Failed(disable) => PackageOutcome::Failed(
            [("uninstall", uninstall), ("disable", disable)]
                .iter()
                .filter(|(_, output)| !output.trim().is_empty())
                .map(|(command, output)| format!("{command}: {}", output.trim()))
                .collect::<Vec<_>>()
                .join("; "),
        ),
        disabled => disabled,
    })
}

fn disable(sh: &mut dyn DeviceShell, pkg: &str) -> Result<PackageOutcome, AdbError> {
    let output = sh.shell(&format!("pm disable-user --user 0 {pkg}"))?;
    let wanted = format!("Package {pkg} new state: disabled-user");
    Ok(if output.lines().any(|line| line.trim() == wanted) {
        PackageOutcome::Disabled
    } else {
        PackageOutcome::Failed(output)
    })
}

fn restore(sh: &mut dyn DeviceShell, pkg: &str) -> Result<PackageOutcome, AdbError> {
    // The `pm list` filter is a substring match, so only an exact name counts.
    let is_listed = |output: &str| package_names(output).any(|name| name == pkg);
    let list = format!("pm list packages --user 0 {pkg}");

    let mut outputs = Vec::new();
    if !is_listed(&sh.shell(&list)?) {
        outputs.push(sh.shell(&format!("cmd package install-existing --user 0 {pkg}"))?);
    }
    outputs.push(sh.shell(&format!("pm enable --user 0 {pkg}"))?);

    let listed = is_listed(&sh.shell(&list)?);
    let disabled = is_listed(&sh.shell(&format!("pm list packages -d --user 0 {pkg}"))?);
    Ok(if listed && !disabled {
        PackageOutcome::Restored
    } else {
        PackageOutcome::Failed(outputs.join("; "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Event, FakeShell};

    const LIST_FILES: &str = "pm list packages -f --user 0";
    const LIST_SYSTEM: &str = "pm list packages -s --user 0";
    const LIST_DISABLED: &str = "pm list packages -d --user 0";
    const LIST_ALL_SYSTEM: &str = "pm list packages -s -u --user 0";

    fn scan_shell(files: &str, system: &str, disabled: &str, all_system: &str) -> FakeShell {
        let mut sh = FakeShell::default();
        sh.reply(LIST_FILES, files);
        sh.reply(LIST_SYSTEM, system);
        sh.reply(LIST_DISABLED, disabled);
        sh.reply(LIST_ALL_SYSTEM, all_system);
        sh
    }

    const SERIALNO: &str = "getprop ro.serialno";

    /// Everything sent but the check after each package, which the tests about
    /// it assert through `log`.
    fn commands(sh: &FakeShell) -> Vec<&str> {
        sh.log
            .iter()
            .filter_map(|event| match event {
                Event::Shell(cmd) => (cmd != SERIALNO).then_some(cmd.as_str()),
                other => panic!("unexpected event {other:?}"),
            })
            .collect()
    }

    fn run(
        sh: &mut FakeShell,
        pkgs: &[&str],
        action: PackageAction,
    ) -> (ApplyReport, Vec<(String, PackageOutcome)>) {
        let pkgs: Vec<String> = pkgs.iter().map(|p| p.to_string()).collect();
        // The replies a test queued for the serial are used first; after them
        // the tablet "SER" keeps answering.
        for _ in &pkgs {
            sh.reply(SERIALNO, "SER");
        }
        let mut seen = Vec::new();
        let report = apply(sh, "SER", &pkgs, action, &mut |pkg, outcome| {
            seen.push((pkg.to_string(), outcome.clone()))
        });
        (report, seen)
    }

    fn outcomes(report: &ApplyReport) -> Vec<&PackageOutcome> {
        report.items.iter().map(|(_, outcome)| outcome).collect()
    }

    #[test]
    fn scan_reads_the_name_after_the_path() {
        let mut sh = scan_shell(
            "package:/data/app/~~a==/com.foo-b==/base.apk=com.foo\r\n",
            "",
            "",
            "",
        );
        assert_eq!(
            scan(&mut sh).unwrap(),
            [PackageEntry {
                name: "com.foo".into(),
                state: PackageState::Installed,
                system: false,
                protected: false,
                bloat: None,
            }]
        );
    }

    #[test]
    fn a_rescan_reads_only_the_tablet_of_the_run() {
        // Already swapped.
        let mut sh = FakeShell::default();
        sh.reply(SERIALNO, "OTHER");
        assert!(rescan(&mut sh, "SER").is_none());
        assert_eq!(commands(&sh), [""; 0]);

        // Swapped while it was read.
        let mut sh = scan_shell("package:/a=com.foo", "", "", "");
        sh.reply(SERIALNO, "SER");
        sh.reply(SERIALNO, "OTHER");
        assert!(rescan(&mut sh, "SER").is_none());

        // A failed listing on a tablet that still answers is only that.
        let mut sh = FakeShell::default();
        sh.reply(SERIALNO, "SER");
        sh.fail(LIST_FILES);
        sh.reply(SERIALNO, "SER");
        assert!(rescan(&mut sh, "SER").unwrap().is_err());

        let mut sh = scan_shell("package:/a=com.foo", "", "", "");
        sh.reply(SERIALNO, "SER");
        sh.reply(SERIALNO, "SER");
        assert_eq!(rescan(&mut sh, "SER").unwrap().unwrap().len(), 1);
    }

    #[test]
    fn scan_marks_states_and_orders_groups() {
        let mut sh = scan_shell(
            "package:/a/base.apk=com.android.shell\n\
             package:/a/base.apk=com.sys.b\n\
             package:/a/base.apk=com.user.b\n\
             package:/a/base.apk=com.user.a\n\
             package:/a/base.apk=com.off\n\
             package:/a/base.apk=com.zui.game",
            "package:com.android.shell\npackage:com.sys.b\npackage:com.off",
            "package:com.off",
            "package:com.android.shell\npackage:com.sys.b\npackage:com.off\npackage:com.gone",
        );
        let got: Vec<_> = scan(&mut sh)
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.state, e.system, e.protected, e.bloat.is_some()))
            .collect();
        use PackageState::*;
        let want = [
            ("com.zui.game", Installed, false, false, true),
            ("com.gone", Removed, true, false, false),
            ("com.off", Disabled, true, false, false),
            ("com.user.a", Installed, false, false, false),
            ("com.user.b", Installed, false, false, false),
            ("com.sys.b", Installed, true, false, false),
            ("com.android.shell", Installed, true, true, false),
        ]
        .map(|(n, st, sy, p, b)| (n.to_string(), st, sy, p, b));
        assert_eq!(got, want);
    }

    #[test]
    fn scan_leaves_the_users_own_apps_unlabelled() {
        let mut sh = scan_shell(
            "package:/a=com.tencent.ig\npackage:/a=com.tencent.igce\n\
             package:/a=com.supercell.clashofclans\npackage:/a=com.youku.phone\n\
             package:/a=com.baidu.map.location",
            "package:com.baidu.map.location",
            "",
            "package:com.baidu.map.location\npackage:com.tencent.gone",
        );
        let junk: Vec<_> = scan(&mut sh)
            .unwrap()
            .into_iter()
            .filter(|e| e.bloat.is_some())
            .map(|e| (e.name, e.state))
            .collect();
        // A removed package is only listed when it is a system one.
        assert_eq!(
            junk,
            [
                ("com.baidu.map.location", PackageState::Installed),
                ("com.tencent.gone", PackageState::Removed),
                ("com.youku.phone", PackageState::Installed),
            ]
            .map(|(name, state)| (name.to_string(), state))
        );
    }

    #[test]
    fn scan_rejects_an_empty_package_list() {
        let mut sh = scan_shell("", "", "", "");
        let why = scan(&mut sh).unwrap_err().to_string();
        assert!(!why.trim_end().ends_with(':'), "{why}");
    }

    #[test]
    fn a_fallback_with_one_silent_side_names_only_the_other() {
        for (uninstall, disable, want) in [
            ("Failure [NOPE]", "\n", "uninstall: Failure [NOPE]"),
            ("", "SecurityException", "disable: SecurityException"),
        ] {
            let mut sh = FakeShell::default();
            sh.reply("pm uninstall --user 0 com.foo", uninstall);
            sh.reply("pm disable-user --user 0 com.foo", disable);
            let (report, _) = run(
                &mut sh,
                &["com.foo"],
                PackageAction::Remove { keep_data: false },
            );
            assert_eq!(outcomes(&report), [&PackageOutcome::Failed(want.into())]);
        }
    }

    #[test]
    fn scan_passes_on_a_lost_connection() {
        let mut sh = FakeShell::default();
        sh.fail(LIST_FILES);
        assert!(scan(&mut sh).is_err());
    }

    #[test]
    fn remove_keeps_data_only_when_asked() {
        for (keep_data, cmd) in [
            (true, "pm uninstall -k --user 0 com.foo"),
            (false, "pm uninstall --user 0 com.foo"),
        ] {
            let mut sh = FakeShell::default();
            sh.reply(cmd, "Success");
            let (report, seen) = run(&mut sh, &["com.foo"], PackageAction::Remove { keep_data });
            assert_eq!(commands(&sh), [cmd]);
            assert_eq!(outcomes(&report), [&PackageOutcome::Removed]);
            assert_eq!(seen, report.items);
            assert!(!report.connection_lost);
        }
    }

    #[test]
    fn a_refused_removal_disables_instead() {
        let uninstall = "pm uninstall --user 0 com.foo";
        let disable = "pm disable-user --user 0 com.foo";
        let mut sh = FakeShell::default();
        sh.reply(uninstall, "Failure [DELETE_FAILED_INTERNAL_ERROR]");
        sh.reply(disable, "Package com.foo new state: disabled-user");
        let (report, _) = run(
            &mut sh,
            &["com.foo"],
            PackageAction::Remove { keep_data: false },
        );
        assert_eq!(commands(&sh), [uninstall, disable]);
        assert_eq!(outcomes(&report), [&PackageOutcome::Disabled]);
    }

    #[test]
    fn a_failed_fallback_reports_both_outputs() {
        let mut sh = FakeShell::default();
        sh.reply("pm uninstall --user 0 com.foo", "Failure [NOPE]");
        sh.reply("pm disable-user --user 0 com.foo", "SecurityException");
        let (report, _) = run(
            &mut sh,
            &["com.foo"],
            PackageAction::Remove { keep_data: false },
        );
        let PackageOutcome::Failed(why) = &report.items[0].1 else {
            panic!("{:?}", report.items);
        };
        assert!(why.contains("Failure [NOPE]"), "{why}");
        assert!(why.contains("SecurityException"), "{why}");
    }

    #[test]
    fn a_silent_device_leaves_the_failure_text_empty() {
        let mut sh = FakeShell::default();
        sh.reply("pm uninstall --user 0 com.foo", "");
        sh.reply("pm disable-user --user 0 com.foo", "\n");
        let (report, _) = run(
            &mut sh,
            &["com.foo"],
            PackageAction::Remove { keep_data: false },
        );
        assert_eq!(outcomes(&report), [&PackageOutcome::Failed(String::new())]);
    }

    #[test]
    fn disable_is_judged_by_the_new_state_line() {
        let cmd = "pm disable-user --user 0 com.foo";
        for (reply, disabled) in [
            ("Package com.foo new state: disabled-user", true),
            ("Package com.foo new state: enabled", false),
        ] {
            let mut sh = FakeShell::default();
            sh.reply(cmd, reply);
            let (report, _) = run(&mut sh, &["com.foo"], PackageAction::Disable);
            assert_eq!(commands(&sh), [cmd]);
            assert_eq!(report.items[0].1 == PackageOutcome::Disabled, disabled);
        }
    }

    const LISTED: &str = "pm list packages --user 0 com.foo";
    const LISTED_DISABLED: &str = "pm list packages -d --user 0 com.foo";
    const INSTALL_EXISTING: &str = "cmd package install-existing --user 0 com.foo";
    const ENABLE: &str = "pm enable --user 0 com.foo";

    #[test]
    fn restore_reinstalls_a_removed_package_then_enables_it() {
        let mut sh = FakeShell::default();
        sh.reply(LISTED, "");
        sh.reply(INSTALL_EXISTING, "Package com.foo installed for user: 0");
        sh.reply(ENABLE, "Package com.foo new state: enabled");
        sh.reply(LISTED, "package:com.foo");
        sh.reply(LISTED_DISABLED, "");
        let (report, _) = run(&mut sh, &["com.foo"], PackageAction::Restore);
        assert_eq!(
            commands(&sh),
            [LISTED, INSTALL_EXISTING, ENABLE, LISTED, LISTED_DISABLED]
        );
        assert_eq!(outcomes(&report), [&PackageOutcome::Restored]);
    }

    #[test]
    fn restore_only_enables_a_disabled_package() {
        let mut sh = FakeShell::default();
        // The filter is a substring match, so a longer name must not count.
        sh.reply(LISTED, "package:com.foo\npackage:com.foo.bar");
        sh.reply(ENABLE, "Package com.foo new state: enabled");
        sh.reply(LISTED, "package:com.foo\npackage:com.foo.bar");
        sh.reply(LISTED_DISABLED, "package:com.foo.bar");
        let (report, _) = run(&mut sh, &["com.foo"], PackageAction::Restore);
        assert_eq!(commands(&sh), [LISTED, ENABLE, LISTED, LISTED_DISABLED]);
        assert_eq!(outcomes(&report), [&PackageOutcome::Restored]);
    }

    #[test]
    fn restore_fails_when_the_package_stays_missing_or_disabled() {
        for (listed, disabled) in [("", ""), ("package:com.foo", "package:com.foo")] {
            let mut sh = FakeShell::default();
            sh.reply(LISTED, "package:com.foo");
            sh.reply(ENABLE, "Error: nope");
            sh.reply(LISTED, listed);
            sh.reply(LISTED_DISABLED, disabled);
            let (report, _) = run(&mut sh, &["com.foo"], PackageAction::Restore);
            let PackageOutcome::Failed(why) = &report.items[0].1 else {
                panic!("{:?}", report.items);
            };
            assert!(why.contains("Error: nope"), "{why}");
        }
    }

    #[test]
    fn protected_and_invalid_names_send_no_command() {
        for action in [
            PackageAction::Remove { keep_data: true },
            PackageAction::Disable,
            PackageAction::Restore,
        ] {
            let mut sh = FakeShell::default();
            let (report, seen) = run(
                &mut sh,
                &["com.lenovo.lsf.device", "com.foo;reboot"],
                action,
            );
            assert!(sh.log.is_empty());
            assert_eq!(seen, report.items);
            assert!(
                report
                    .items
                    .iter()
                    .all(|(_, o)| matches!(o, PackageOutcome::Failed(_))),
                "{:?}",
                report.items
            );
            assert_eq!(report.items.len(), 2);
        }
    }

    const REMOVE: PackageAction = PackageAction::Remove { keep_data: false };

    #[test]
    fn a_refused_command_does_not_stop_the_run() {
        let mut sh = FakeShell::default();
        sh.fail("pm uninstall --user 0 com.one");
        sh.reply("pm uninstall --user 0 com.two", "Success");
        let (report, seen) = run(&mut sh, &["com.one", "com.two"], REMOVE);
        assert!(
            matches!(
                outcomes(&report)[..],
                [PackageOutcome::Failed(_), PackageOutcome::Removed]
            ),
            "{report:?}"
        );
        assert!(!report.connection_lost);
        assert_eq!(seen, report.items);
    }

    #[test]
    fn a_drop_in_the_middle_stops_the_run() {
        let mut sh = FakeShell::default();
        sh.reply("pm uninstall --user 0 com.one", "Success");
        sh.reply(SERIALNO, "SER");
        sh.fail("pm uninstall --user 0 com.two");
        sh.fail(SERIALNO);
        let (report, seen) = run(&mut sh, &["com.one", "com.two", "com.three"], REMOVE);
        assert!(
            matches!(
                outcomes(&report)[..],
                [
                    PackageOutcome::Removed,
                    PackageOutcome::Failed(_),
                    PackageOutcome::NotRun
                ]
            ),
            "{report:?}"
        );
        assert!(report.connection_lost);
        assert_eq!(seen, report.items);
        assert_eq!(sh.log.len(), 4);
    }

    #[test]
    fn a_replacement_tablet_is_sent_no_command() {
        // Swapped between two packages, and in the middle of one.
        for errored in [false, true] {
            let mut sh = FakeShell::default();
            if errored {
                sh.fail("pm uninstall --user 0 com.one");
            } else {
                sh.reply("pm uninstall --user 0 com.one", "Success");
            }
            sh.reply(SERIALNO, "OTHER");
            let (report, _) = run(&mut sh, &["com.one", "com.two"], REMOVE);
            assert_eq!(report.items[1].1, PackageOutcome::NotRun);
            assert!(report.connection_lost);
            assert_eq!(sh.log.len(), 2);
            assert_eq!(sh.log.last(), Some(&Event::Shell(SERIALNO.into())));
        }
    }
}
