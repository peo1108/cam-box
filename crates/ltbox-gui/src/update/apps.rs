//! Apps-page handler: install, and scan, selection, confirm and apply.

use crate::*;
use iced::Task;
use ltbox_device::tools::install::read_kit;

impl App {
    /// Why the device-tool pages cannot start device work, if they cannot.
    pub(crate) fn tools_block_reason(&self) -> Option<String> {
        if self.operation.is_running() {
            Some(self.t("tools_reason_busy").to_string())
        } else if self.device.connection != ConnectionStatus::Adb {
            Some(self.t("tools_reason_no_adb").to_string())
        } else {
            None
        }
    }

    /// Why the scanned list cannot be acted on, if it cannot.
    pub(crate) fn apps_action_block_reason(&self) -> Option<String> {
        self.tools_block_reason().or_else(|| {
            (!self.apps.serial.is_empty() && self.device.serial != self.apps.serial)
                .then(|| self.t("err_tools_other_device").to_string())
        })
    }

    pub(crate) fn update_apps(&mut self, msg: AppsMsg) -> Task<Message> {
        match msg {
            AppsMsg::Tab(tab) => {
                self.apps.tab = tab;
                if tab == AppsTab::Install {
                    return self.load_app_kit();
                }
            }
            AppsMsg::Toggle(name) => self.apps.toggle(&name),
            AppsMsg::Search(query) => self.apps.search = query,
            AppsMsg::BloatOnly(on) => {
                self.apps.bloat_only = on;
                self.persist_settings();
            }
            AppsMsg::HideSystem(on) => {
                self.apps.hide_system = on;
                self.persist_settings();
            }
            AppsMsg::KeepData(on) => {
                self.apps.keep_data = on;
                self.persist_settings();
            }
            AppsMsg::Scan => return self.start_apps_scan(),
            AppsMsg::Scanned(serial, entries) => {
                self.end_op();
                if self.is_current_tablet(&serial) {
                    self.apps.load_scan(serial, entries);
                }
                self.flush_exec_done_log();
            }
            AppsMsg::Request(action) => {
                if self.apps_action_block_reason().is_some() {
                    return Task::none();
                }
                let packages = self.apps.targets(action);
                if !packages.is_empty() {
                    let action = match action {
                        AppsAction::Remove => PackageAction::Remove {
                            keep_data: self.apps.keep_data,
                        },
                        AppsAction::Disable => PackageAction::Disable,
                        AppsAction::Restore => PackageAction::Restore,
                    };
                    self.apps.confirm = Some(AppsConfirm { action, packages });
                }
            }
            AppsMsg::Dismiss => self.apps.confirm = None,
            AppsMsg::Confirm => return self.start_apps_apply(),
            AppsMsg::Applied(done) => self.finish_apps_apply(done),
            AppsMsg::RefreshKit => return self.load_app_kit(),
            AppsMsg::KitLoaded(kit) => self.apps.load_kit(kit),
            AppsMsg::OpenKitFolder => {
                let path = apps_dir();
                if let Err(error) = std::fs::create_dir_all(&path) {
                    tracing::warn!("failed to create app folder {}: {error}", path.display());
                } else if let Err(error) = open::that_detached(&path) {
                    tracing::warn!("failed to open app folder {}: {error}", path.display());
                }
            }
            AppsMsg::ToggleKit(name) => self.apps.toggle_kit(&name),
            AppsMsg::PickFiles => {
                let spec = pickers::FilePickSpec::multi().with_filter("APK", &INSTALL_EXTENSIONS);
                return pickers::pick_files_for(spec, &self.recent_paths, |paths| {
                    Message::Apps(AppsMsg::FilesPicked(paths))
                });
            }
            AppsMsg::FilesPicked(paths) => {
                for path in paths.into_iter().flatten() {
                    self.remember_recent(pickers::PickerKind::File, &path);
                    self.apps.queue_file(path.into());
                }
            }
            AppsMsg::RemoveFile(file) => self.apps.queue.retain(|f| *f != file),
            AppsMsg::ClearFiles => self.apps.queue.clear(),
            AppsMsg::Replace(on) => {
                self.apps.flags.replace = on;
                self.persist_settings();
            }
            AppsMsg::Downgrade(on) => self.apps.flags.downgrade = on,
            AppsMsg::Grant(on) => {
                self.apps.flags.grant = on;
                self.persist_settings();
            }
            AppsMsg::TestOnly(on) => self.apps.flags.test = on,
            AppsMsg::InstallKit => return self.start_apps_install(self.apps.ticked_items()),
            AppsMsg::InstallFiles => return self.start_apps_install(self.apps.queued_items()),
            AppsMsg::Installed(done) => self.finish_apps_install(done),
        }
        Task::none()
    }

