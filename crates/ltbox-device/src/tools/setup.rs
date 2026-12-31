//! The "set up a new tablet" steps. Every step is judged by reading the value
//! back from the device.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ltbox_core::i18n::tr;
use ltbox_core::live_tr;

use crate::adb::AdbError;
use crate::tools::install::{ApkSet, InstallError, InstallFlags, install_as};
use crate::tools::packages::{
    PackageAction, PackageEntry, PackageOutcome, PackageState, apply_checked, scan,
};
pub use crate::tools::play::{ApkFetcher, HttpApkFetcher};
use crate::tools::play::{has_package, has_real_play, install_download, play};
use crate::tools::{DeviceShell, SameTablet};

/// Declaration order is run order; `Language` reboots, so it stays last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SetupStep {
    Debloat,
    Time,
    Refresh,
    Play,
    Laban,
    Language,
}

#[derive(Debug, Clone)]
pub struct SetupPlan {
    pub steps: BTreeSet<SetupStep>,
    pub refresh_hz: u16,
    pub lock_refresh: bool,
    pub locale: String,
    pub persist_locale: bool,
    pub laban_kit: Option<ApkSet>,
    /// The junk apps listed when the run was confirmed; the junk step takes
    /// no other. `None` when the list had not been read.
    pub junk: Option<BTreeSet<String>>,
    /// Where downloaded APKs are kept.
    pub downloads: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepOutcome {
    /// A short detail (version, rate, zone), possibly followed by a note.
    Done(String),
    Failed(String),
    NotRun,
}

/// A command or push of a step errored. The tablet may still be there; the
/// runner asks it.
pub(crate) struct Broken(String);

impl From<AdbError> for Broken {
    fn from(e: AdbError) -> Self {
        Broken(e.to_string())
    }
}

pub(crate) type StepResult = Result<StepOutcome, Broken>;

/// A translated reason followed by what the device said, verbatim.
pub(crate) fn reason(key: &str, detail: &str) -> String {
    with_detail(tr(key), detail)
}

/// A `text` that introduces the detail with a colon says so when there is none.
fn with_detail(text: String, detail: &str) -> String {
    match detail.trim() {
        "" if text.ends_with([':', '：']) => format!("{text} {}", tr("setup_no_output")),
        "" => text,
        detail => format!("{text} {detail}"),
    }
}

pub(crate) fn failed(key: &str, detail: &str) -> StepOutcome {
    StepOutcome::Failed(reason(key, detail))
}

pub(crate) fn install_replacing(
    sh: &mut dyn DeviceShell,
    set: &ApkSet,
    expected: Option<&str>,
) -> Result<Result<(), String>, Broken> {
    let flags = InstallFlags {
        replace: true,
        ..InstallFlags::default()
    };
    match install_as(sh, set, flags, expected) {
        Ok(()) => Ok(Ok(())),
        Err(InstallError::Connection(e)) => Err(e.into()),
        Err(e) => Ok(Err(e.to_string())),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupReport {
    pub steps: Vec<(SetupStep, StepOutcome)>,
    pub connection_lost: bool,
}

/// Run the planned steps in order on the tablet with `serial`. A failed step
/// does not stop the next one. After each step that tablet must still answer;
/// once it does not, nothing more is sent and the rest are `NotRun`.
/// `on_package` sees each package of the debloat step as it is decided.
pub fn run(
    sh: &mut dyn DeviceShell,
    serial: &str,
    plan: &SetupPlan,
    fetch: &dyn ApkFetcher,
    on_step: &mut dyn FnMut(SetupStep, &StepOutcome),
    on_package: &mut dyn FnMut(&str, &PackageOutcome),
) -> SetupReport {
    let mut sh = SameTablet::new(sh, serial);
    let mut steps = Vec::with_capacity(plan.steps.len());
    for &step in &plan.steps {
        let outcome = if sh.lost() {
            StepOutcome::NotRun
        } else {
            let result = run_step(&mut sh, step, plan, fetch, on_package);
            // A finished Language step has restarted the tablet.
            let restarting =
                step == SetupStep::Language && matches!(result, Ok(StepOutcome::Done(_)));
            let answers = restarting || sh.answers();
            match result {
                Ok(outcome) => outcome,
                Err(Broken(why)) if answers => StepOutcome::Failed(why),
                Err(Broken(why)) => failed("setup_connection_lost", &why),
            }
        };
        on_step(step, &outcome);
        steps.push((step, outcome));
    }
    SetupReport {
        steps,
        connection_lost: sh.lost(),
    }
}

fn run_step(
    sh: &mut SameTablet<'_>,
    step: SetupStep,
    plan: &SetupPlan,
    fetch: &dyn ApkFetcher,
    on_package: &mut dyn FnMut(&str, &PackageOutcome),
) -> StepResult {
    match step {
        SetupStep::Debloat => debloat(sh, plan.junk.as_ref(), on_package),
        SetupStep::Time => time(sh),
        SetupStep::Refresh => refresh(sh, plan.refresh_hz, plan.lock_refresh),
        SetupStep::Play => play(sh, &plan.downloads, fetch),
        SetupStep::Laban => laban(sh, plan.laban_kit.as_ref(), &plan.downloads, fetch),
        SetupStep::Language => language(sh, &plan.locale, plan.persist_locale),
    }
}

/// Whether "remove junk apps" takes this package.
pub fn is_junk(package: &PackageEntry) -> bool {
    package.state == PackageState::Installed && package.bloat.is_some() && !package.protected
}

/// Takes only what is both in `listed`, which the user saw, and still junk.
fn debloat(
    sh: &mut SameTablet<'_>,
    listed: Option<&BTreeSet<String>>,
    on_package: &mut dyn FnMut(&str, &PackageOutcome),
) -> StepResult {
    let Some(listed) = listed else {
        return Ok(failed("setup_debloat_unread", ""));
    };
    let packages = scan(sh).map_err(|e| Broken(reason("setup_debloat_scan", &e.to_string())))?;
    let targets: Vec<String> = packages
        .into_iter()
        .filter(|p| is_junk(p) && listed.contains(&p.name))
        .map(|p| p.name)
        .collect();
    let report = apply_checked(
        sh,
        &targets,
        PackageAction::Remove { keep_data: true },
        on_package,
    );
    let failures: Vec<String> = report
        .items
        .iter()
        .filter_map(|(name, outcome)| match outcome {
            PackageOutcome::Failed(why) if why.is_empty() => {
                Some(format!("{name}: {}", tr("setup_no_output")))
            }
            PackageOutcome::Failed(why) => Some(format!("{name}: {why}")),
            _ => None,
        })
        .collect();
    if report.connection_lost {
        // The loss was found after the last package that was sent: only a
        // failure of that one can have to do with it.
        let skipped = report
            .items
            .iter()
            .rev()
            .take_while(|(_, o)| *o == PackageOutcome::NotRun)
            .count();
        let at_loss = report.items.iter().rev().nth(skipped);
        if matches!(at_loss, Some((_, PackageOutcome::Failed(_)))) {
            return Err(Broken(failures.last().cloned().unwrap_or_default()));
        }
        if skipped > 0 {
            return Err(Broken(tr("err_tools_tablet_gone")));
        }
    }
    Ok(if failures.is_empty() {
        StepOutcome::Done(targets.len().to_string())
    } else {
        failed("setup_debloat_failed", &failures.join("\n"))
    })
}

const TIME_ZONE: &str = "Asia/Ho_Chi_Minh";

fn time_zone(sh: &mut dyn DeviceShell) -> Result<String, AdbError> {
    Ok(sh.shell("getprop persist.sys.timezone")?.trim().to_string())
}

fn time(sh: &mut dyn DeviceShell) -> StepResult {
    // A tablet without a SIM cannot detect the zone and stays on Asia/Shanghai.
    sh.shell("cmd time_zone_detector set_auto_detection_enabled false")?;
    sh.shell("settings put global auto_time_zone 0")?;
    let mut output = sh.shell(&format!("cmd alarm set-timezone {TIME_ZONE}"))?;
    let mut zone = time_zone(sh)?;
    if zone != TIME_ZONE {
        let suggested = sh.shell(&format!(
            "cmd time_zone_detector suggest_manual_time_zone --zone_id {TIME_ZONE}"
        ))?;
        output = format!("{output} {suggested}");
        zone = time_zone(sh)?;
    }
    if zone != TIME_ZONE {
        sh.shell(&format!("su -c 'setprop persist.sys.timezone {TIME_ZONE}'"))?;
        zone = time_zone(sh)?;
    }
    sh.shell("settings put system time_12_24 24")?;
    Ok(if zone == TIME_ZONE {
        StepOutcome::Done(zone)
    } else {
        failed("setup_time_failed", &format!("{zone} {}", output.trim()))
    })
}

const RATES: [u16; 5] = [165, 144, 120, 90, 60];

/// The rates the panel reports, highest first; all of them when none can be
/// read.
pub fn supported_rates(sh: &mut dyn DeviceShell) -> Vec<u16> {
    let dump = sh.shell("dumpsys display").unwrap_or_default();
    let reported: BTreeSet<u16> = dump
        .split("fps=")
        .skip(1)
        .filter_map(leading_rate)
        .collect();
    let found: Vec<u16> = RATES
        .into_iter()
        .filter(|rate| reported.contains(rate))
        .collect();
    if found.is_empty() {
        RATES.to_vec()
    } else {
        found
    }
}

/// The number at the start of `s`, rounded: a 60 Hz mode reads `59.999996`.
fn leading_rate(s: &str) -> Option<u16> {
    let end = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    s[..end].parse::<f32>().ok().map(|hz| hz.round() as u16)
}

/// The rate the panel is running at, if it can be read.
fn active_rate(sh: &mut dyn DeviceShell) -> Result<Option<u16>, AdbError> {
    let mode = sh.shell("dumpsys display | grep -m1 mActiveSfDisplayMode")?;
    Ok(mode
        .split_once("peakRefreshRate=")
        .and_then(|(_, rest)| leading_rate(rest)))
}

fn refresh(sh: &mut dyn DeviceShell, hz: u16, lock: bool) -> StepResult {
    let value = format!("{hz}.0");
    // ZUI applies its own choice above peak_refresh_rate; without this the
    // panel stays at 120 Hz.
    sh.shell(&format!("settings put system key_all_rates {value}"))?;
    if lock {
        sh.shell(&format!("settings put system min_refresh_rate {value}"))?;
    } else {
        sh.shell("settings delete system min_refresh_rate")?;
    }
    // Its app com.zui.pp answers key_all_rates, some time later, by putting
    // peak_refresh_rate back to the highest rate, so peak is written after it.
    sh.pause(Duration::from_secs(1));
    let put_peak = format!("settings put system peak_refresh_rate {value}");
    let get_peak = "settings get system peak_refresh_rate";
    sh.shell(&put_peak)?;
    // A dozing screen runs at a low rate, so wake it before reading.
    sh.shell("input keyevent KEYCODE_WAKEUP")?;
    sh.pause(Duration::from_secs(2));
    let mut peak = sh.shell(get_peak)?;
    if peak.trim() != value {
        // That answer came after the write.
        sh.shell(&put_peak)?;
        sh.pause(Duration::from_secs(1));
        peak = sh.shell(get_peak)?;
    }
    if peak.trim() != value {
        return Ok(failed("setup_refresh_failed", &peak));
    }
    Ok(StepOutcome::Done(match active_rate(sh)? {
        Some(active) if active != hz => format!("{hz} Hz ({active} Hz)"),
        _ => format!("{hz} Hz"),
    }))
}

const LABAN: &str = "com.vng.inputmethod.labankey";

/// Laban Key comes from the kit, else from a download. Only when it cannot be
/// downloaded does the user install it from Play.
fn laban(
    sh: &mut dyn DeviceShell,
    kit: Option<&ApkSet>,
    downloads: &Path,
    fetch: &dyn ApkFetcher,
) -> StepResult {
    let mut installed = has_package(sh, LABAN)?;
    let mut download_error = String::new();
    if !installed {
        let result = match kit {
            Some(kit) => install_replacing(sh, kit, None)?,
            None => match fetch.fetch(LABAN, downloads) {
                Ok(file) => install_download(sh, &file, LABAN)?,
                Err(why) => {
                    download_error = why;
                    Ok(())
                }
            },
        };
        if let Err(why) = result {
            return Ok(failed("setup_laban_install", &why));
        }
        if download_error.is_empty() {
            installed = has_package(sh, LABAN)?;
        }
    }
    if !installed {
        if !has_real_play(sh)? {
            return Ok(failed("setup_laban_no_play", &download_error));
        }
        sh.shell(&format!(
            "am start -a android.intent.action.VIEW -p com.android.vending \
             -d 'market://details?id={LABAN}'"
        ))?;
        live_tr!("Setup", "setup_laban_press_install");
        // 5 minutes for the user to press Install on the tablet.
        for _ in 0..100 {
            sh.pause(Duration::from_secs(3));
            installed = has_package(sh, LABAN)?;
            if installed {
                break;
            }
        }
        if !installed {
            return Ok(failed("setup_laban_timeout", ""));
        }
    }

    let prefix = format!("{LABAN}/");
    let list = sh.shell("ime list -a -s")?;
    // The id comes from the device and goes back into a command.
    let Some(ime) = list.lines().map(str::trim).find(|line| {
        line.starts_with(&prefix)
            && line
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/'))
    }) else {
        return Ok(failed("setup_laban_no_ime", &list));
    };
    sh.shell(&format!("ime enable {ime}"))?;
    sh.shell(&format!("ime set {ime}"))?;
    let current = sh.shell("settings get secure default_input_method")?;
    Ok(if current.trim().starts_with(&prefix) {
        StepOutcome::Done(current.trim().to_string())
    } else {
        failed("setup_laban_default", &current)
    })
}

/// Whether `s` is safe to place in a shell command as a locale list.
pub fn is_locale_tag(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b',' | b'-'))
}

fn language(sh: &mut SameTablet<'_>, locale: &str, persist: bool) -> StepResult {
    if !is_locale_tag(locale) {
        return Ok(failed("setup_locale_invalid", &format!("{locale:?}")));
    }
    sh.shell(&format!("settings put system system_locales {locale}"))?;
    let got = sh.shell("settings get system system_locales")?;
    if got.trim() != locale {
        return Ok(failed("setup_locale_failed", &got));
    }
    let mut detail = locale.to_string();
    if persist {
        // The property holds a single tag.
        let first = locale.split(',').next().unwrap_or(locale);
        let output = sh.shell(&format!("su -c 'setprop persist.sys.locale {first}'"))?;
        if sh.shell("getprop persist.sys.locale")?.trim() != first {
            detail = format!("{detail}. {}", reason("setup_locale_persist_note", &output));
        }
    }
    // Settings reach the disk a few seconds late, and `adb reboot` is a hard
    // reboot that would lose them.
    sh.pause(Duration::from_secs(3));
    // A tablet unplugged by now would not get the command, and the error would
    // look like the reboot's own.
    if !sh.answers() {
        return Err(Broken(reason("setup_locale_not_restarted", locale)));
    }
    // The reboot itself may drop the connection.
    let _ = sh.shell("svc power reboot");
    Ok(StepOutcome::Done(detail))
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
