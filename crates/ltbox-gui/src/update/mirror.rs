//! Mirror-page handler: options, and the lifecycle of one session.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::*;
use iced::Task;
use ltbox_core::tr_args;

impl App {
    /// Why mirroring cannot start, if it cannot.
    pub(crate) fn mirror_block_reason(&self) -> Option<String> {
        // Without a serial the worker could not tell the shown tablet from another.
        self.tools_block_reason().or_else(|| {
            self.device
                .serial
                .is_empty()
                .then(|| self.t("mirror_reason_no_serial").to_string())
        })
    }

    pub(crate) fn update_mirror(&mut self, msg: MirrorMsg) -> Task<Message> {
        match msg {
            MirrorMsg::Size(size) => self.mirror.options.max_size = size,
            MirrorMsg::Bitrate(mbps) => self.mirror.options.bitrate_mbps = mbps,
            MirrorMsg::Fps(fps) => self.mirror.options.max_fps = fps,
            MirrorMsg::Toggle(toggle, on) => *toggle.value(&mut self.mirror.options) = on,
            MirrorMsg::Start => return self.start_mirroring(),
            MirrorMsg::Stop => {
                self.stop_mirroring();
                return Task::none();
            }
            MirrorMsg::State(state) => {
                self.mirror.state = Some(state);
                return Task::none();
            }
            MirrorMsg::Finished(result) => return self.finish_mirroring(result),
        }
        self.persist_settings();
        Task::none()
    }