    /// Read the kit folder, off the UI thread. It is not created here.
    pub(crate) fn load_app_kit(&self) -> Task<Message> {
        Task::perform(
            async {
                tokio::task::spawn_blocking(|| read_kit(&apps_dir()))
                    .await
                    .unwrap_or_default()
            },
            |kit| Message::Apps(AppsMsg::KitLoaded(kit)),
        )
    }

    pub(crate) fn drop_apps_file(&mut self, file: std::path::PathBuf) -> Task<Message> {
        if self.current_view != View::Apps
            || self.operation.is_running()
            || self.blocking_popup_open()
        {
            return Task::none();
        }
        if !file.is_file() || !self.apps.queue_file(file) || self.apps.tab == AppsTab::Install {
            return Task::none();
        }
        self.apps.tab = AppsTab::Install;
        self.load_app_kit()
    }

    fn start_apps_install(&mut self, items: Vec<InstallItem>) -> Task<Message> {
        if self.tools_block_reason().is_some() || items.is_empty() {
            return Task::none();
        }
        let serial = self.device.serial.clone();
        if serial.is_empty() {
            self.error_msg = Some(self.t("err_no_adb_device_replug").to_string());
            return Task::none();
        }
        let flags = self.apps.flags;
        // Setup's junk list is read again after anything that changes the apps.
        self.setup.probed_serial.clear();
        self.begin_op(View::Apps);
        self.apps.install_results.clear();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || apps_install_worker(&serial, items, flags))
                    .await
                    .unwrap_or_else(|_| Err(ltbox_core::i18n::tr("err_task_failed")))
            },
            |r| match r {
                Ok(done) => Message::Apps(AppsMsg::Installed(done)),
                Err(e) => Message::OperationError(e),
            },
        )
    }

    fn finish_apps_install(&mut self, done: AppsInstalled) {
        let error = done
            .connection_lost
            .then(|| self.t("err_apps_connection_lost").to_string());
        self.apps.finish_install(done);
        self.finish_apps_op(error);
    }

    /// End the running operation, reporting `error` if there is one.
    fn finish_apps_op(&mut self, error: Option<String>) {
        if let Some(error) = error {
            self.fail_op();
            self.report_operation_error(Some(View::Apps), error);
        } else {
            self.end_op();
        }
        self.flush_exec_done_log();
    }

    /// False once a poll has identified a different tablet than `serial`.
    pub(crate) fn is_current_tablet(&self, serial: &str) -> bool {
        self.last_identified_serial
            .as_deref()
            .is_none_or(|current| current == serial)
    }

    fn start_apps_scan(&mut self) -> Task<Message> {
        if self.tools_block_reason().is_some() {
            return Task::none();
        }
        let serial = self.device.serial.clone();
        if serial.is_empty() {
            self.error_msg = Some(self.t("err_no_adb_device_replug").to_string());
            return Task::none();
        }
        self.begin_op(View::Apps);
        self.apps.results.clear();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    apps_scan_worker(&serial).map(|entries| (serial, entries))
                })
                .await
                .unwrap_or_else(|_| Err(ltbox_core::i18n::tr("err_task_failed")))
            },
            |r| match r {
                Ok((serial, entries)) => Message::Apps(AppsMsg::Scanned(serial, entries)),
                Err(e) => Message::OperationError(e),
            },
        )
    }

    fn start_apps_apply(&mut self) -> Task<Message> {
        if self.tools_block_reason().is_some() {
            return Task::none();
        }
        let Some(AppsConfirm { action, packages }) = self.apps.confirm.take() else {
            return Task::none();
        };
        if self.device.serial != self.apps.serial {
            self.error_msg = Some(self.t("err_tools_other_device").to_string());
            return Task::none();
        }
        let serial = self.apps.serial.clone();
        self.setup.probed_serial.clear();
        self.begin_op(View::Apps);
        self.apps.results.clear();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || apps_apply_worker(serial, action, packages))
                    .await
                    .unwrap_or_else(|_| Err(ltbox_core::i18n::tr("err_task_failed")))
            },
            |r| match r {
                Ok(done) => Message::Apps(AppsMsg::Applied(done)),
                Err(e) => Message::OperationError(e),
            },
        )
    }

    fn finish_apps_apply(&mut self, done: AppsApplied) {
        let AppsApplied {
            serial,
            report,
            rescan,
        } = done;
        let error = match &rescan {
            None => Some(self.t("err_apps_connection_lost").to_string()),
            Some(Err(e)) => Some(e.clone()),
            Some(Ok(_)) => None,
        };
        if self.is_current_tablet(&serial) {
            // The listed states are stale now, rescanned or not.
            self.apps.entries.clear();
            self.apps.selected.clear();
            match rescan {
                Some(Ok(entries)) => self.apps.entries = entries,
                // Nothing to show: the page asks for a new scan.
                _ => self.apps.serial.clear(),
            }
        }
        self.apps.results = report.items;
        self.finish_apps_op(error);
    }
}

