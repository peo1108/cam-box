//! One mirror session: a private ADB server and scrcpy in one job object.

use std::io::{BufRead, BufReader, Read, Write};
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
use crate::adb;

const WINDOW_TITLE: &str = "Cam Box";
const TICK: Duration = Duration::from_millis(200);
const RELEASE_WAIT: Duration = Duration::from_secs(10);
/// Report `Mirroring` after this long even without scrcpy's first-frame line.
const MIRRORING_FALLBACK: Duration = Duration::from_secs(15);
/// Logged by scrcpy 4.0 when it shows the first frame.
const FIRST_FRAME: &[u8] = b"INFO: Texture: ";
const OUTPUT_TAIL: usize = 4096;

/// How long to wait for the tablet on the private server.
struct Waits {
    device: Duration,
    authorization: Duration,
    reply: Duration,
}

const WAITS: Waits = Waits {
    device: Duration::from_secs(15),
    authorization: Duration::from_secs(60),
    reply: Duration::from_secs(2),
};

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
    // Read while USB is still free, to tell the tablet from other devices later.
    let usb_port = adb::adb_usb_port(serial);
    let result = mirror(&job, dir, serial, o, stop, on_state);
    on_state(MirrorState::Closing);
    drop(job);
    let released = adb::wait_for_adb_release(serial, usb_port.as_ref(), RELEASE_WAIT, TICK);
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
    if !wait_for_device(&mut server, port, serial, &WAITS, stop, on_state)? {
        return Ok(());
    }

    let mut scrcpy = Process::spawn(
        job,
        command(&dir.join("scrcpy.exe")).args(scrcpy_args(serial, WINDOW_TITLE, o)),
    )?;
    let started = Instant::now();
    let mut mirroring = false;
    loop {
        if let Some(status) = scrcpy.child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(MirrorError::Scrcpy(scrcpy.output_tail()))
            };
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        if !mirroring && (scrcpy.shows_frames() || started.elapsed() >= MIRRORING_FALLBACK) {
            mirroring = true;
            on_state(MirrorState::Mirroring);
        }
        std::thread::sleep(TICK);
    }
}