    fn stop_mirroring(&mut self) {
        if let Some(stop) = &self.mirror.stop {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// The window was closed during a session: end it first, so that the
    /// programs it started are gone and USB is free before Cam Box exits.
    pub(crate) fn close_after_mirroring(&mut self) {
        self.mirror.close_after = true;
        self.stop_mirroring();
    }

    fn start_mirroring(&mut self) -> Task<Message> {
        if self.mirror_block_reason().is_some() {
            return Task::none();
        }
        let serial = self.device.serial.clone();
        let options = self.mirror.options.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.begin_op(View::Mirror);
        self.mirror.stop = Some(Arc::clone(&stop));
        self.mirror.state = None;
        self.mirror.error = None;
        Task::stream(mirror_session(serial, options, stop))
    }

    fn finish_mirroring(&mut self, result: Result<(), String>) -> Task<Message> {
        self.mirror.stop = None;
        self.mirror.state = None;
        match result {
            Ok(()) => self.end_op(),
            Err(error) => {
                self.fail_op();
                self.log_push(tr_args!("log_operation_error", error = error.as_str()));
                self.operation_error = Some(error.clone());
                self.error_msg = Some(error.clone());
                self.mirror.error = Some(error);
            }
        }
        self.flush_exec_done_log();
        if std::mem::take(&mut self.mirror.close_after) {
            return self.update_window(WindowMsg::WindowClose);
        }
        // The session had USB; read the tablet again without waiting.
        Task::done(Message::PollDevice)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use crate::settings_store::PersistedSettings;
    use crate::*;

    fn connected(serial: &str) -> App {
        let mut app = App::default();
        app.apply_observed_connection(DevicePollResult {
            status: ConnectionStatus::Adb,
            serial: serial.into(),
            ..DevicePollResult::default()
        });
        app
    }

    fn send(app: &mut App, msg: MirrorMsg) -> usize {
        app.update(Message::Mirror(msg)).units()
    }

    /// An app with a session started; its worker is never polled.
    fn mirroring() -> App {
        let mut app = connected("A");
        assert_eq!(send(&mut app, MirrorMsg::Start), 1);
        assert!(app.operation.is_running());
        assert_eq!(app.operation.view(), Some(View::Mirror));
        app
    }

    fn stop_flag(app: &App) -> bool {
        app.mirror.stop.as_ref().unwrap().load(Ordering::Relaxed)
    }

    #[test]
    fn a_session_is_an_operation_that_holds_off_all_device_work() {
        let mut app = mirroring();
        let owner = app.operation.id();
        assert!(!app.can_poll_device());
        for message in [
            Message::PollDevice,
            Message::Apps(AppsMsg::Scan),
            Message::Reboot(RebootMsg::RebootTo(RebootTarget::System)),
            Message::FlashPhys(FlashPhysMsg::FlashPhysExecStart),
            Message::SimpleFlash(SimpleFlashMsg::SimpleFlashExecStart),
            Message::Mirror(MirrorMsg::Start),
        ] {
            assert_eq!(app.update(message).units(), 0);
        }
        assert_eq!(app.operation.id(), owner);
        assert!(app.tools_block_reason().is_some());
    }

    #[test]
    fn start_needs_adb_and_a_serial() {
        let mut app = App::default();
        assert!(app.mirror_block_reason().is_some());
        assert_eq!(send(&mut app, MirrorMsg::Start), 0);

        let mut app = connected("A");
        assert_eq!(app.mirror_block_reason(), None);
        app.device.serial.clear();
        assert!(app.mirror_block_reason().is_some());
        assert_eq!(send(&mut app, MirrorMsg::Start), 0);
        assert!(!app.operation.is_running());
    }

    #[test]
    fn stop_works_during_the_session_and_sets_its_flag() {
        let mut app = mirroring();
        assert!(!stop_flag(&app));
        let flag = app.mirror.stop.clone().unwrap();
        send(&mut app, MirrorMsg::Stop);
        send(&mut app, MirrorMsg::Stop);
        assert!(flag.load(Ordering::Relaxed));
        assert!(app.operation.is_running(), "it ends with Finished");
    }

    #[test]
    fn options_change_only_between_sessions() {
        let mut app = mirroring();
        send(&mut app, MirrorMsg::Bitrate(2));
        assert_eq!(app.mirror.options.bitrate_mbps, 16);
    }

    #[test]
    fn worker_states_are_shown() {
        let mut app = mirroring();
        assert_eq!(app.mirror.state, None);
        send(
            &mut app,
            MirrorMsg::State(MirrorState::AwaitingAuthorization),
        );
        assert_eq!(app.mirror.state, Some(MirrorState::AwaitingAuthorization));
    }

    #[test]
    fn the_busy_dialog_never_shows_for_mirroring() {
        let mut app = mirroring();
        for view in NAV_SECTIONS.iter().flat_map(|s| s.items) {
            app.current_view = *view;
            assert!(!app.should_show_busy_progress_dialog(), "{view:?}");
        }
        assert_eq!(
            app.busy_operation_label(),
            app.t("mirror_operation").to_string()
        );
    }

    #[test]
    fn finishing_ends_the_session_and_polls_again() {
        let mut app = mirroring();
        assert_eq!(send(&mut app, MirrorMsg::Finished(Ok(()))), 1);
        assert!(!app.operation.is_running());
        assert!(app.mirror.stop.is_none() && app.mirror.state.is_none());
        assert!(app.error_msg.is_none() && app.mirror.error.is_none());

        let mut app = mirroring();
        assert_eq!(send(&mut app, MirrorMsg::Finished(Err("boom".into()))), 1);
        assert!(!app.operation.is_running());
        assert!(app.mirror.stop.is_none());
        assert_eq!(app.error_msg.as_deref(), Some("boom"));
        assert_eq!(app.mirror.error.as_deref(), Some("boom"));
        // The next run starts clean.
        assert_eq!(send(&mut app, MirrorMsg::Start), 1);
        assert!(app.mirror.error.is_none() && !stop_flag(&app));
    }

    #[test]
    fn closing_the_window_stops_the_session_and_closes_after_it() {
        for result in [Ok(()), Err("boom".to_string())] {
            let mut app = mirroring();
            app.window_id = Some(iced::window::Id::unique());
            for _ in 0..2 {
                let task = app.update(Message::Window(WindowMsg::WindowClose));
                assert_eq!(task.units(), 0, "not closed yet");
                assert!(stop_flag(&app) && app.mirror.close_after);
                assert!(app.operation.is_running());
                assert!(app.error_msg.is_none(), "not refused");
            }
            // One unit, the window close instead of the device poll.
            assert_eq!(send(&mut app, MirrorMsg::Finished(result)), 1);
            assert!(!app.operation.is_running());
            assert!(!app.mirror.close_after);
        }
    }

    #[test]
    fn options_survive_a_restart() {
        let mut app = connected("A");
        send(&mut app, MirrorMsg::Size(Some(1280)));
        send(&mut app, MirrorMsg::Bitrate(4));
        send(&mut app, MirrorMsg::Fps(None));
        for toggle in MirrorToggle::ALL {
            let on = !*toggle.value(&mut app.mirror.options);
            send(&mut app, MirrorMsg::Toggle(toggle, on));
        }
        let expected = MirrorOptions {
            max_size: Some(1280),
            bitrate_mbps: 4,
            max_fps: None,
            screen_off: true,
            stay_awake: false,
            show_touches: true,
            fullscreen: true,
            audio: true,
        };
        assert_eq!(app.mirror.options, expected);
        let saved = serde_json::to_string(&app.device_tools_settings()).unwrap();
        let loaded: PersistedSettings =
            serde_json::from_str(&format!(r#"{{"device_tools":{saved}}}"#)).unwrap();
        assert_eq!(loaded.device_tools.mirror_options(), expected);
    }

    #[test]
    fn missing_or_unknown_saved_options_are_the_defaults() {
        for saved in [
            "{}",
            r#"{"device_tools":{"mirror_max_size":7,"mirror_bitrate_mbps":0,"mirror_max_fps":999}}"#,
        ] {
            let settings: PersistedSettings = serde_json::from_str(saved).unwrap();
            assert_eq!(
                settings.device_tools.mirror_options(),
                MirrorOptions::default()
            );
        }
    }
}