#[cfg(test)]
mod tests {
    use crate::device_tools_settings::DeviceToolsSettings;
    use crate::*;
    use ltbox_device::tools::packages::{PackageEntry, PackageState};

    fn entry(name: &str, state: PackageState, system: bool, bloat: bool) -> PackageEntry {
        PackageEntry {
            name: name.into(),
            state,
            system,
            protected: false,
            bloat: bloat.then_some("Bloat"),
        }
    }

    fn entries() -> Vec<PackageEntry> {
        use PackageState::*;
        let mut protected = entry("com.protected", Installed, false, false);
        protected.protected = true;
        vec![
            entry("com.bloat.on", Installed, true, true),
            entry("com.bloat.gone", Removed, true, true),
            entry("com.off", Disabled, true, false),
            entry("com.user", Installed, false, false),
            entry("com.sys", Installed, true, false),
            protected,
        ]
    }

    fn poll(app: &mut App, status: ConnectionStatus, serial: &str) {
        app.apply_observed_connection(DevicePollResult {
            status,
            serial: serial.into(),
            ..DevicePollResult::default()
        });
    }

    /// An app on the tablet "A" with a finished scan.
    fn scanned() -> App {
        let mut app = App::default();
        poll(&mut app, ConnectionStatus::Adb, "A");
        app.begin_op(View::Apps);
        drop(app.update(Message::Apps(AppsMsg::Scanned("A".into(), entries()))));
        assert!(!app.operation.is_running());
        app
    }

    fn select_all(app: &mut App) {
        app.apps.selected = app.apps.entries.iter().map(|e| e.name.clone()).collect();
    }

    #[test]
    fn a_scan_preselects_exactly_the_installed_bloat() {
        let app = scanned();
        assert_eq!(
            app.apps.selected.iter().collect::<Vec<_>>(),
            ["com.bloat.on"]
        );
    }

    #[test]
    fn a_protected_entry_cannot_be_selected() {
        let mut app = scanned();
        drop(app.update(Message::Apps(AppsMsg::Toggle("com.protected".into()))));
        assert!(!app.apps.selected.contains("com.protected"));
        drop(app.update(Message::Apps(AppsMsg::Toggle("com.user".into()))));
        assert!(app.apps.selected.contains("com.user"));
    }

    #[test]
    fn an_action_covers_only_visible_selected_entries_that_fit() {
        let mut app = scanned();
        select_all(&mut app);
        assert!(app.apps.hide_system && !app.apps.keep_data);
        // Hidden: the installed system app that is not bloat.
        assert_eq!(
            app.apps.targets(AppsAction::Remove),
            ["com.bloat.on", "com.off", "com.user"]
        );
        assert_eq!(
            app.apps.targets(AppsAction::Disable),
            ["com.bloat.on", "com.user"]
        );
        assert_eq!(
            app.apps.targets(AppsAction::Restore),
            ["com.bloat.gone", "com.off"]
        );
        app.apps.hide_system = false;
        assert!(
            app.apps
                .targets(AppsAction::Remove)
                .contains(&"com.sys".into())
        );
        for action in [AppsAction::Remove, AppsAction::Disable, AppsAction::Restore] {
            let visible: Vec<_> = app.apps.visible().collect();
            assert!(app.apps.has_target(&visible, action));
            assert!(!app.apps.has_target(&[], action));
        }
        app.apps.search = "USER".into();
        assert_eq!(app.apps.targets(AppsAction::Remove), ["com.user"]);
        app.apps.search.clear();
        app.apps.bloat_only = true;
        assert_eq!(app.apps.targets(AppsAction::Remove), ["com.bloat.on"]);
    }

