//! Mirror-page worker: one session, on a blocking thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use iced::futures::{SinkExt, Stream};
use ltbox_core::{i18n::tr, tr_args};
use ltbox_device::adb::AdbManager;
use ltbox_device::mirror::{MirrorError, ensure_scrcpy};

use crate::{Message, MirrorMsg, MirrorOptions, MirrorState, mirror_state_key};

const STOP_POLL: Duration = Duration::from_millis(100);

/// The messages of one session: each state change, then `Finished`.
pub(crate) fn mirror_session(
    serial: String,
    options: MirrorOptions,
    stop: Arc<AtomicBool>,
) -> impl Stream<Item = Message> {
    // Room for every state a session passes through.
    iced::stream::channel(8, async move |mut output| {
        let mut states = output.clone();
        let result = tokio::task::spawn_blocking(move || {
            mirror_worker(&serial, &options, &stop, &mut |state| {
                ltbox_core::live!("[Mirror] {}", tr(mirror_state_key(Some(state))));
                let _ = states.try_send(Message::Mirror(MirrorMsg::State(state)));
            })
        })
        .await
        .unwrap_or_else(|_| Err(tr("err_task_failed")));
        let _ = output
            .send(Message::Mirror(MirrorMsg::Finished(result)))
            .await;
    })
}

fn mirror_worker(
    serial: &str,
    options: &MirrorOptions,
    stop: &AtomicBool,
    on_state: &mut dyn FnMut(MirrorState),
) -> Result<(), String> {
    session_steps(
        stop,
        move || {
            ensure_scrcpy(&ltbox_core::app_paths::auto_output_root())
                .map_err(|e| mirror_error_text(&e))
        },
        || verify_tablet(serial),
        |dir| run_scrcpy(dir, serial, options, stop, on_state),
    )
}

/// Get scrcpy, check the tablet, mirror. Nothing further starts once `stop`
/// is set, and a stopped session is not a failed one.
fn session_steps(
    stop: &AtomicBool,
    prepare: impl FnOnce() -> Result<PathBuf, String> + Send + 'static,
    verify: impl FnOnce() -> Result<(), String>,
    run: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let stopped = || stop.load(Ordering::Relaxed);
    if stopped() {
        return Ok(());
    }
    let Some(dir) = unless_stopped(stop, prepare) else {
        return Ok(());
    };
    if stopped() {
        return Ok(());
    }
    let dir = dir?;
    verify()?;
    if stopped() {
        return Ok(());
    }
    run(&dir)
}

/// Run `work`, which cannot be interrupted, on a thread of its own. `None`
/// once `stop` is set: the thread is left to finish by itself and its result
/// is dropped. A plain thread, so that exiting does not wait for it.
fn unless_stopped(
    stop: &AtomicBool,
    work: impl FnOnce() -> Result<PathBuf, String> + Send + 'static,
) -> Option<Result<PathBuf, String>> {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(work());
    });
    loop {
        match result.recv_timeout(STOP_POLL) {
            Ok(result) => return Some(result),
            Err(RecvTimeoutError::Timeout) if stop.load(Ordering::Relaxed) => return None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Some(Err(tr("err_task_failed"))),
        }
    }
}

/// The connection is dropped on return: the session's own ADB server needs
/// the tablet's USB interface.
fn verify_tablet(serial: &str) -> Result<(), String> {
    let mut adb = AdbManager::new();
    if !adb.check_device().unwrap_or(false) {
        return Err(tr("err_no_adb_device_replug"));
    }
    if adb.serial() != Some(serial) {
        return Err(tr("err_mirror_other_device"));
    }
    Ok(())
}

#[cfg(windows)]
fn run_scrcpy(
    dir: &Path,
    serial: &str,
    options: &MirrorOptions,
    stop: &AtomicBool,
    on_state: &mut dyn FnMut(MirrorState),
) -> Result<(), String> {
    ltbox_device::mirror::run_session(dir, serial, options, stop, on_state)
        .map_err(|e| mirror_error_text(&e))
}

/// The page is only offered on Windows.
#[cfg(not(windows))]
fn run_scrcpy(
    _: &Path,
    _: &str,
    _: &MirrorOptions,
    _: &AtomicBool,
    _: &mut dyn FnMut(MirrorState),
) -> Result<(), String> {
    Err(tr("err_task_failed"))
}

