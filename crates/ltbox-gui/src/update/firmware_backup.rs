//! Handlers of the firmware backup wizard and the Flash | Back up switch.

use crate::*;
use iced::Task;
use ltbox_core::tr_args;
use ltbox_device::firmware_backup::MergeStatus;

impl App {
    /// A run and its result page belong to one side of the switch.
    pub(crate) fn firmware_mode_locked(&self) -> bool {
        self.operation.is_running() || self.flash.is_in_exec() || self.firmware_backup.is_in_exec()
    }

    /// The wizard holds state a sidebar bounce would lose: the run or its
    /// result, or a check of the tablet that is still in EDL.
    pub(crate) fn firmware_backup_in_progress(&self) -> bool {
        self.firmware_backup.is_in_exec()
            || (self.firmware_backup.scan.is_some()
                && self.device.connection == ConnectionStatus::Edl)
    }

    /// The check and the backup talk to the tablet; Check → Confirm does not.
    fn firmware_backup_needs_device(&self) -> bool {
        self.firmware_backup.step != FirmwareBackupStep::Check
    }

    pub(crate) fn firmware_backup_nav_can(&self) -> bool {
        self.firmware_backup.can_next()
            && !self.operation.is_running()
            && (!self.firmware_backup_needs_device() || self.device_reachable())
    }

    /// Why the footer's primary action is disabled, once the step's own input
    /// is complete.
    pub(crate) fn firmware_backup_block_reason(&self) -> Option<String> {
        if let Some(scan) = &self.firmware_backup.scan {
            if scan.merge == MergeStatus::Pending {
                return Some(self.t("start_blocked_fwbackup_ota").to_string());
            }
            if let Some(free) = scan.free_bytes.filter(|_| scan.lacks_space()) {
                return Some(tr_args!(
                    "start_blocked_fwbackup_space",
                    needed = format_bytes_auto(scan.needed_bytes()),
                    free = format_bytes_auto(free)
                ));
            }
        }
        if !self.firmware_backup_needs_device()
            || !self.firmware_backup.can_next()
            || self.operation.is_running()
        {
            return None;
        }
        self.device_block_reason()
    }

    /// Whether a picker reply may still fill the wizard's first step.
    fn firmware_backup_takes_pick(&self, origin: &PickerOrigin) -> bool {
        self.firmware_mode == FirmwareMode::Backup
            && self.firmware_backup.step == FirmwareBackupStep::Loader
            && !self.firmware_backup.scanning
            && self.picker_origin_is_current(origin)
    }

