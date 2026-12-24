//! Firmware backup wizard state (Flash firmware → Back up).

use super::*;
use ltbox_device::firmware_backup::{BackupPlan, MergeStatus};
use std::path::PathBuf;

/// Which side of the Flash | Back up switch the Flash firmware page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FirmwareMode {
    #[default]
    Flash,
    Backup,
}

/// Kept free on the output drive beyond the images themselves.
pub(crate) const BACKUP_SPARE_BYTES: u64 = 1 << 30;

/// What the check read from the tablet. The backup later requires the tablet
/// to still match `plan`.
#[derive(Debug, Clone)]
pub(crate) struct BackupScan {
    pub(crate) plan: BackupPlan,
    pub(crate) merge: MergeStatus,
    /// `None` when the drive does not say.
    pub(crate) free_bytes: Option<u64>,
    /// Read before the tablet entered EDL, where it cannot be asked.
    pub(crate) model: Option<String>,
}

impl BackupScan {
    pub(crate) fn needed_bytes(&self) -> u64 {
        self.plan.total_bytes.saturating_add(BACKUP_SPARE_BYTES)
    }

    pub(crate) fn lacks_space(&self) -> bool {
        self.free_bytes
            .is_some_and(|free| free < self.needed_bytes())
    }
}

#[derive(Default)]
pub(crate) struct FirmwareBackupWizard {
    pub(crate) step: FirmwareBackupStep,
    pub(crate) loader_path: Option<String>,
    pub(crate) loader_error: Option<String>,
    pub(crate) output_dir: Option<String>,
    pub(crate) scanning: bool,
    pub(crate) scan: Option<BackupScan>,
    pub(crate) scan_error: Option<String>,
    /// How the tablet was connected when the check started.
    pub(crate) entry_connection: Option<ConnectionStatus>,
    /// The finished backup.
    pub(crate) result_dir: Option<PathBuf>,
}

impl FirmwareBackupWizard {
    /// Go back to the first step, keeping what the user picked there.
    pub(crate) fn drop_scan(&mut self) {
        self.step = FirmwareBackupStep::Loader;
        self.scan = None;
        self.scan_error = None;
        self.entry_connection = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FirmwareBackupStep {
    #[default]
    Loader,
    Check,
    Confirm,
    Execute,
}

impl WizardStep for FirmwareBackupStep {
    fn label_key(self) -> &'static str {
        match self {
            Self::Loader => "edl_loader_label",
            Self::Check => "fwbackup_step_check",
            Self::Confirm => "flash_step_confirm",
            Self::Execute => "fwmode_backup",
        }
    }
}

impl Wizard for FirmwareBackupWizard {
    type Step = FirmwareBackupStep;

    fn steps(&self) -> &'static [FirmwareBackupStep] {
        &[
            FirmwareBackupStep::Loader,
            FirmwareBackupStep::Check,
            FirmwareBackupStep::Confirm,
            FirmwareBackupStep::Execute,
        ]
    }
    fn step(&self) -> FirmwareBackupStep {
        self.step
    }
    fn set_step(&mut self, step: FirmwareBackupStep) {
        self.step = step;
    }
    fn can_next(&self) -> bool {
        match self.step {
            FirmwareBackupStep::Loader => {
                self.loader_path.is_some() && self.output_dir.is_some() && !self.scanning
            }
            FirmwareBackupStep::Check | FirmwareBackupStep::Confirm => self
                .scan
                .as_ref()
                .is_some_and(|scan| scan.merge != MergeStatus::Pending && !scan.lacks_space()),
            FirmwareBackupStep::Execute => false,
        }
    }
}
