//! Firmware backup workers: check the tablet, then read its ROM into a
//! firmware folder.

use crate::{BackupScan, ConnectionStatus, PhaseReporter};
use std::path::PathBuf;

pub(crate) fn backup_scan(
    _conn: ConnectionStatus,
    _loader: String,
    _output: String,
    _model: String,
) -> Result<BackupScan, String> {
    Err(ltbox_core::i18n::tr("err_task_failed"))
}

pub(crate) fn backup_execute(
    _loader: String,
    _output: String,
    _scan: BackupScan,
    _phases: PhaseReporter,
) -> Result<PathBuf, String> {
    Err(ltbox_core::i18n::tr("err_task_failed"))
}