    pub(crate) fn update_firmware_backup(&mut self, msg: FirmwareBackupMsg) -> Task<Message> {
        match msg {
            FirmwareBackupMsg::Mode(mode) => {
                if mode == self.firmware_mode || self.firmware_mode_locked() {
                    return Task::none();
                }
                self.firmware_mode = mode;
                self.error_msg = None;
                self.bump_picker_epoch();
                if mode == FirmwareMode::Backup && self.firmware_backup.loader_path.is_none() {
                    self.firmware_backup.loader_path = self.remembered_loader_for_model();
                }
            }
            FirmwareBackupMsg::SelectLoader => {
                let origin = self.picker_origin();
                return self.pick_loader(move |path| {
                    Message::FirmwareBackup(FirmwareBackupMsg::LoaderChosen(origin.clone(), path))
                });
            }
            FirmwareBackupMsg::LoaderChosen(origin, path) => {
                if self.firmware_backup_takes_pick(&origin) {
                    self.apply_loader_pick(path, |app, loader, error| {
                        app.firmware_backup.loader_path = loader;
                        app.firmware_backup.loader_error = error;
                    });
                }
            }
            FirmwareBackupMsg::SelectFolder => {
                let origin = self.picker_origin();
                return pickers::pick_folder_for(
                    pickers::PickerKind::OutputFolder,
                    &self.recent_paths,
                    move |path| {
                        Message::FirmwareBackup(FirmwareBackupMsg::FolderChosen(
                            origin.clone(),
                            path,
                        ))
                    },
                );
            }
            FirmwareBackupMsg::FolderChosen(origin, path) => {
                if let Some(folder) = path
                    && self.firmware_backup_takes_pick(&origin)
                {
                    self.remember_recent(pickers::PickerKind::OutputFolder, &folder);
                    self.firmware_backup.output_dir = Some(folder);
                }
            }
            FirmwareBackupMsg::Next => {
                if !self.firmware_backup_nav_can() {
                    return Task::none();
                }
                match self.firmware_backup.step {
                    FirmwareBackupStep::Loader => return self.start_firmware_backup_scan(),
                    FirmwareBackupStep::Check => self.firmware_backup.next(),
                    FirmwareBackupStep::Confirm => return self.start_firmware_backup(),
                    FirmwareBackupStep::Execute => {}
                }
            }
            FirmwareBackupMsg::Back => {
                if self.firmware_backup.step != FirmwareBackupStep::Check {
                    self.firmware_backup.back();
                    return Task::none();
                }
                let entered_edl =
                    partition_table_leading_action(self.firmware_backup.entry_connection)
                        == WizardLeadingAction::Cancel;
                if entered_edl {
                    let Ok(loader) =
                        self.validate_loader_path(&self.firmware_backup.loader_path.clone())
                    else {
                        return Task::none();
                    };
                    self.firmware_backup.drop_scan();
                    return self.start_edl_reboot_with_loader(RebootTarget::System, loader.into());
                }
                self.firmware_backup.drop_scan();
            }
            FirmwareBackupMsg::ScanDone(result) => {
                self.flush_exec_done_log();
                self.end_op();
                self.firmware_backup.scanning = false;
                self.bump_picker_epoch();
                match result {
                    Ok(scan) => {
                        self.firmware_backup.scan = Some(scan);
                        self.firmware_backup.step = FirmwareBackupStep::Check;
                        // Reading the tables proves the tablet is in EDL; the
                        // poll may still show how it was connected before.
                        self.apply_observed_connection(DevicePollResult {
                            status: ConnectionStatus::Edl,
                            ..DevicePollResult::default()
                        });
                    }
                    Err(error) => self.firmware_backup.scan_error = Some(error),
                }
            }
            FirmwareBackupMsg::Done(Ok(folder)) => {
                self.firmware_backup.result_dir = Some(folder);
                return self.update(Message::OperationDone);
            }
            FirmwareBackupMsg::Done(Err(error)) => {
                return self.update(Message::OperationError(error));
            }
            FirmwareBackupMsg::OpenResult => {
                if let Some(dir) = self.firmware_backup.result_dir.clone()
                    && let Err(error) = open_in_file_manager(&dir)
                {
                    self.log_push(format!(
                        "[GUI] {}",
                        tr_args!("log_gui_open_folder_failed", error = error)
                    ));
                }
            }
        }
        Task::none()
    }

    /// The picks of the first step, with the loader checked again.
    fn firmware_backup_inputs(&mut self) -> Option<(String, String)> {
        let output = self.firmware_backup.output_dir.clone()?;
        let loader = self
            .validate_loader_path(&self.firmware_backup.loader_path.clone())
            .ok()?;
        Some((loader, output))
    }

    fn start_firmware_backup_scan(&mut self) -> Task<Message> {
        let Some((loader, output)) = self.firmware_backup_inputs() else {
            return Task::none();
        };
        let conn = self.device.connection;
        let model = self.device.model.clone();
        self.firmware_backup.drop_scan();
        self.firmware_backup.entry_connection = Some(conn);
        self.firmware_backup.scanning = true;
        self.begin_op(View::Flash);
        self.log_push(format!(
            "[Backup] {}",
            ltbox_core::i18n::tr("live_dumpparts_scan_start")
        ));
        task_worker(
            move || backup_scan(conn, loader, output, model),
            |result| Message::FirmwareBackup(FirmwareBackupMsg::ScanDone(result)),
        )
    }

