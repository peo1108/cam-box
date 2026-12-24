//! Reboot workers: issue the reboot command over ADB / Fastboot / EDL. Each
//! runs on a blocking thread.

use crate::{ConnectionStatus, RebootTarget, ensure_edl, open_edl_session};
use ltbox_core::{i18n::tr, tr_args};
use std::path::PathBuf;

fn reboot_slot(
    dev: &mut ltbox_device::fastboot::FastbootDevice,
    slot: ltbox_device::fastboot::BootSlot,
    serial: &str,
) -> Result<(), String> {
    if serial.trim().is_empty() {
        return Err(tr("mirror_reason_no_serial"));
    }
    super::rpmb_region::check_device_identity(dev, serial)?;
    dev.reboot_into_slot(slot).map_err(|e| {
        tr_args!(
            "err_fastboot_command_failed",
            command = tr(RebootTarget::Slot(slot).label_key()),
            error = e
        )
    })
}

pub(crate) fn reboot_worker(
    conn: ConnectionStatus,
    target: RebootTarget,
    serial: &str,
    reboot_cmd_sent: String,
) -> Result<(), String> {
    match (conn, target) {
        (ConnectionStatus::Adb, RebootTarget::Slot(slot)) => {
            if serial.trim().is_empty() {
                return Err(tr("mirror_reason_no_serial"));
            }
            let mut adb = super::apps::connect_to(serial, "err_mirror_other_device")?;
            ltbox_core::live!("[Reboot] {}", tr("op_arb_phase_fastboot"));
            adb.reboot("bootloader")
                .map_err(|e| tr_args!("err_reboot_adb_failed", error = e))?;
            drop(adb);
            let mut dev = ltbox_device::fastboot::FastbootDevice::wait_for_device_within(
                std::time::Duration::from_secs(60),
            )
            .map_err(|e| tr_args!("err_fastboot_open_failed", error = e))?;
            reboot_slot(&mut dev, slot, serial)?;
        }
        (ConnectionStatus::Adb | ConnectionStatus::AdbRecovery, RebootTarget::Edl) => {
            // Unlike the other one-shot reboot targets, EDL entry is not done
            // until the 9008 port appears. Reuse the shared transition worker
            // so the tracked Reboot operation stays live for the wait dialog.
            ensure_edl(conn, "Reboot")
                .map_err(|()| ltbox_core::i18n::tr("err_edl_transition_failed"))?;
        }
        (
            ConnectionStatus::Adb | ConnectionStatus::AdbRecovery | ConnectionStatus::AdbSideload,
            t,
        ) => {
            let mut adb = ltbox_device::adb::AdbManager::new();
            // `AdbManager::reboot` needs the serial from a prior `check_device` call.
            if !adb.check_device().unwrap_or(false) {
                return Err(tr("err_no_adb_device_replug"));
            }
            let arg = match t {
                RebootTarget::Slot(_) => return Err(tr("adv_rpmb_region_needs_adb_or_fastboot")),
                RebootTarget::System => "",
                RebootTarget::Recovery => "recovery",
                RebootTarget::Bootloader => "bootloader",
                RebootTarget::Fastbootd => "fastboot",
                RebootTarget::Edl => "edl",
            };
            if let Err(e) = adb.reboot(arg) {
                return Err(tr_args!("err_reboot_adb_failed", error = e));
            }
        }
        (ConnectionStatus::Fastboot, t) => {
            let mut dev = ltbox_device::fastboot::FastbootDevice::open()
                .map_err(|e| tr_args!("err_fastboot_open_failed", error = e))?;
            match t {
                RebootTarget::Slot(slot) => reboot_slot(&mut dev, slot, serial)?,
                RebootTarget::System => {
                    dev.reboot().map_err(|e| {
                        tr_args!("err_fastboot_command_failed", command = "reboot", error = e)
                    })?;
                }
                RebootTarget::Bootloader => {
                    dev.reboot_bootloader().map_err(|e| {
                        tr_args!(
                            "err_fastboot_command_failed",
                            command = "reboot-bootloader",
                            error = e
                        )
                    })?;
                }
                RebootTarget::Fastbootd => {
                    dev.reboot_fastboot().map_err(|e| {
                        tr_args!(
                            "err_fastboot_command_failed",
                            command = "reboot-fastboot",
                            error = e
                        )
                    })?;
                }
                RebootTarget::Edl => {
                    drop(dev);
                    ensure_edl(ConnectionStatus::Fastboot, "Reboot")
                        .map_err(|()| ltbox_core::i18n::tr("err_edl_transition_failed"))?;
                }
                RebootTarget::Recovery => {
                    return Err(tr("err_fastboot_recovery_unsupported"));
                }
            }
        }
        (ConnectionStatus::Edl, _) => {
            // RebootTo routes EDL through RebootEdlWithLoader, never here.
            unreachable!("EDL reboot goes through RebootEdlWithLoader");
        }
        (ConnectionStatus::None, _) => {
            return Err(tr("err_no_device_connected"));
        }
        (ConnectionStatus::AdbUnauthorized, _) => {
            return Err(tr("err_usb_debugging_unauthorized"));
        }
        (ConnectionStatus::AdbServerBlocking, _) => {
            return Err(tr("err_adb_server_blocking_retry"));
        }
    }
    ltbox_core::live!("[Reboot] {}", reboot_cmd_sent);
    Ok(())
}

pub(crate) fn reboot_edl_with_loader_worker(
    loader: PathBuf,
    target: RebootTarget,
) -> Result<(), String> {
    let mut session = open_edl_session(&loader)?;
    match target {
        RebootTarget::System => {
            // The session reports a sent request or the handoff error itself.
            // A scratch Vec does not suppress the process-wide live sink.
            session.reset_tolerant();
        }
        RebootTarget::Edl => {
            session
                .reset_to_edl()
                .map_err(|e| tr_args!("err_reboot_edl_reset_failed", error = e))?;
        }
        other => {
            return Err(tr_args!(
                "err_reboot_edl_target_unsupported",
                target = tr(other.label_key())
            ));
        }
    }
    Ok(())
}