    fn assert_cleared(app: &App) {
        assert!(app.apps.entries.is_empty());
        assert!(app.apps.selected.is_empty());
        assert!(app.apps.confirm.is_none());
        assert!(app.apps.serial.is_empty());
    }

    #[test]
    fn another_serial_clears_the_scan_and_the_dialog() {
        for disconnect_first in [false, true] {
            let mut app = scanned();
            drop(app.update(Message::Apps(AppsMsg::Request(AppsAction::Remove))));
            assert!(app.apps.confirm.is_some() && app.blocking_popup_open());
            if disconnect_first {
                poll(&mut app, ConnectionStatus::None, "");
                assert!(!app.apps.entries.is_empty(), "a replug keeps the scan");
            }
            poll(&mut app, ConnectionStatus::Adb, "B");
            assert_cleared(&app);
            assert!(!app.blocking_popup_open());
        }
    }

    #[test]
    fn a_late_scan_of_the_previous_device_is_dropped() {
        let mut app = scanned();
        poll(&mut app, ConnectionStatus::Adb, "B");
        app.begin_op(View::Apps);
        drop(app.update(Message::Apps(AppsMsg::Scanned("A".into(), entries()))));
        assert_cleared(&app);
    }

    #[test]
    fn confirming_for_another_serial_starts_nothing() {
        let mut app = scanned();
        drop(app.update(Message::Apps(AppsMsg::Request(AppsAction::Remove))));
        app.device.serial = "B".into();
        assert_eq!(app.update(Message::Apps(AppsMsg::Confirm)).units(), 0);
        assert!(!app.operation.is_running());
        assert!(app.apps.confirm.is_none());
        assert!(app.error_msg.is_some());
    }

    #[test]
    fn no_adb_or_a_busy_operation_blocks_scan_request_and_confirm() {
        let mut app = scanned();
        assert_eq!(app.tools_block_reason(), None);
        drop(app.update(Message::Apps(AppsMsg::Request(AppsAction::Remove))));

        app.device.connection = ConnectionStatus::Fastboot;
        assert!(app.tools_block_reason().is_some());
        assert_eq!(app.update(Message::Apps(AppsMsg::Confirm)).units(), 0);
        assert_eq!(app.update(Message::Apps(AppsMsg::Scan)).units(), 0);
        assert!(!app.operation.is_running());
        app.apps.confirm = None;
        drop(app.update(Message::Apps(AppsMsg::Request(AppsAction::Remove))));
        assert!(app.apps.confirm.is_none());

        app.device.connection = ConnectionStatus::Adb;
        drop(app.update(Message::Apps(AppsMsg::Request(AppsAction::Remove))));
        assert!(app.apps.confirm.is_some());
        app.begin_silent_op(View::Flash);
        assert!(app.tools_block_reason().is_some());
        assert_eq!(app.update(Message::Apps(AppsMsg::Confirm)).units(), 0);
        // Still refused when the handler is reached past the dispatcher gate.
        assert_eq!(app.update_apps(AppsMsg::Confirm).units(), 0);
        app.apps.confirm = None;
        assert_eq!(app.update(Message::Apps(AppsMsg::Scan)).units(), 0);
        drop(app.update(Message::Apps(AppsMsg::Request(AppsAction::Remove))));
        assert!(app.apps.confirm.is_none());
    }

    fn applied(connection_lost: bool, rescan: Option<Vec<PackageEntry>>) -> AppsApplied {
        AppsApplied {
            serial: "A".into(),
            report: ApplyReport {
                items: vec![("com.user".into(), PackageOutcome::Disabled)],
                connection_lost,
            },
            rescan: rescan.map(Ok),
        }
    }

