//! One mirror session: a private ADB server and scrcpy in one job object.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use ltbox_core::app_paths;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use super::job::Job;
use super::{MirrorError, MirrorOptions, MirrorState, device_state, scrcpy_args};
use crate::adb::AdbManager;

const WINDOW_TITLE: &str = "Cam Box";
const TICK: Duration = Duration::from_millis(200);
const DEVICE_WAIT: Duration = Duration::from_secs(15);
const AUTHORIZATION_WAIT: Duration = Duration::from_secs(60);
const RELEASE_WAIT: Duration = Duration::from_secs(10);
const STDERR_TAIL: usize = 4096;

/// Mirror the tablet until scrcpy exits or `stop` is set, then wait for USB to
/// be free again. Nothing else may hold the tablet's ADB interface meanwhile.
pub fn run_session(
    dir: &Path,
    serial: &str,
    o: &MirrorOptions,
    stop: &AtomicBool,
    on_state: &mut dyn FnMut(MirrorState),
) -> Result<(), MirrorError> {
    let job = Job::new()?;
    let result = mirror(&job, dir, serial, o, stop, on_state);
    on_state(MirrorState::Closing);
    drop(job);
    let released = wait_for_usb_release();
    result?;
    if released {
        Ok(())
    } else {
        Err(MirrorError::UsbNotReleased)
    }
}

fn mirror(
    job: &Job,
    dir: &Path,
    serial: &str,
    o: &MirrorOptions,
    stop: &AtomicBool,
    on_state: &mut dyn FnMut(MirrorState),
) -> Result<(), MirrorError> {
    on_state(MirrorState::Connecting);
    // Free when released here; if something else takes it first, the server
    // exits and the wait below reports that.
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port();
    let adb = dir.join("adb.exe");
    let command = |program: &Path| {
        let mut command = Command::new(program);
        command
            .env("ANDROID_ADB_SERVER_PORT", port.to_string())
            .env("ADB_VENDOR_KEYS", app_paths::adb_key_path())
            .env("ADB", &adb)
            // Would take precedence over the port.
            .env_remove("ADB_SERVER_SOCKET");
        command
    };

    let mut server = Process::spawn(job, command(&adb).args(["nodaemon", "server"]))?;
    if !wait_for_device(&mut server, port, serial, stop, on_state)? {
        return Ok(());
    }

    let mut scrcpy = Process::spawn(
        job,
        command(&dir.join("scrcpy.exe")).args(scrcpy_args(serial, WINDOW_TITLE, o)),
    )?;
    on_state(MirrorState::Mirroring);
    loop {
        if let Some(status) = scrcpy.child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(MirrorError::Scrcpy(scrcpy.stderr_tail()))
            };
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        std::thread::sleep(TICK);
    }
}

/// `Ok(false)`: stopped while waiting.
fn wait_for_device(
    server: &mut Process,
    port: u16,
    serial: &str,
    stop: &AtomicBool,
    on_state: &mut dyn FnMut(MirrorState),
) -> Result<bool, MirrorError> {
    let mut deadline = Instant::now() + DEVICE_WAIT;
    let mut unauthorized = false;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        if server.child.try_wait()?.is_some() {
            return Err(MirrorError::AdbServer(server.stderr_tail()));
        }
        // An error only means the server is not listening yet.
        let list = list_devices(port).unwrap_or_default();
        match device_state(&list, serial) {
            Some("device") => return Ok(true),
            Some("unauthorized") if !unauthorized => {
                unauthorized = true;
                deadline = Instant::now() + AUTHORIZATION_WAIT;
                on_state(MirrorState::AwaitingAuthorization);
            }
            _ => {}
        }
        if Instant::now() >= deadline {
            return Err(if unauthorized {
                MirrorError::Unauthorized
            } else {
                MirrorError::DeviceNotFound
            });
        }
        std::thread::sleep(TICK);
    }
}