/// The localized reason, followed by what scrcpy or adb printed.
fn mirror_error_text(error: &MirrorError) -> String {
    let with_output = |key: &str, output: &str| {
        let reason = tr(key);
        if output.is_empty() {
            reason
        } else {
            format!("{reason}\n{output}")
        }
    };
    match error {
        MirrorError::Download(e) => tr_args!("err_mirror_download", error = e),
        MirrorError::Checksum(hash) => tr_args!("err_mirror_checksum", hash = hash),
        MirrorError::Archive(e) => tr_args!("err_mirror_archive", error = e),
        MirrorError::Io(e) => tr_args!("err_mirror_io", error = e),
        MirrorError::AdbServer(output) => with_output("err_mirror_adb_server", output),
        MirrorError::DeviceNotFound => tr("err_mirror_device_not_found"),
        MirrorError::Unauthorized => tr("err_mirror_unauthorized"),
        MirrorError::Scrcpy(output) => with_output("err_mirror_scrcpy", output),
        MirrorError::UsbNotReleased => tr("err_mirror_usb"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Instant;

    /// Runs the steps, stopping at `stop_in` and failing at `fail_in`.
    fn run(
        stop_in: &'static str,
        fail_in: &'static str,
    ) -> (Result<(), String>, Vec<&'static str>) {
        let stop = Arc::new(AtomicBool::new(stop_in == "before"));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let step = {
            let (stop, calls) = (Arc::clone(&stop), Arc::clone(&calls));
            move |name: &'static str| {
                calls.lock().unwrap().push(name);
                if name == stop_in {
                    stop.store(true, Ordering::Relaxed);
                }
                if name == fail_in {
                    Err(name.to_string())
                } else {
                    Ok(())
                }
            }
        };
        let download = step.clone();
        let result = session_steps(
            &stop,
            move || download("download").map(|()| PathBuf::from("dir")),
            || step("verify"),
            |dir| {
                assert_eq!(dir, Path::new("dir"));
                step("mirror")
            },
        );
        let calls = calls.lock().unwrap().clone();
        (result, calls)
    }

    #[test]
    fn stop_ends_the_session_while_the_download_hangs() {
        let stop = Arc::new(AtomicBool::new(false));
        // Never sent to while the session runs.
        let (hang, hung) = mpsc::channel::<()>();
        let (started, running) = mpsc::channel();
        let (done, result) = mpsc::channel();
        let session_stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let outcome = session_steps(
                &session_stop,
                move || {
                    started.send(()).unwrap();
                    let _ = hung.recv();
                    Ok(PathBuf::from("late"))
                },
                || panic!("nothing may start after stop"),
                |_| panic!("nothing may start after stop"),
            );
            done.send(outcome).unwrap();
        });
        running.recv().unwrap();
        let asked = Instant::now();
        stop.store(true, Ordering::Relaxed);
        let outcome = result.recv_timeout(Duration::from_secs(5));
        assert_eq!(outcome, Ok(Ok(())));
        assert!(asked.elapsed() < Duration::from_secs(2));
        // The abandoned download finishing later does nothing.
        drop(hang);
    }

    #[test]
    fn a_download_that_panics_is_a_failure() {
        let _app = crate::App::default(); // installs the translator
        let result = session_steps(
            &AtomicBool::new(false),
            || panic!("boom"),
            || panic!("must not run"),
            |_| panic!("must not run"),
        );
        assert_eq!(result, Err(tr("err_task_failed")));
    }

    #[test]
    fn the_steps_run_in_order() {
        assert_eq!(run("", ""), (Ok(()), vec!["download", "verify", "mirror"]));
        assert_eq!(run("", "mirror").0, Err("mirror".into()));
    }

    #[test]
    fn another_tablet_is_never_mirrored() {
        assert_eq!(
            run("", "verify"),
            (Err("verify".into()), vec!["download", "verify"])
        );
    }

    #[test]
    fn nothing_starts_after_stop() {
        assert_eq!(run("before", ""), (Ok(()), vec![]));
        assert_eq!(run("download", ""), (Ok(()), vec!["download"]));
        assert_eq!(run("download", "download"), (Ok(()), vec!["download"]));
        assert_eq!(run("verify", ""), (Ok(()), vec!["download", "verify"]));
    }

    #[test]
    fn a_failed_download_is_reported() {
        assert_eq!(
            run("", "download"),
            (Err("download".into()), vec!["download"])
        );
    }

    #[test]
    fn errors_are_localized_and_keep_the_program_output() {
        let _app = crate::App::default(); // installs the translator
        let text = mirror_error_text(&MirrorError::Scrcpy("ERROR: boom".into()));
        assert_eq!(text, format!("{}\nERROR: boom", tr("err_mirror_scrcpy")));
        assert_eq!(
            mirror_error_text(&MirrorError::AdbServer(String::new())),
            tr("err_mirror_adb_server")
        );
        assert!(mirror_error_text(&MirrorError::Download("cut".into())).contains("cut"));
    }
}
