//! Setup-page handler: probe, choices, confirm and run.

use crate::*;
use iced::Task;

impl App {
    /// Why no step can be run, if none can.
    pub(crate) fn setup_block_reason(&self) -> Option<String> {
        // Without a serial the worker could not tell the shown tablet from another.
        self.tools_block_reason().or_else(|| {
            self.device
                .serial
                .is_empty()
                .then(|| self.t("mirror_reason_no_serial").to_string())
        })
    }

    pub(crate) fn setup_needs_probe(&self) -> bool {
        self.current_view == View::Setup
            && self.setup_block_reason().is_none()
            && self.setup.confirm.is_none()
            && self.device.serial != self.setup.probed_serial
    }

    pub(crate) fn setup_probe_task(&self) -> Task<Message> {
        if self.setup_needs_probe() {
            Task::done(Message::Setup(SetupMsg::Probe))
        } else {
            Task::none()
        }
    }

    pub(crate) fn update_setup(&mut self, msg: SetupMsg) -> Task<Message> {
        match msg {
            SetupMsg::Toggle(step) => self.setup.toggle(step),
            SetupMsg::Rate(hz) => self.setup.rate = hz,
            SetupMsg::Lock(on) => self.setup.lock_refresh = on,
            SetupMsg::Locale(locale) => self.setup.set_locale(locale),
            SetupMsg::CustomLocale(tag) => self.setup.custom_locale = tag,
            SetupMsg::PersistLocale(on) => self.setup.persist_locale = on,
            SetupMsg::Probe => return self.start_setup_probe(),
            SetupMsg::Probed(probe) => {
                self.finish_setup_probe(probe);
                return Task::none();
            }
            SetupMsg::Request(step) => {
                self.request_setup(step);
                return Task::none();
            }
            SetupMsg::Dismiss => {
                self.setup.confirm = None;
                return Task::none();
            }
            SetupMsg::Confirm => return self.start_setup_run(),
            SetupMsg::Finished(done) => {
                self.finish_setup_run(done);
                return Task::none();
            }
        }
        self.persist_settings();
        Task::none()
    }

    fn start_setup_probe(&mut self) -> Task<Message> {
        if !self.setup_needs_probe() {
            return Task::none();
        }
        let serial = self.device.serial.clone();
        self.setup.probed_serial.clone_from(&serial);
        self.setup.probe_failed = false;
        self.setup.probing = true;
        // A probe is not the user's doing: what the last operation reported
        // stays up.
        let error = self.error_msg.take();
        self.begin_silent_op(View::Setup);
        self.error_msg = error;
        Task::perform(
            async move {
                let worker_serial = serial.clone();
                let result =
                    tokio::task::spawn_blocking(move || setup_probe_worker(&worker_serial))
                        .await
                        .unwrap_or_else(|_| Err(ltbox_core::i18n::tr("err_task_failed")));
                SetupProbe { serial, result }
            },
            |probe| Message::Setup(SetupMsg::Probed(probe)),
        )
    }

    fn finish_setup_probe(&mut self, probe: SetupProbe) {
        self.setup.probing = false;
        let current = self.is_current_tablet(&probe.serial);
        // Retried on the next visit, not on every poll.
        match probe.result {
            Ok(device) => {
                self.end_op();
                if current {
                    self.setup.probe_failed = device.bloat.is_err();
                    self.setup.rates = device.rates;
                    self.setup.bloat = Some(device.bloat);
                    self.setup.user_bloat = device.user_bloat;
                }
            }
            Err(error) => {
                self.fail_op();
                if current {
                    self.setup.probe_failed = true;
                    self.report_operation_error(Some(View::Setup), error);
                }
            }
        }
        self.flush_exec_done_log();
    }

