//! Setup-page state: the saved choices, what was read from the tablet, and how
//! each step ended.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::device_tools_settings::DeviceToolsSettings;
pub(crate) use ltbox_device::tools::setup::{SetupPlan, SetupStep, StepOutcome, is_locale_tag};

/// In run order, as the page lists them.
pub(crate) const SETUP_STEPS: [SetupStep; 6] = [
    SetupStep::Debloat,
    SetupStep::Time,
    SetupStep::Refresh,
    SetupStep::Play,
    SetupStep::Laban,
    SetupStep::Language,
];

/// Shown before the tablet has been asked which rates it has.
pub(crate) const SETUP_RATES: [u16; 5] = [165, 144, 120, 90, 60];

/// Locale tag and label key. ZUI's own Vietnamese only answers to the first.
pub(crate) const SETUP_LOCALES: [(&str, &str); 4] = [
    ("vi-VNzhzhzh", "setup_locale_lenovo"),
    ("vi-VN", "setup_locale_vi"),
    ("en-US", "setup_locale_en"),
    ("zh-CN", "setup_locale_zh"),
];

pub(crate) fn setup_step_key(step: SetupStep) -> &'static str {
    match step {
        SetupStep::Debloat => "setup_step_debloat",
        SetupStep::Time => "setup_step_time",
        SetupStep::Refresh => "setup_step_refresh",
        SetupStep::Play => "setup_step_play",
        SetupStep::Laban => "setup_step_laban",
        SetupStep::Language => "setup_step_language",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetupLocale {
    Preset(&'static str),
    Custom,
}

/// One app "remove junk apps" would take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JunkApp {
    pub(crate) package: String,
    /// Its line on the page.
    pub(crate) shown: String,
}

/// What the page reads from a tablet when it is first shown for it.
#[derive(Debug, Clone)]
pub(crate) struct SetupDevice {
    /// Highest first.
    pub(crate) rates: Vec<u16>,
    /// The names "remove junk apps" would take, or why they cannot be read.
    pub(crate) bloat: Result<Vec<JunkApp>, String>,
    /// One of them is not a system package, so it could not be restored.
    pub(crate) user_bloat: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct SetupProbe {
    pub(crate) serial: String,
    pub(crate) result: Result<SetupDevice, String>,
}

/// Result of a confirmed run.
#[derive(Debug, Clone)]
pub(crate) struct SetupRun {
    pub(crate) serial: String,
    pub(crate) outcomes: Vec<(SetupStep, StepOutcome)>,
    pub(crate) connection_lost: bool,
}

/// What the open confirm dialog will run, and on which tablet.
#[derive(Debug, Clone)]
pub(crate) struct SetupConfirm {
    pub(crate) serial: String,
    pub(crate) steps: BTreeSet<SetupStep>,
    /// The packages the page listed; `None` when the list was not read.
    pub(crate) junk: Option<BTreeSet<String>>,
}

pub(crate) struct SetupState {
    pub(crate) ticked: BTreeSet<SetupStep>,
    /// The chosen rate; [`Self::effective_rate`] is what runs.
    pub(crate) rate: u16,
    pub(crate) lock_refresh: bool,
    pub(crate) locale: SetupLocale,
    /// Kept while a preset is selected.
    pub(crate) preset: &'static str,
    pub(crate) custom_locale: String,
    pub(crate) persist_locale: bool,
    /// Serial the last probe was started for.
    pub(crate) probed_serial: String,
    pub(crate) probe_failed: bool,
    /// The running Setup operation is the probe, not a run.
    pub(crate) probing: bool,
    pub(crate) rates: Vec<u16>,
    pub(crate) bloat: Option<Result<Vec<JunkApp>, String>>,
    pub(crate) user_bloat: bool,
    pub(crate) confirm: Option<SetupConfirm>,
    pub(crate) outcomes: BTreeMap<SetupStep, StepOutcome>,
}

impl SetupState {
    pub(crate) fn new(saved: &DeviceToolsSettings) -> Self {
        let preset = SETUP_LOCALES
            .iter()
            .map(|(tag, _)| *tag)
            .find(|tag| *tag == saved.setup_locale)
            .unwrap_or(SETUP_LOCALES[0].0);
        Self {
            ticked: SETUP_STEPS
                .into_iter()
                .zip(saved.setup_steps)
                .filter_map(|(step, on)| on.then_some(step))
                .collect(),
            rate: if SETUP_RATES.contains(&saved.setup_rate) {
                saved.setup_rate
            } else {
                SETUP_RATES[0]
            },
            lock_refresh: saved.setup_lock_refresh,
            locale: if saved.setup_use_custom_locale {
                SetupLocale::Custom
            } else {
                SetupLocale::Preset(preset)
            },
            preset,
            custom_locale: saved.setup_custom_locale.clone(),
            persist_locale: saved.setup_persist_locale,
            probed_serial: String::new(),
            probe_failed: false,
            probing: false,
            rates: Vec::new(),
            bloat: None,
            user_bloat: false,
            confirm: None,
            outcomes: BTreeMap::new(),
        }
    }

    /// Drop everything read from a device; choices stay.
    pub(crate) fn forget_device(&mut self) {
        self.probed_serial.clear();
        self.probe_failed = false;
        self.rates.clear();
        self.bloat = None;
        self.user_bloat = false;
        self.confirm = None;
        self.outcomes.clear();
    }

    pub(crate) fn toggle(&mut self, step: SetupStep) {
        if !self.ticked.remove(&step) {
            self.ticked.insert(step);
        }
    }

    pub(crate) fn set_locale(&mut self, locale: SetupLocale) {
        self.locale = locale;
        if let SetupLocale::Preset(tag) = locale {
            self.preset = tag;
        }
    }

    /// The chosen rate, or the highest one when the tablet does not list it.
    pub(crate) fn effective_rate(&self) -> u16 {
        match self.rates.first() {
            Some(&highest) if !self.rates.contains(&self.rate) => highest,
            _ => self.rate,
        }
    }

    pub(crate) fn locale_tag(&self) -> &str {
        match self.locale {
            SetupLocale::Preset(tag) => tag,
            SetupLocale::Custom => self.custom_locale.trim(),
        }
    }

    pub(crate) fn locale_error(&self) -> bool {
        !is_locale_tag(self.locale_tag())
    }

    pub(crate) fn can_run(&self, steps: &BTreeSet<SetupStep>) -> bool {
        !steps.is_empty() && !(steps.contains(&SetupStep::Language) && self.locale_error())
    }

    /// The plan without the Laban kit, which the worker reads from disk.
    pub(crate) fn plan(
        &self,
        steps: BTreeSet<SetupStep>,
        junk: Option<BTreeSet<String>>,
        downloads: PathBuf,
    ) -> SetupPlan {
        SetupPlan {
            steps,
            refresh_hz: self.effective_rate(),
            lock_refresh: self.lock_refresh,
            locale: self.locale_tag().to_string(),
            persist_locale: self.persist_locale,
            laban_kit: None,
            junk,
            downloads,
        }
    }

    pub(crate) fn finish(&mut self, outcomes: Vec<(SetupStep, StepOutcome)>) {
        for (step, outcome) in outcomes {
            // The listed apps are gone.
            if step == SetupStep::Debloat && matches!(outcome, StepOutcome::Done(_)) {
                self.bloat = Some(Ok(Vec::new()));
                self.user_bloat = false;
            }
            self.outcomes.insert(step, outcome);
        }
    }

    /// Google Play stays blocked until the user acts on the tablet.
    pub(crate) fn play_reminder(&self) -> bool {
        matches!(
            self.outcomes.get(&SetupStep::Play),
            Some(StepOutcome::Done(_))
        )
    }
}