    #[test]
    fn a_finished_action_shows_the_rescan_and_keeps_the_result() {
        let mut app = scanned();
        app.begin_op(View::Apps);
        let after = vec![entry("com.user", PackageState::Disabled, false, false)];
        drop(app.update(Message::Apps(AppsMsg::Applied(applied(
            false,
            Some(after.clone()),
        )))));
        assert!(!app.operation.is_running());
        assert_eq!(app.apps.entries, after);
        assert!(app.apps.selected.is_empty());
        assert_eq!(app.apps.results.len(), 1);
        assert!(app.error_msg.is_none());
    }

    #[test]
    fn a_lost_connection_ends_in_an_error_and_drops_the_stale_list() {
        let mut app = scanned();
        app.begin_op(View::Apps);
        drop(app.update(Message::Apps(AppsMsg::Applied(applied(true, None)))));
        assert!(!app.operation.is_running());
        assert!(app.error_msg.is_some());
        assert!(app.apps.entries.is_empty());
        assert!(app.apps.serial.is_empty(), "shown as not scanned");
        assert_eq!(app.apps.results.len(), 1);
    }

    #[test]
    fn a_lost_connection_leaves_a_finished_flash_result_alone() {
        for flash_error in [None, Some("flash failed".to_string())] {
            let mut app = scanned();
            app.operation_error = flash_error.clone();
            app.begin_op(View::Apps);
            drop(app.update(Message::Apps(AppsMsg::Applied(applied(true, None)))));
            assert!(app.error_msg.is_some());
            assert_eq!(app.operation_error, flash_error);
            app.begin_op(View::Apps);
            drop(app.update(Message::Apps(AppsMsg::Installed(installed(true)))));
            assert!(app.error_msg.is_some());
            assert_eq!(app.operation_error, flash_error);
        }
    }

    #[test]
    fn a_failed_rescan_shows_as_not_scanned() {
        let mut app = scanned();
        app.begin_op(View::Apps);
        let mut done = applied(false, None);
        done.rescan = Some(Err("boom".into()));
        drop(app.update(Message::Apps(AppsMsg::Applied(done))));
        assert!(app.apps.entries.is_empty());
        assert!(app.apps.serial.is_empty());
    }

    #[test]
    fn another_polled_serial_disables_the_actions_with_a_reason() {
        let mut app = scanned();
        assert_eq!(app.apps_action_block_reason(), None);
        app.device.serial = "B".into();
        assert_eq!(app.tools_block_reason(), None);
        assert_eq!(
            app.apps_action_block_reason().as_deref(),
            Some(app.t("err_tools_other_device"))
        );
        drop(app.update(Message::Apps(AppsMsg::Request(AppsAction::Remove))));
        assert!(app.apps.confirm.is_none());
    }

    #[test]
    fn an_empty_failure_is_shown_as_no_reason_given() {
        let _app = App::default(); // installs the translator
        let reason = ltbox_core::i18n::tr("apps_no_reason");
        for why in ["", " ; \n"] {
            let shown = outcome_text(&PackageOutcome::Failed(why.into()));
            assert!(shown.contains(&reason), "{shown:?}");
        }
        assert!(outcome_text(&PackageOutcome::Failed("boom".into())).contains("boom"));
    }

    fn on_apps_page() -> App {
        let mut app = scanned();
        app.current_view = View::Apps;
        app.apps.tab = AppsTab::Remove;
        app
    }

    fn new_file(dir: &std::path::Path, name: &str) -> String {
        let path = dir.join(name);
        std::fs::write(&path, "").unwrap();
        path.display().to_string()
    }

    fn drop_file(app: &mut App, path: &str) {
        drop(app.update(Message::FilesDropped(path.into())));
    }

    #[test]
    fn a_dropped_package_joins_the_queue_once_and_opens_the_install_tab() {
        let mut app = on_apps_page();
        let dir = tempfile::tempdir().unwrap();
        let files = ["a.APK", "b.xapk", "c.Apks", "d.apkm"].map(|name| new_file(dir.path(), name));
        for file in &files {
            app.apps.tab = AppsTab::Remove;
            drop_file(&mut app, file);
            drop_file(&mut app, file);
            assert_eq!(app.apps.tab, AppsTab::Install, "{file}");
        }
        assert_eq!(app.apps.queue, files.map(std::path::PathBuf::from));
    }