    /// Open the confirm dialog for one step, or for the ticked ones.
    fn request_setup(&mut self, step: Option<SetupStep>) {
        if self.setup_block_reason().is_some() {
            return;
        }
        let steps = match step {
            Some(step) => [step].into(),
            None => self.setup.ticked.clone(),
        };
        if self.setup.can_run(&steps) {
            self.setup.confirm = Some(SetupConfirm {
                serial: self.device.serial.clone(),
                steps,
                junk: match &self.setup.bloat {
                    Some(Ok(apps)) => Some(apps.iter().map(|app| app.package.clone()).collect()),
                    _ => None,
                },
            });
        }
    }

    fn start_setup_run(&mut self) -> Task<Message> {
        if self.tools_block_reason().is_some() {
            return Task::none();
        }
        let Some(SetupConfirm {
            serial,
            steps,
            junk,
        }) = self.setup.confirm.take()
        else {
            return Task::none();
        };
        if self.device.serial != serial {
            self.error_msg = Some(self.t("err_tools_tablet_changed").to_string());
            return Task::none();
        }
        for step in &steps {
            self.setup.outcomes.remove(step);
        }
        let downloads = ltbox_core::app_paths::auto_output_root().join("downloads");
        let plan = self.setup.plan(steps, junk, downloads);
        // The run changes what is installed: read the list again after it.
        self.setup.probed_serial.clear();
        self.begin_op(View::Setup);
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || setup_run_worker(serial, plan))
                    .await
                    .unwrap_or_else(|_| Err(ltbox_core::i18n::tr("err_task_failed")))
            },
            |r| match r {
                Ok(done) => Message::Setup(SetupMsg::Finished(done)),
                Err(e) => Message::OperationError(e),
            },
        )
    }

    fn finish_setup_run(&mut self, done: SetupRun) {
        if self.is_current_tablet(&done.serial) {
            self.setup.finish(done.outcomes);
        }
        if done.connection_lost {
            self.fail_op();
            let error = self.t("err_apps_connection_lost").to_string();
            self.report_operation_error(Some(View::Setup), error);
        } else {
            self.end_op();
        }
        self.flush_exec_done_log();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::device_tools_settings::DeviceToolsSettings;
    use crate::settings_store::PersistedSettings;
    use crate::*;
    use ltbox_core::i18n::tr;
    use ltbox_device::tools::install::KitApp;

    use SetupStep::{Debloat, Laban, Language, Play, Refresh, Time};

    const ALL: [SetupStep; 6] = [Debloat, Time, Refresh, Play, Laban, Language];

    fn poll(app: &mut App, status: ConnectionStatus, serial: &str) {
        app.apply_observed_connection(DevicePollResult {
            status,
            serial: serial.into(),
            ..DevicePollResult::default()
        });
    }

    fn connected() -> App {
        let mut app = App::default();
        poll(&mut app, ConnectionStatus::Adb, "A");
        app
    }

    fn send(app: &mut App, msg: SetupMsg) -> usize {
        app.update(Message::Setup(msg)).units()
    }

    fn confirm_steps(app: &App) -> Vec<SetupStep> {
        app.setup
            .confirm
            .as_ref()
            .map(|c| c.steps.iter().copied().collect())
            .unwrap_or_default()
    }

    fn junk_app(package: &str) -> JunkApp {
        JunkApp {
            package: package.into(),
            shown: format!("Junk ({package})"),
        }
    }

    fn probed(serial: &str) -> SetupMsg {
        SetupMsg::Probed(SetupProbe {
            serial: serial.into(),
            result: Ok(SetupDevice {
                rates: vec![144, 120, 60],
                bloat: Ok(vec![junk_app("com.zui.game")]),
                user_bloat: false,
            }),
        })
    }

    #[test]
    fn a_junk_step_that_takes_a_user_app_says_it_cannot_be_restored() {
        let note = |step: SetupStep, bloat: Result<Vec<JunkApp>, String>, user_bloat: bool| {
            let mut app = connected();
            app.current_view = View::Setup;
            send(&mut app, SetupMsg::Probe);
            send(
                &mut app,
                SetupMsg::Probed(SetupProbe {
                    serial: "A".into(),
                    result: Ok(SetupDevice {
                        rates: vec![60],
                        bloat,
                        user_bloat,
                    }),
                }),
            );
            send(&mut app, SetupMsg::Request(Some(step)));
            let confirm = app.setup.confirm.as_ref().unwrap();
            let shown = app.setup_no_restore_note(confirm);
            assert!(
                shown
                    .as_deref()
                    .is_none_or(|n| n == app.t("apps_confirm_no_restore"))
            );
            shown.is_some()
        };
        let junk = || Ok(vec![junk_app("com.junk")]);
        assert!(note(Debloat, junk(), true));
        assert!(!note(Debloat, junk(), false));
        assert!(!note(Time, junk(), true));
        // An unread list removes nothing.
        assert!(!note(Debloat, Err("boom".into()), false));
    }

    #[test]
    fn the_confirmation_takes_the_listed_packages_with_it() {
        let mut app = connected();
        app.current_view = View::Setup;
        send(&mut app, SetupMsg::Request(Some(Debloat)));
        assert_eq!(app.setup.confirm.as_ref().unwrap().junk, None, "unread");
        send(&mut app, SetupMsg::Dismiss);

        send(&mut app, SetupMsg::Probe);
        send(&mut app, probed("A"));
        send(&mut app, SetupMsg::Request(Some(Debloat)));
        let junk = app.setup.confirm.as_ref().unwrap().junk.clone();
        assert_eq!(junk, Some(["com.zui.game".to_string()].into()));
    }

    #[test]
    fn a_setup_run_makes_the_list_be_read_again() {
        for failed in [false, true] {
            let mut app = connected();
            app.current_view = View::Setup;
            send(&mut app, SetupMsg::Probe);
            send(&mut app, probed("A"));
            assert!(!app.setup_needs_probe());
            send(&mut app, SetupMsg::Request(Some(Debloat)));
            send(&mut app, SetupMsg::Confirm);
            assert!(app.operation.is_running());
            if failed {
                drop(app.update(Message::OperationError("boom".into())));
            } else {
                send(
                    &mut app,
                    finished(&[(Debloat, StepOutcome::Done("1".into()))], false),
                );
            }
            assert!(app.setup.probed_serial.is_empty(), "failed: {failed}");
            assert!(app.setup_needs_probe());
            // Reading it again keeps what the run reported.
            let error = app.error_msg.clone();
            assert_eq!(error.is_some(), failed);
            send(&mut app, SetupMsg::Probe);
            assert_eq!(app.error_msg, error);
        }
    }

    #[test]
    fn all_six_steps_start_ticked_and_the_choices_survive_a_restart() {
        let state = SetupState::new(&DeviceToolsSettings::default());
        assert_eq!(state.ticked.iter().copied().collect::<Vec<_>>(), ALL);
        assert_eq!(
            (state.rate, state.lock_refresh, state.locale_tag()),
            (165, false, "vi-VNzhzhzh")
        );
        assert!(!state.persist_locale);

        let mut app = App::default();
        for msg in [
            SetupMsg::Toggle(Time),
            SetupMsg::Toggle(Laban),
            SetupMsg::Rate(90),
            SetupMsg::Lock(true),
            SetupMsg::Locale(SetupLocale::Preset("en-US")),
            SetupMsg::PersistLocale(true),
        ] {
            send(&mut app, msg);
        }
        let saved = PersistedSettings {
            device_tools: app.device_tools_settings(),
            ..PersistedSettings::default()
        };
        let saved: PersistedSettings =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        let state = SetupState::new(&saved.device_tools);
        assert_eq!(
            state.ticked.iter().copied().collect::<Vec<_>>(),
            [Debloat, Refresh, Play, Language]
        );
        assert_eq!(
            (state.rate, state.lock_refresh, state.locale_tag()),
            (90, true, "en-US")
        );
        assert!(state.persist_locale);

        send(&mut app, SetupMsg::Locale(SetupLocale::Custom));
        send(&mut app, SetupMsg::CustomLocale(" fr-FR ".into()));
        let state = SetupState::new(&app.device_tools_settings());
        assert_eq!(state.locale_tag(), "fr-FR");
    }

    #[test]
    fn running_one_step_plans_only_it_and_selected_plans_the_ticked_ones() {
        let mut app = connected();
        send(&mut app, SetupMsg::Request(Some(Refresh)));
        assert_eq!(confirm_steps(&app), [Refresh]);
        assert!(app.blocking_popup_open());
        send(&mut app, SetupMsg::Dismiss);
        assert!(app.setup.confirm.is_none() && !app.blocking_popup_open());

        // An unticked step can still be run on its own.
        send(&mut app, SetupMsg::Toggle(Time));
        send(&mut app, SetupMsg::Request(Some(Time)));
        assert_eq!(confirm_steps(&app), [Time]);
        send(&mut app, SetupMsg::Dismiss);

        send(&mut app, SetupMsg::Request(None));
        assert_eq!(
            confirm_steps(&app),
            [Debloat, Refresh, Play, Laban, Language]
        );
        send(&mut app, SetupMsg::Dismiss);

        for step in [Debloat, Refresh, Play, Laban, Language] {
            send(&mut app, SetupMsg::Toggle(step));
        }
        assert!(!app.setup.can_run(&app.setup.ticked));
        send(&mut app, SetupMsg::Request(None));
        assert!(app.setup.confirm.is_none());
    }

    #[test]
    fn a_plan_carries_the_choices_and_the_labankey_kit_folder() {
        let mut app = connected();
        send(&mut app, SetupMsg::Lock(true));
        send(&mut app, probed("A"));
        let kit = |name: &str| KitApp {
            name: name.into(),
            apks: vec![format!("{name}/base.apk").into()],
        };
        let mut plan = app
            .setup
            .plan([Refresh].into(), None, PathBuf::from("downloads"));
        assert_eq!(plan.steps.iter().copied().collect::<Vec<_>>(), [Refresh]);
        // The saved 165 Hz is not listed, so the highest listed rate runs.
        assert_eq!((plan.refresh_hz, plan.lock_refresh), (144, true));
        assert_eq!(plan.locale, "vi-VNzhzhzh");
        assert_eq!(plan.downloads, PathBuf::from("downloads"));

        add_laban_kit(&mut plan, vec![kit("Zalo"), kit("LabanKey")]);
        assert_eq!(
            plan.laban_kit.unwrap().apks,
            [PathBuf::from("LabanKey/base.apk")]
        );
    }

    #[test]
    fn an_invalid_custom_locale_blocks_language_and_nothing_else() {
        let mut app = connected();
        send(&mut app, SetupMsg::Locale(SetupLocale::Custom));
        for bad in ["", "vi VN", "vi;reboot"] {
            send(&mut app, SetupMsg::CustomLocale(bad.into()));
            assert!(app.setup.locale_error(), "{bad:?}");
            for request in [Some(Language), None] {
                send(&mut app, SetupMsg::Request(request));
                assert!(app.setup.confirm.is_none(), "{bad:?}");
            }
            send(&mut app, SetupMsg::Request(Some(Time)));
            assert_eq!(confirm_steps(&app), [Time]);
            send(&mut app, SetupMsg::Dismiss);
        }
        send(&mut app, SetupMsg::CustomLocale("vi-VN,en-US".into()));
        assert!(!app.setup.locale_error());
        send(&mut app, SetupMsg::Request(Some(Language)));
        assert_eq!(confirm_steps(&app), [Language]);
    }

    #[test]
    fn entering_the_page_probes_once_per_serial() {
        let mut app = connected();
        assert!(!app.setup_needs_probe(), "not on the page");
        assert!(app.update(Message::Navigate(View::Setup)).units() > 0);
        assert!(app.setup_needs_probe());
        send(&mut app, SetupMsg::Probe);
        assert!(app.operation.is_running());
        assert_eq!(app.operation.view(), Some(View::Setup));
        send(&mut app, probed("A"));
        assert!(!app.operation.is_running());
        assert_eq!(app.setup.rates, [144, 120, 60]);
        assert!(!app.setup_needs_probe());
        assert_eq!(app.update(Message::Navigate(View::Setup)).units(), 0);
        assert_eq!(send(&mut app, SetupMsg::Probe), 0);
        assert!(!app.operation.is_running());

        poll(&mut app, ConnectionStatus::None, "");
        poll(&mut app, ConnectionStatus::Adb, "A");
        assert!(!app.setup_needs_probe(), "a replug keeps the probe");

        poll(&mut app, ConnectionStatus::Adb, "B");
        assert!(app.setup.rates.is_empty() && app.setup.bloat.is_none());
        assert!(app.setup_needs_probe());
    }

    #[test]
    fn a_failed_probe_waits_for_the_next_visit() {
        let mut app = connected();
        app.current_view = View::Setup;
        send(&mut app, SetupMsg::Probe);
        send(
            &mut app,
            SetupMsg::Probed(SetupProbe {
                serial: "A".into(),
                result: Err("boom".into()),
            }),
        );
        assert!(!app.operation.is_running());
        assert!(app.error_msg.is_some() && app.operation_error.is_none());
        assert!(!app.setup_needs_probe());
        drop(app.update(Message::Navigate(View::Setup)));
        assert!(app.setup_needs_probe());
    }

    #[test]
    fn a_late_probe_of_the_previous_tablet_is_dropped() {
        let mut app = connected();
        app.current_view = View::Setup;
        send(&mut app, SetupMsg::Probe);
        poll(&mut app, ConnectionStatus::Adb, "B");
        send(&mut app, probed("A"));
        assert!(app.setup.rates.is_empty() && app.setup.bloat.is_none());
    }

    #[test]
    fn a_saved_rate_the_tablet_does_not_list_falls_back_to_its_highest() {
        let mut app = connected();
        assert_eq!(app.setup.effective_rate(), 165);
        send(&mut app, probed("A"));
        assert_eq!(app.setup.effective_rate(), 144);
        assert_eq!(app.device_tools_settings().setup_rate, 165, "still saved");
        send(&mut app, SetupMsg::Rate(60));
        assert_eq!(app.setup.effective_rate(), 60);
    }

    #[test]
    fn confirm_runs_only_on_the_shown_tablet_and_only_when_idle() {
        let mut app = connected();
        send(&mut app, SetupMsg::Request(None));
        app.begin_silent_op(View::Flash);
        assert_eq!(send(&mut app, SetupMsg::Confirm), 0);
        assert_eq!(app.update_setup(SetupMsg::Confirm).units(), 0);
        assert_eq!(app.operation.view(), Some(View::Flash));
        app.end_op();

        app.device.connection = ConnectionStatus::Fastboot;
        assert_eq!(send(&mut app, SetupMsg::Confirm), 0);
        assert!(!app.operation.is_running());

        app.device.connection = ConnectionStatus::Adb;
        app.device.serial = "B".into();
        assert_eq!(send(&mut app, SetupMsg::Confirm), 0);
        assert!(!app.operation.is_running());
        assert!(app.setup.confirm.is_none() && app.error_msg.is_some());

        app.device.serial = "A".into();
        send(&mut app, SetupMsg::Request(None));
        assert!(send(&mut app, SetupMsg::Confirm) > 0);
        assert_eq!(app.operation.view(), Some(View::Setup));
        assert!(app.setup.confirm.is_none());
    }

    #[test]
    fn another_tablet_closes_the_dialog() {
        let mut app = connected();
        send(&mut app, SetupMsg::Request(None));
        poll(&mut app, ConnectionStatus::Adb, "B");
        assert!(app.setup.confirm.is_none() && !app.blocking_popup_open());
    }

    fn finished(outcomes: &[(SetupStep, StepOutcome)], connection_lost: bool) -> SetupMsg {
        SetupMsg::Finished(SetupRun {
            serial: "A".into(),
            outcomes: outcomes.to_vec(),
            connection_lost,
        })
    }

    #[test]
    fn outcomes_stay_per_step_and_the_play_reminder_needs_done() {
        let done = |s: &str| StepOutcome::Done(s.into());
        let mut app = connected();
        send(&mut app, probed("A"));
        assert!(!app.setup.play_reminder());

        app.begin_op(View::Setup);
        send(
            &mut app,
            finished(
                &[
                    (Debloat, done("1")),
                    (Play, StepOutcome::Failed("no".into())),
                ],
                false,
            ),
        );
        assert!(!app.operation.is_running());
        assert!(!app.setup.play_reminder());
        assert_eq!(app.setup.bloat, Some(Ok(Vec::new())), "nothing is left");

        app.begin_op(View::Setup);
        send(&mut app, finished(&[(Play, done("42.1"))], false));
        assert!(app.setup.play_reminder());
        assert_eq!(app.setup.outcomes.get(&Debloat), Some(&done("1")));
        assert!(app.error_msg.is_none());
    }

    #[test]
    fn a_lost_connection_is_reported_without_touching_the_flash_result() {
        let mut app = connected();
        app.operation_error = Some("flash failed".into());
        app.begin_op(View::Setup);
        send(&mut app, finished(&[(Time, StepOutcome::NotRun)], true));
        assert!(!app.operation.is_running());
        assert_eq!(app.error_msg, Some(tr("err_apps_connection_lost")));
        assert_eq!(app.operation_error.as_deref(), Some("flash failed"));
        assert_eq!(app.setup.outcomes.get(&Time), Some(&StepOutcome::NotRun));
    }

    #[test]
    fn a_setup_run_leaves_the_result_pages_alone() {
        assert!(View::Setup.is_device_tool());
        let mut app = connected();
        app.operation_error = Some("flash failed".into());
        app.begin_op(View::Setup);
        assert!(app.operation.is_running() && !app.operation.result_running());
        app.end_op();
        assert_eq!(app.operation_error.as_deref(), Some("flash failed"));
    }

    fn failed_probe(serial: &str) -> SetupMsg {
        SetupMsg::Probed(SetupProbe {
            serial: serial.into(),
            result: Err("boom".into()),
        })
    }

    #[test]
    fn a_failed_probe_of_the_previous_tablet_raises_nothing() {
        let mut app = connected();
        app.current_view = View::Setup;
        send(&mut app, SetupMsg::Probe);
        poll(&mut app, ConnectionStatus::Adb, "B");
        send(&mut app, failed_probe("A"));
        assert!(!app.operation.is_running());
        assert_eq!(app.error_msg, None);
        assert!(app.setup_needs_probe());
    }

    #[test]
    fn an_unreadable_app_list_is_read_again_on_the_next_visit() {
        let mut app = connected();
        app.current_view = View::Setup;
        send(&mut app, SetupMsg::Probe);
        send(
            &mut app,
            SetupMsg::Probed(SetupProbe {
                serial: "A".into(),
                result: Ok(SetupDevice {
                    rates: vec![60],
                    bloat: Err("boom".into()),
                    user_bloat: false,
                }),
            }),
        );
        assert!(!app.setup_needs_probe(), "not on every poll");
        drop(app.update(Message::Navigate(View::Setup)));
        assert!(app.setup_needs_probe());
    }

    #[test]
    fn no_probe_starts_under_the_confirm_dialog() {
        let mut app = connected();
        app.current_view = View::Setup;
        send(&mut app, SetupMsg::Request(None));
        assert!(app.setup.confirm.is_some());
        assert!(!app.setup_needs_probe());
        assert_eq!(send(&mut app, SetupMsg::Probe), 0);
        assert!(!app.operation.is_running());
        send(&mut app, SetupMsg::Dismiss);
        assert!(app.setup_needs_probe());
    }

    #[test]
    fn a_device_poll_starts_the_probe() {
        let mut app = connected();
        app.startup_disclaimer_open = false;
        app.current_view = View::Setup;
        let polled = app.update(Message::DevicePolled(DevicePollResult {
            status: ConnectionStatus::Adb,
            serial: "A".into(),
            ..DevicePollResult::default()
        }));
        assert!(polled.units() > 0);
    }

    #[test]
    fn a_probe_shows_that_it_is_reading_and_no_older_line() {
        let mut app = connected();
        app.current_view = View::Setup;
        app.log_push("[Flash] earlier work");
        let unread = app.setup_bloat_note();
        assert_eq!(unread.as_deref(), Some(app.t("setup_bloat_unread")));
        send(&mut app, SetupMsg::Probe);
        assert_eq!(app.setup_footer_line(), None);
        let reading = app.setup_bloat_note();
        assert_eq!(reading.as_deref(), Some(app.t("setup_bloat_reading")));
        // Nor the last failure, while a revisit reads again.
        app.setup.bloat = Some(Err("boom".into()));
        assert_eq!(app.setup_bloat_note(), reading);
        send(&mut app, probed("A"));
        assert_eq!(app.setup_bloat_note(), None);
    }

    #[test]
    fn the_press_install_line_stays_until_its_step_reports() {
        let mut app = connected();
        app.begin_op(View::Setup);
        let press = format!("[Setup] {}", tr("setup_laban_press_install"));
        app.log_push(press.clone());
        app.log_push("The operation is still running.");
        assert_eq!(app.setup_footer_line(), Some(press.as_str()));
        app.log_push("[Setup] Laban Key keyboard: Done");
        app.log_push("later");
        assert_eq!(app.setup_footer_line(), Some("later"));
    }

    #[test]
    fn the_run_dialog_shows_on_every_page_but_setup() {
        let mut app = connected();
        app.current_view = View::Setup;
        send(&mut app, SetupMsg::Request(None));
        send(&mut app, SetupMsg::Confirm);
        assert!(!app.should_show_busy_progress_dialog());
        for view in [View::Flash, View::Root, View::Advanced, View::Apps] {
            drop(app.update(Message::Navigate(view)));
            assert!(app.should_show_busy_progress_dialog(), "{view:?}");
        }
        // A finished result on that page does not stand in for this run.
        app.current_view = View::Flash;
        app.flash.set_step(FlashStep::Flash);
        assert!(app.current_view_has_inline_exec_surface());
        assert!(app.should_show_busy_progress_dialog());

        drop(app.update(Message::Navigate(View::Setup)));
        assert_eq!(app.current_view, View::Setup);
        assert!(!app.should_show_busy_progress_dialog());
    }

    #[test]
    fn the_restart_note_and_the_locale_reason_show_only_when_they_apply() {
        let mut app = connected();
        for step in ALL {
            send(&mut app, SetupMsg::Request(Some(step)));
            let confirm = app.setup.confirm.take().unwrap();
            let note = app.setup_confirm_note(&confirm);
            assert_eq!(note.is_some(), step == Language, "{step:?}");
        }
        assert_eq!(app.setup_locale_reason(), None);
        send(&mut app, SetupMsg::Locale(SetupLocale::Custom));
        send(&mut app, SetupMsg::CustomLocale("vi VN".into()));
        let reason = app.setup_locale_reason();
        assert_eq!(reason.as_deref(), Some(app.t("setup_locale_rule")));
        send(&mut app, SetupMsg::CustomLocale("vi-VN".into()));
        assert_eq!(app.setup_locale_reason(), None);
    }

    #[test]
    fn a_changed_tablet_at_confirm_does_not_ask_for_a_scan() {
        let mut app = connected();
        send(&mut app, SetupMsg::Request(None));
        app.device.serial = "B".into();
        send(&mut app, SetupMsg::Confirm);
        assert_eq!(
            app.error_msg.as_deref(),
            Some(app.t("err_tools_tablet_changed"))
        );
    }
}