/// `Ok(false)`: stopped while waiting.
fn wait_for_device(
    server: &mut Process,
    port: u16,
    serial: &str,
    waits: &Waits,
    stop: &AtomicBool,
    on_state: &mut dyn FnMut(MirrorState),
) -> Result<bool, MirrorError> {
    let mut deadline = Instant::now() + waits.device;
    let mut unauthorized = false;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        if server.child.try_wait()?.is_some() {
            return Err(MirrorError::AdbServer(server.output_tail()));
        }
        // An error only means the server is not listening yet.
        let list = list_devices(port, waits.reply).unwrap_or_default();
        match device_state(&list, serial) {
            Some("device") => return Ok(true),
            Some("unauthorized") if !unauthorized => {
                unauthorized = true;
                deadline = Instant::now() + waits.authorization;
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
fn list_devices(port: u16, timeout: Duration) -> std::io::Result<String> {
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

/// A child in the job whose output is drained so that it never blocks on a
/// full pipe.
struct Process {
    child: Child,
    tail: Arc<Mutex<Vec<u8>>>,
    first_frame: Arc<AtomicBool>,
    drained: mpsc::Receiver<()>,
}

impl Process {
    /// The child is assigned right after it starts, so a grandchild started in
    /// between would escape the job. That window is accepted: the server starts
    /// no children, and scrcpy's are short `adb` clients of our server, which
    /// never hold USB. Closing it needs a suspended start and a ToolHelp search
    /// for the thread to resume, as std does not expose it.
    fn spawn(job: &Job, command: &mut Command) -> Result<Self, MirrorError> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        if let Err(e) = job.assign(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.into());
        }
        let tail = Arc::new(Mutex::new(Vec::new()));
        let first_frame = Arc::new(AtomicBool::new(false));
        let (done, drained) = mpsc::channel();
        let pipes: [Option<Box<dyn Read + Send>>; 2] = [
            child.stdout.take().map(|p| Box::new(p) as _),
            child.stderr.take().map(|p| Box::new(p) as _),
        ];
        for pipe in pipes.into_iter().flatten() {
            let tail = Arc::clone(&tail);
            let first_frame = Arc::clone(&first_frame);
            let done = done.clone();
            std::thread::spawn(move || {
                // Whole lines, so that the two streams do not mix within one.
                let mut reader = BufReader::new(pipe).take(0);
                let mut line = Vec::new();
                loop {
                    reader.set_limit(OUTPUT_TAIL as u64);
                    line.clear();
                    if !matches!(reader.read_until(b'\n', &mut line), Ok(1..)) {
                        break;
                    }
                    if line.starts_with(FIRST_FRAME) {
                        first_frame.store(true, Ordering::Relaxed);
                    }
                    let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                    tail.extend_from_slice(&line);
                    let excess = tail.len().saturating_sub(OUTPUT_TAIL);
                    tail.drain(..excess);
                }
                let _ = done.send(());
            });
        }
        Ok(Self {
            child,
            tail,
            first_frame,
            drained,
        })
    }

    fn shows_frames(&self) -> bool {
        self.first_frame.load(Ordering::Relaxed)
    }

    /// The end of what the exited child wrote: scrcpy sends errors to stderr,
    /// but the device side of it can use either stream.
    fn output_tail(&self) -> String {
        // Bounded: a grandchild may still hold a pipe open.
        let deadline = Instant::now() + Duration::from_secs(2);
        for _ in 0..2 {
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = self.drained.recv_timeout(left);
        }
        let tail = self.tail.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&tail).trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(job: &Job, script: &str) -> Process {
        let mut process = Process::spawn(job, Command::new("cmd").args(["/c", script])).unwrap();
        process.child.wait().unwrap();
        process
    }

    #[test]
    fn a_failed_child_reports_the_end_of_its_output() {
        let job = Job::new().unwrap();
        for redirect in ["1>&2", ""] {
            let process = run(
                &job,
                &format!("for /l %i in (1,1,500) do @echo line %i {redirect}"),
            );
            let tail = process.output_tail();
            assert!(tail.ends_with("line 500"), "{tail}");
            assert!(tail.len() <= OUTPUT_TAIL);
            assert!(!process.shows_frames());
        }
    }

    #[test]
    fn the_first_frame_line_is_noticed() {
        let job = Job::new().unwrap();
        let process = run(&job, "echo INFO: Texture: 1920x1200");
        process.output_tail();
        assert!(process.shows_frames());
    }

    /// A fake ADB server that answers each request with the next device list,
    /// then keeps repeating the last one.
    fn fake_server(lists: &'static [&'static str]) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for (index, stream) in listener.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let mut request = [0u8; 16];
                stream.read_exact(&mut request).unwrap();
                assert_eq!(&request, b"000chost:devices");
                let list = lists[index.min(lists.len() - 1)];
                write!(stream, "OKAY{:04x}{list}", list.len()).unwrap();
            }
        });
        port
    }

    const SHORT: Waits = Waits {
        device: Duration::from_millis(600),
        authorization: Duration::from_secs(10),
        reply: Duration::from_millis(300),
    };

    fn wait_on(
        port: u16,
        waits: &Waits,
        stop: bool,
    ) -> (Result<bool, MirrorError>, Vec<MirrorState>) {
        let job = Job::new().unwrap();
        let mut server =
            Process::spawn(&job, Command::new("ping").args(["-n", "60", "127.0.0.1"])).unwrap();
        let mut states = Vec::new();
        let stop = AtomicBool::new(stop);
        let result = wait_for_device(&mut server, port, "TAB", waits, &stop, &mut |state| {
            states.push(state)
        });
        (result, states)
    }

    #[test]
    fn list_devices_reads_the_reply_and_gives_up_on_a_silent_server() {
        let port = fake_server(&["TAB\tdevice\n"]);
        assert_eq!(list_devices(port, SHORT.reply).unwrap(), "TAB\tdevice\n");

        // Accepts through the backlog and never answers.
        let silent = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = silent.local_addr().unwrap().port();
        let started = Instant::now();
        assert!(list_devices(port, SHORT.reply).is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn the_wait_stops_when_asked() {
        let (result, states) = wait_on(fake_server(&[""]), &SHORT, true);
        assert!(matches!(result, Ok(false)));
        assert!(states.is_empty());
    }

    #[test]
    fn authorization_is_reported_once_and_then_waited_for() {
        let port = fake_server(&[
            "TAB\tunauthorized\n",
            "TAB\tunauthorized\n",
            "TAB\toffline\n",
            "TAB\toffline\n",
            "TAB\tdevice\n",
        ]);
        // The answer comes after the short device wait has passed.
        let (result, states) = wait_on(port, &SHORT, false);
        assert!(matches!(result, Ok(true)), "{result:?}");
        assert_eq!(states, [MirrorState::AwaitingAuthorization]);
    }

    #[test]
    fn the_wait_times_out_by_what_was_seen() {
        let waits = Waits {
            authorization: Duration::from_millis(300),
            ..SHORT
        };
        let (result, _) = wait_on(fake_server(&["OTHER\tdevice\n"]), &waits, false);
        assert!(matches!(result, Err(MirrorError::DeviceNotFound)));
        let (result, _) = wait_on(fake_server(&["TAB\tunauthorized\n"]), &waits, false);
        assert!(matches!(result, Err(MirrorError::Unauthorized)));
    }

    #[test]
    #[ignore = "needs a TB323FU on USB"]
    fn live_session_releases_usb() {
        let mut adb = adb::AdbManager::new();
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

        let mut adb = adb::AdbManager::new();
        let deadline = Instant::now() + RELEASE_WAIT;
        while !adb.check_device().unwrap_or(false) {
            assert!(Instant::now() < deadline, "USB did not come back");
            std::thread::sleep(TICK);
        }
    }
}