    #[test]
    fn drops_are_ignored_for_other_files_pages_and_busy_states() {
        let mut app = on_apps_page();
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.zip", "apk", "a.apk.txt"] {
            drop_file(&mut app, &new_file(dir.path(), name));
        }
        // Neither a folder with a package's name nor a path with nothing there.
        let folder = dir.path().join("x.apk");
        std::fs::create_dir(&folder).unwrap();
        drop_file(&mut app, &folder.display().to_string());
        drop_file(&mut app, "gone.apk");
        let apk = new_file(dir.path(), "a.apk");
        app.current_view = View::Dashboard;
        drop_file(&mut app, &apk);
        app.current_view = View::Apps;
        drop(app.update(Message::Apps(AppsMsg::Request(AppsAction::Remove))));
        drop_file(&mut app, &apk);
        app.apps.confirm = None;
        app.begin_silent_op(View::Flash);
        drop_file(&mut app, &apk);
        // Also when the handler is reached past the dispatcher gate.
        drop(app.drop_apps_file(apk.into()));
        assert!(app.apps.queue.is_empty());
        assert_eq!(app.apps.tab, AppsTab::Remove);
    }

    #[test]
    fn a_removal_that_takes_a_user_app_says_it_cannot_be_restored() {
        let mut app = on_apps_page();
        app.apps.entries = vec![
            entry("com.sys", PackageState::Installed, true, false),
            entry("com.user", PackageState::Installed, false, false),
        ];
        let remove = PackageAction::Remove { keep_data: true };
        let note = app.t("apps_confirm_no_restore").to_string();
        for (action, packages, shown) in [
            (remove, &["com.sys"][..], false),
            (remove, &["com.sys", "com.user"][..], true),
            (PackageAction::Disable, &["com.user"][..], false),
        ] {
            let confirm = AppsConfirm {
                action,
                packages: packages.iter().map(|p| p.to_string()).collect(),
            };
            assert_eq!(
                app.apps_no_restore_note(&confirm),
                shown.then(|| note.clone()),
                "{action:?} {packages:?}"
            );
        }
    }

    #[test]
    fn an_apps_install_or_apply_makes_the_setup_list_be_read_again() {
        for install in [true, false] {
            for failed in [false, true] {
                let mut app = on_apps_page();
                app.setup.probed_serial = "A".into();
                if install {
                    app.apps.queue = vec!["a.apk".into()];
                    drop(app.update(Message::Apps(AppsMsg::InstallFiles)));
                } else {
                    select_all(&mut app);
                    drop(app.update(Message::Apps(AppsMsg::Request(AppsAction::Disable))));
                    drop(app.update(Message::Apps(AppsMsg::Confirm)));
                }
                assert!(app.operation.is_running(), "install: {install}");
                if failed {
                    drop(app.update(Message::OperationError("boom".into())));
                } else if install {
                    drop(app.update(Message::Apps(AppsMsg::Installed(installed(false)))));
                } else {
                    let done = applied(false, Some(Vec::new()));
                    drop(app.update(Message::Apps(AppsMsg::Applied(done))));
                }
                assert!(!app.operation.is_running());
                assert!(
                    app.setup.probed_serial.is_empty(),
                    "install: {install}, failed: {failed}"
                );
            }
        }
    }

    #[test]
    fn without_a_serial_no_tablet_is_reported_connected() {
        for message in [AppsMsg::Scan, AppsMsg::InstallFiles] {
            let mut app = on_apps_page();
            app.device.serial.clear();
            app.apps.queue = vec!["a.apk".into()];
            drop(app.update(Message::Apps(message)));
            assert!(!app.operation.is_running());
            let want = app.t("err_no_adb_device_replug").to_string();
            assert_eq!(app.error_msg, Some(want));
        }
    }

    #[test]
    fn the_busy_message_of_a_device_tool_says_it_cannot_be_cancelled() {
        for (view, told) in [
            (View::Setup, true),
            (View::Apps, true),
            (View::Flash, false),
        ] {
            let mut app = App::default();
            app.begin_silent_op(view);
            let note = app.t("busy_no_cancel").to_string();
            let body = app.busy_body_override();
            assert_eq!(
                body.is_some_and(|body| body.ends_with(&note)),
                told,
                "{view:?}"
            );
        }
    }

    #[test]
    fn install_options_start_as_replace_only_and_unsaved_ones_start_off() {
        let flags = AppsState::new(&Default::default()).flags;
        assert_eq!(
            flags,
            InstallFlags {
                replace: true,
                ..InstallFlags::default()
            }
        );
        let saved = DeviceToolsSettings {
            apps_replace: false,
            apps_grant: true,
            ..DeviceToolsSettings::default()
        };
        let flags = AppsState::new(&saved).flags;
        assert!(!flags.replace && flags.grant && !flags.downgrade && !flags.test);

        let mut app = App::default();
        for msg in [
            AppsMsg::Downgrade(true),
            AppsMsg::TestOnly(true),
            AppsMsg::Grant(true),
        ] {
            drop(app.update(Message::Apps(msg)));
        }
        assert!(app.apps.flags.downgrade && app.apps.flags.test);
        let kept = AppsState::new(&app.device_tools_settings()).flags;
        assert!(kept.grant && !kept.downgrade && !kept.test);
    }

    fn kit_app(name: &str) -> KitApp {
        KitApp {
            name: name.into(),
            apks: vec![format!("{name}/base.apk").into()],
        }
    }

    #[test]
    fn a_kit_reload_keeps_the_ticks_of_apps_still_there() {
        let mut app = App::default();
        app.apps.ticked = ["gone", "stays"].map(String::from).into();
        drop(app.update(Message::Apps(AppsMsg::KitLoaded(vec![kit_app("stays")]))));
        assert_eq!(app.apps.ticked.iter().collect::<Vec<_>>(), ["stays"]);
        drop(app.update(Message::Apps(AppsMsg::ToggleKit("stays".into()))));
        assert!(app.apps.ticked.is_empty());
        drop(app.update(Message::Apps(AppsMsg::ToggleKit("gone".into()))));
        assert!(app.apps.ticked.is_empty());
    }

    #[test]
    fn an_install_needs_adb_an_idle_app_and_something_to_install() {
        let mut app = scanned();
        for msg in [AppsMsg::InstallKit, AppsMsg::InstallFiles] {
            assert_eq!(app.update(Message::Apps(msg)).units(), 0);
            assert!(!app.operation.is_running());
        }
        app.apps.queue.push("a.apk".into());
        app.device.connection = ConnectionStatus::Fastboot;
        assert_eq!(app.update(Message::Apps(AppsMsg::InstallFiles)).units(), 0);
        assert!(!app.operation.is_running());

        app.device.connection = ConnectionStatus::Adb;
        drop(app.update(Message::Apps(AppsMsg::InstallFiles)));
        assert!(app.operation.is_running());
        assert_eq!(app.update_apps(AppsMsg::InstallFiles).units(), 0);
    }

    fn installed(connection_lost: bool) -> AppsInstalled {
        use InstallOutcome::*;
        let file = |name: &str| InstallItem::File(name.into());
        AppsInstalled {
            items: vec![
                file("ok.apk"),
                file("bad.apk"),
                InstallItem::Kit(kit_app("zalo")),
                InstallItem::Kit(kit_app("chrome")),
                file("late.apk"),
            ],
            results: vec![
                ("ok.apk".into(), Done),
                ("bad.apk".into(), Failed("no".into())),
                ("zalo".into(), Done),
                ("chrome".into(), NotRun),
                ("late.apk".into(), NotRun),
            ],
            connection_lost,
        }
    }

    #[test]
    fn a_finished_install_keeps_what_did_not_install_and_drops_the_scan() {
        for connection_lost in [false, true] {
            let mut app = scanned();
            app.apps.queue = ["ok.apk", "bad.apk", "late.apk", "added.apk"]
                .map(std::path::PathBuf::from)
                .into();
            app.apps.ticked = ["zalo", "chrome"].map(String::from).into();
            app.begin_op(View::Apps);
            drop(app.update(Message::Apps(AppsMsg::Installed(installed(
                connection_lost,
            )))));
            assert!(!app.operation.is_running());
            assert_eq!(
                app.apps.queue,
                ["bad.apk", "late.apk", "added.apk"].map(std::path::PathBuf::from)
            );
            assert_eq!(app.apps.ticked.iter().collect::<Vec<_>>(), ["chrome"]);
            assert_eq!(app.apps.install_results.len(), 5);
            assert_cleared(&app);
            assert_eq!(app.error_msg.is_some(), connection_lost);
        }
    }
}