/// What `adb devices` asks the server. Asking directly never starts a second
/// server, as the `adb` client would when ours is not listening yet.
fn list_devices(port: u16) -> std::io::Result<String> {
    let timeout = Duration::from_secs(2);
    let mut stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(b"000chost:devices")?;
    let mut head = [0u8; 8];
    stream.read_exact(&mut head)?;
    let length = std::str::from_utf8(&head[4..])
        .ok()
        .filter(|_| head.starts_with(b"OKAY"))
        .and_then(|hex| usize::from_str_radix(hex, 16).ok())
        .ok_or(std::io::ErrorKind::InvalidData)?;
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Whether the tablet's USB interface can be opened again, or it is unplugged.
/// A failed handshake is not proof: a claimed interface looks the same.
fn wait_for_usb_release() -> bool {
    let deadline = Instant::now() + RELEASE_WAIT;
    let mut adb = AdbManager::new();
    loop {
        if matches!(
            adb.check_device_state(),
            Ok(None | Some("device" | "recovery" | "sideload"))
        ) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(TICK);
    }
}

/// A child in the job whose stderr is drained so that it never blocks on a
/// full pipe.
struct Process {
    child: Child,
    tail: Arc<Mutex<Vec<u8>>>,
    drained: mpsc::Receiver<()>,
}

impl Process {
    /// The child is assigned right after it starts. A grandchild started in
    /// between would escape the job, but neither program starts one that
    /// early, and std gives no thread handle to resume a suspended child with.
    fn spawn(job: &Job, command: &mut Command) -> Result<Self, MirrorError> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        if let Err(e) = job.assign(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.into());
        }
        let tail = Arc::new(Mutex::new(Vec::new()));
        let (done, drained) = mpsc::channel();
        if let Some(mut stderr) = child.stderr.take() {
            let tail = Arc::clone(&tail);
            std::thread::spawn(move || {
                let mut buf = [0u8; 1024];
                while let Ok(n @ 1..) = stderr.read(&mut buf) {
                    let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                    tail.extend_from_slice(&buf[..n]);
                    let excess = tail.len().saturating_sub(STDERR_TAIL);
                    tail.drain(..excess);
                }
                let _ = done.send(());
            });
        }
        Ok(Self {
            child,
            tail,
            drained,
        })
    }

    /// The end of what the exited child wrote to stderr.
    fn stderr_tail(&self) -> String {
        // Bounded: a grandchild may still hold the pipe open.
        let _ = self.drained.recv_timeout(Duration::from_secs(2));
        let tail = self.tail.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&tail).trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_child_reports_the_end_of_its_stderr() {
        let job = Job::new().unwrap();
        let script = "for /l %i in (1,1,500) do @echo line %i 1>&2";
        let mut process = Process::spawn(&job, Command::new("cmd").args(["/c", script])).unwrap();
        process.child.wait().unwrap();
        let tail = process.stderr_tail();
        assert!(tail.ends_with("line 500"), "{tail}");
        assert!(tail.len() <= STDERR_TAIL);
    }

    #[test]
    #[ignore = "needs a TB323FU on USB"]
    fn live_session_releases_usb() {
        let mut adb = AdbManager::new();
        assert!(adb.check_device().unwrap(), "no authorized tablet");
        let serial = adb.serial().unwrap().to_string();
        drop(adb);
        let dir = super::super::ensure_scrcpy(&app_paths::auto_output_root()).unwrap();

        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let mut states = Vec::new();
            run_session(
                &dir,
                &serial,
                &MirrorOptions::default(),
                &stop,
                &mut |state| {
                    println!("{state:?}");
                    states.push(state);
                    if state == MirrorState::Mirroring {
                        scope.spawn(|| {
                            std::thread::sleep(Duration::from_secs(10));
                            stop.store(true, Ordering::Relaxed);
                        });
                    }
                },
            )
            .unwrap();
            assert!(states.contains(&MirrorState::Mirroring));
        });

        let mut adb = AdbManager::new();
        let deadline = Instant::now() + RELEASE_WAIT;
        while !adb.check_device().unwrap_or(false) {
            assert!(Instant::now() < deadline, "USB did not come back");
            std::thread::sleep(TICK);
        }
    }
}