    fn start_firmware_backup(&mut self) -> Task<Message> {
        let Some(scan) = self.firmware_backup.scan.clone() else {
            return Task::none();
        };
        let Some((loader, output)) = self.firmware_backup_inputs() else {
            return Task::none();
        };
        self.firmware_backup.next();
        let phases = self.begin_phased_op(View::Flash, OperationPhaseKind::BackupFirmware);
        task_worker(
            move || backup_execute(loader, output, scan, phases),
            |result| Message::FirmwareBackup(FirmwareBackupMsg::Done(result)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ltbox_device::firmware_backup::{ActiveSlot, BackupPlan, MergeStatus};

    fn send(app: &mut App, message: FirmwareBackupMsg) {
        drop(app.update(Message::FirmwareBackup(message)));
    }

    fn scan(merge: MergeStatus, free_bytes: Option<u64>) -> BackupScan {
        BackupScan {
            plan: BackupPlan {
                active: ActiveSlot::B,
                reads: Vec::new(),
                entries: Vec::new(),
                unknown: Vec::new(),
                total_bytes: 100,
            },
            merge,
            free_bytes,
            model: Some("TB323FU".into()),
        }
    }

    /// The Backup side, on its Check step, with the tablet held in EDL.
    fn checked(entry: ConnectionStatus) -> (App, tempfile::TempPath) {
        let loader = tempfile::Builder::new()
            .suffix(".melf")
            .tempfile()
            .unwrap()
            .into_temp_path();
        let mut app = App {
            current_view: View::Flash,
            firmware_mode: FirmwareMode::Backup,
            ..App::default()
        };
        app.device.connection = ConnectionStatus::Edl;
        app.firmware_backup = FirmwareBackupWizard {
            step: FirmwareBackupStep::Check,
            loader_path: Some(loader.to_string_lossy().into_owned()),
            output_dir: Some("out".into()),
            scan: Some(scan(MergeStatus::Idle, None)),
            entry_connection: Some(entry),
            ..FirmwareBackupWizard::default()
        };
        (app, loader)
    }

    #[test]
    fn firmware_mode_defaults_to_flash_and_keeps_both_wizards() {
        let mut app = App {
            current_view: View::Flash,
            ..App::default()
        };
        assert_eq!(app.firmware_mode, FirmwareMode::Flash);
        app.flash.set_step(FlashStep::Data);
        send(&mut app, FirmwareBackupMsg::Mode(FirmwareMode::Backup));
        assert_eq!(app.firmware_mode, FirmwareMode::Backup);
        app.firmware_backup.output_dir = Some("out".into());
        send(&mut app, FirmwareBackupMsg::Mode(FirmwareMode::Flash));
        assert_eq!(app.firmware_mode, FirmwareMode::Flash);
        assert_eq!(app.flash.step(), FlashStep::Data);
        assert_eq!(app.firmware_backup.output_dir.as_deref(), Some("out"));
    }

    #[test]
    fn mode_switch_is_locked_during_exec() {
        let locks: [fn(&mut App); 3] = [
            |app| app.begin_silent_op(View::Flash),
            |app| app.flash.set_step(FlashStep::Flash),
            |app| app.firmware_backup.step = FirmwareBackupStep::Execute,
        ];
        for lock in locks {
            let mut app = App::default();
            assert!(!app.firmware_mode_locked());
            lock(&mut app);
            assert!(app.firmware_mode_locked());
            send(&mut app, FirmwareBackupMsg::Mode(FirmwareMode::Backup));
            assert_eq!(app.firmware_mode, FirmwareMode::Flash);
        }
    }

    #[test]
    fn pending_ota_and_low_space_block_backup() {
        let enough = 100 + BACKUP_SPARE_BYTES;
        for (merge, free, ok) in [
            (MergeStatus::Idle, Some(enough), true),
            (MergeStatus::Unknown, None, true),
            (MergeStatus::Idle, Some(enough - 1), false),
            (MergeStatus::Pending, Some(enough), false),
        ] {
            let (mut app, _loader) = checked(ConnectionStatus::Adb);
            app.firmware_backup.scan = Some(scan(merge, free));
            assert_eq!(app.firmware_backup_nav_can(), ok, "{merge:?} {free:?}");
            assert_eq!(app.firmware_backup_block_reason().is_none(), ok);
            send(&mut app, FirmwareBackupMsg::Next);
            assert_eq!(
                app.firmware_backup.step == FirmwareBackupStep::Confirm,
                ok,
                "{merge:?} {free:?}"
            );
        }
    }

    #[test]
    fn backup_starts_only_from_confirm_with_a_reachable_tablet() {
        let (mut app, _loader) = checked(ConnectionStatus::Adb);
        app.firmware_backup.step = FirmwareBackupStep::Confirm;
        app.device.connection = ConnectionStatus::None;
        assert!(app.firmware_backup_block_reason().is_some());
        send(&mut app, FirmwareBackupMsg::Next);
        assert!(!app.operation.is_running());
        app.device.connection = ConnectionStatus::Edl;
        send(&mut app, FirmwareBackupMsg::Next);
        assert_eq!(app.firmware_backup.step, FirmwareBackupStep::Execute);
        assert_eq!(
            app.operation.phase_kind(),
            Some(OperationPhaseKind::BackupFirmware)
        );
    }

    #[test]
    fn backup_scan_survives_a_sidebar_bounce_in_edl() {
        let (mut app, _loader) = checked(ConnectionStatus::Adb);
        drop(app.update(Message::Navigate(View::Settings)));
        drop(app.update(Message::Navigate(View::Flash)));
        assert_eq!(app.firmware_mode, FirmwareMode::Backup);
        assert_eq!(app.firmware_backup.step, FirmwareBackupStep::Check);

        // The tablet left EDL: the check no longer describes it.
        app.device.connection = ConnectionStatus::Adb;
        drop(app.update(Message::Navigate(View::Settings)));
        drop(app.update(Message::Navigate(View::Flash)));
        assert_eq!(app.firmware_mode, FirmwareMode::Flash);
        assert!(app.firmware_backup.scan.is_none());
    }

    #[test]
    fn stale_picker_reply_is_ignored_after_mode_switch() {
        let mut app = App::default();
        send(&mut app, FirmwareBackupMsg::Mode(FirmwareMode::Backup));
        let stale = app.picker_origin();
        send(&mut app, FirmwareBackupMsg::Mode(FirmwareMode::Flash));
        let reply = |origin| FirmwareBackupMsg::FolderChosen(origin, Some("out".into()));
        let current = app.picker_origin();
        send(&mut app, reply(current));
        assert_eq!(app.firmware_backup.output_dir, None);
        send(&mut app, FirmwareBackupMsg::Mode(FirmwareMode::Backup));
        send(&mut app, reply(stale));
        assert_eq!(app.firmware_backup.output_dir, None);
        let current = app.picker_origin();
        send(&mut app, reply(current));
        assert_eq!(app.firmware_backup.output_dir.as_deref(), Some("out"));
    }

    #[test]
    fn scan_result_opens_check_or_explains_why_not() {
        let (mut app, _loader) = checked(ConnectionStatus::Adb);
        app.firmware_backup.drop_scan();
        app.device.connection = ConnectionStatus::Adb;
        send(&mut app, FirmwareBackupMsg::Next);
        assert!(app.firmware_backup.scanning && app.operation.is_running());
        send(&mut app, FirmwareBackupMsg::ScanDone(Err("no slot".into())));
        assert!(!app.firmware_backup.scanning && !app.operation.is_running());
        assert_eq!(app.firmware_backup.step, FirmwareBackupStep::Loader);
        assert_eq!(app.firmware_backup.scan_error.as_deref(), Some("no slot"));

        send(&mut app, FirmwareBackupMsg::Next);
        assert_eq!(app.firmware_backup.scan_error, None);
        let result = scan(MergeStatus::Idle, None);
        send(&mut app, FirmwareBackupMsg::ScanDone(Ok(result)));
        assert_eq!(app.firmware_backup.step, FirmwareBackupStep::Check);
        assert_eq!(app.device.connection, ConnectionStatus::Edl);
        assert!(app.firmware_backup.scan.is_some());
    }

    #[test]
    fn leaving_check_returns_the_tablet_to_where_it_came_from() {
        let (mut app, _loader) = checked(ConnectionStatus::Adb);
        send(&mut app, FirmwareBackupMsg::Back);
        assert_eq!(app.operation.view(), Some(View::Reboot));
        assert_eq!(app.firmware_backup.step, FirmwareBackupStep::Loader);
        assert!(app.firmware_backup.loader_path.is_some());

        let (mut app, _loader) = checked(ConnectionStatus::Edl);
        send(&mut app, FirmwareBackupMsg::Back);
        assert!(!app.operation.is_running());
        assert_eq!(app.firmware_backup.step, FirmwareBackupStep::Loader);
        assert!(app.firmware_backup.scan.is_none());
    }

    #[test]
    fn finished_backup_offers_its_folder_and_a_failure_does_not() {
        for ok in [true, false] {
            let (mut app, _loader) = checked(ConnectionStatus::Edl);
            app.firmware_backup.step = FirmwareBackupStep::Confirm;
            send(&mut app, FirmwareBackupMsg::Next);
            let result = if ok {
                Ok("done".into())
            } else {
                Err("cable".into())
            };
            send(&mut app, FirmwareBackupMsg::Done(result));
            assert!(!app.operation.is_running());
            assert_eq!(app.firmware_backup.result_dir.is_some(), ok);
            assert_eq!(app.operation_error.is_none(), ok);
            assert!(app.current_view_has_inline_exec_surface());
            drop(app.update(Message::StartOver));
            assert_eq!(app.firmware_backup.step, FirmwareBackupStep::Loader);
            assert_eq!(app.firmware_mode, FirmwareMode::Backup);
        }
    }
}
