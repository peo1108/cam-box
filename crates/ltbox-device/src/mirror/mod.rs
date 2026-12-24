//! Screen mirroring with scrcpy.
//!
//! Everything else in Cam Box talks to the tablet over USB itself. scrcpy needs
//! an `adb.exe` server, so a session runs one on a private port, and both
//! programs end with the session so that USB is free again.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use ltbox_core::{crypto, downloader, safe_path::safe_join};

#[cfg(windows)]
mod job;
#[cfg(windows)]
mod session;
#[cfg(windows)]
pub use session::run_session;

pub const SCRCPY_URL: &str =
    "https://github.com/Genymobile/scrcpy/releases/download/v4.0/scrcpy-win64-v4.0.zip";
pub const SCRCPY_SHA256: &str = "75dbeb5b00e6f64292f26f70900ae55ca397786bdfb0b9bbeb481a0549047457";

/// The one folder inside the release zip.
const ZIP_ROOT: &str = "scrcpy-win64-v4.0/";

#[derive(Debug, thiserror::Error)]
pub enum MirrorError {
    #[error("Cannot download scrcpy: {0}")]
    Download(String),
    #[error("The downloaded scrcpy package is damaged (SHA-256 {0}).")]
    Checksum(String),
    #[error("Cannot unpack scrcpy: {0}")]
    Archive(String),
    #[error("Cannot run the mirror session: {0}")]
    Io(#[from] std::io::Error),
    #[error("The ADB server failed: {0}")]
    AdbServer(String),
    #[error("The tablet did not appear over ADB.")]
    DeviceNotFound,
    #[error("USB debugging was not allowed on the tablet.")]
    Unauthorized,
    #[error("scrcpy failed: {0}")]
    Scrcpy(String),
    #[error("The tablet's USB connection was not released.")]
    UsbNotReleased,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorOptions {
    pub max_size: Option<u32>,
    pub bitrate_mbps: u32,
    pub max_fps: Option<u32>,
    pub screen_off: bool,
    pub stay_awake: bool,
    pub show_touches: bool,
    pub fullscreen: bool,
    pub audio: bool,
}

impl Default for MirrorOptions {
    fn default() -> Self {
        Self {
            max_size: None,
            bitrate_mbps: 16,
            max_fps: Some(60),
            screen_off: false,
            stay_awake: true,
            show_touches: false,
            fullscreen: false,
            audio: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorState {
    Connecting,
    AwaitingAuthorization,
    Mirroring,
    Closing,
}

pub fn scrcpy_args(serial: &str, title: &str, o: &MirrorOptions) -> Vec<String> {
    let mut args = vec!["--serial".to_string(), serial.to_string()];
    let mut add = |flag: &str, value: Option<String>| {
        args.push(flag.to_string());
        args.extend(value);
    };
    if let Some(size) = o.max_size {
        add("--max-size", Some(size.to_string()));
    }
    add("--video-bit-rate", Some(format!("{}M", o.bitrate_mbps)));
    if let Some(fps) = o.max_fps {
        add("--max-fps", Some(fps.to_string()));
    }
    for (on, flag) in [
        (o.screen_off, "--turn-screen-off"),
        (o.stay_awake, "--stay-awake"),
        (o.show_touches, "--show-touches"),
        (o.fullscreen, "--fullscreen"),
        (!o.audio, "--no-audio"),
    ] {
        if on {
            add(flag, None);
        }
    }
    add("--window-title", Some(title.to_string()));
    args
}

/// The folder holding `scrcpy.exe`, downloading the release on first use.
pub fn ensure_scrcpy(root: &Path) -> Result<PathBuf, MirrorError> {
    ensure_package(root, SCRCPY_SHA256, &|zip| {
        downloader::download_to_file(SCRCPY_URL, zip)
            .map_err(|e| MirrorError::Download(e.to_string()))
    })
}

/// Everything happens in a staging folder that is removed on any failure, and
/// the final folder only appears by renaming a complete extraction.
fn ensure_package(
    root: &Path,
    sha256: &str,
    download: &dyn Fn(&Path) -> Result<(), MirrorError>,
) -> Result<PathBuf, MirrorError> {
    let tools = root.join("tools");
    let dir = tools.join("scrcpy-4.0");
    let complete = || dir.join("scrcpy.exe").is_file() && dir.join("adb.exe").is_file();
    if complete() {
        return Ok(dir);
    }
    // One installer at a time: a later one would delete the folder that an
    // earlier one installed, perhaps while it is in use. A caller that waited
    // here reuses what the download before it brought.
    static INSTALLING: Mutex<()> = Mutex::new(());
    let _installing = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);
    if complete() {
        return Ok(dir);
    }
    std::fs::create_dir_all(&tools)?;
    remove_old_staging(&tools);
    let staging = tempfile::Builder::new()
        .prefix(STAGING_PREFIX)
        .tempdir_in(&tools)?;
    let zip = staging.path().join("scrcpy.zip");
    download(&zip)?;
    let actual = crypto::sha256_file_hex(&zip)?;
    if actual != sha256 {
        return Err(MirrorError::Checksum(actual));
    }
    let unpacked = staging.path().join("unpacked");
    unpack(&zip, &unpacked)?;
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::rename(&unpacked, &dir)?;
    Ok(dir)
}

const STAGING_PREFIX: &str = ".scrcpy-";

/// An app closed during a download leaves its staging folder behind. Only real
/// folders directly in `tools` count: an entry's own type does not follow a
/// link. One that cannot be removed waits for the next download.
fn remove_old_staging(tools: &Path) {
    let Ok(entries) = std::fs::read_dir(tools) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGING_PREFIX);
        if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn unpack(zip: &Path, into: &Path) -> Result<(), MirrorError> {
    let bad = |e: &dyn std::fmt::Display| MirrorError::Archive(e.to_string());
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip)?).map_err(|e| bad(&e))?;
    std::fs::create_dir_all(into)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| bad(&e))?;
        let name = entry.name().map_err(|e| bad(&e))?.into_owned();
        let Some(rest) = name.strip_prefix(ZIP_ROOT) else {
            return Err(bad(&format!("unexpected entry `{name}`")));
        };
        if rest.is_empty() {
            continue;
        }
        let path = safe_join(into, rest).map_err(|e| bad(&e))?;
        if entry.is_dir() {
            std::fs::create_dir_all(path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Reading to the end also checks the entry's CRC.
        std::io::copy(&mut entry, &mut std::fs::File::create(path)?)?;
    }
    Ok(())
}

/// The state of `serial` in the server's `serial\tstate` device list.
#[cfg(any(windows, test))]
fn device_state<'a>(list: &'a str, serial: &str) -> Option<&'a str> {
    list.lines()
        .filter_map(|line| line.split_once('\t'))
        .find(|(found, _)| *found == serial)
        .map(|(_, state)| state.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn args(o: &MirrorOptions) -> String {
        scrcpy_args("S", "T", o).join(" ")
    }

    #[test]
    fn default_options_give_the_base_arguments() {
        assert_eq!(
            args(&MirrorOptions::default()),
            "--serial S --video-bit-rate 16M --max-fps 60 --stay-awake --no-audio --window-title T"
        );
    }

    #[test]
    fn each_option_adds_its_flag() {
        let base = MirrorOptions {
            max_size: None,
            bitrate_mbps: 8,
            max_fps: None,
            screen_off: false,
            stay_awake: false,
            show_touches: false,
            fullscreen: false,
            audio: true,
        };
        let plain = "--serial S --video-bit-rate 8M --window-title T";
        assert_eq!(args(&base), plain);
        let with = |flag: &str| format!("--serial S --video-bit-rate 8M {flag} --window-title T");
        let cases = [
            (
                MirrorOptions {
                    max_size: Some(1920),
                    ..base.clone()
                },
                "--serial S --max-size 1920 --video-bit-rate 8M --window-title T".to_string(),
            ),
            (
                MirrorOptions {
                    max_fps: Some(30),
                    ..base.clone()
                },
                with("--max-fps 30"),
            ),
            (
                MirrorOptions {
                    screen_off: true,
                    ..base.clone()
                },
                with("--turn-screen-off"),
            ),
            (
                MirrorOptions {
                    stay_awake: true,
                    ..base.clone()
                },
                with("--stay-awake"),
            ),
            (
                MirrorOptions {
                    show_touches: true,
                    ..base.clone()
                },
                with("--show-touches"),
            ),
            (
                MirrorOptions {
                    fullscreen: true,
                    ..base.clone()
                },
                with("--fullscreen"),
            ),
            (
                MirrorOptions {
                    audio: false,
                    ..base.clone()
                },
                with("--no-audio"),
            ),
        ];
        for (options, expected) in cases {
            assert_eq!(args(&options), expected);
        }
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn release() -> Vec<u8> {
        zip_of(&[
            ("scrcpy-win64-v4.0/scrcpy.exe", b"scrcpy"),
            ("scrcpy-win64-v4.0/adb.exe", b"adb"),
        ])
    }

    fn sha256_of(bytes: &[u8]) -> String {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        crypto::sha256_file_hex(file.path()).unwrap()
    }

    fn install(root: &Path, zip: &[u8], sha256: &str) -> Result<PathBuf, MirrorError> {
        ensure_package(root, sha256, &|path| Ok(std::fs::write(path, zip)?))
    }

    fn entries(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    fn no_network(_: &Path) -> Result<(), MirrorError> {
        panic!("the network must not be used")
    }

    #[test]
    fn a_verified_package_is_unpacked_without_its_top_folder() {
        let root = tempfile::tempdir().unwrap();
        let zip = release();
        let dir = install(root.path(), &zip, &sha256_of(&zip)).unwrap();
        assert_eq!(dir, root.path().join("tools").join("scrcpy-4.0"));
        assert_eq!(std::fs::read(dir.join("scrcpy.exe")).unwrap(), b"scrcpy");
        assert_eq!(std::fs::read(dir.join("adb.exe")).unwrap(), b"adb");
        assert_eq!(entries(&root.path().join("tools")), ["scrcpy-4.0"]);
    }

    #[test]
    fn a_wrong_hash_leaves_neither_zip_nor_folder() {
        let root = tempfile::tempdir().unwrap();
        let result = install(root.path(), &release(), SCRCPY_SHA256);
        assert!(matches!(result, Err(MirrorError::Checksum(_))));
        assert!(entries(&root.path().join("tools")).is_empty());
    }

    #[test]
    fn a_failed_download_leaves_nothing() {
        let root = tempfile::tempdir().unwrap();
        let result = ensure_package(root.path(), SCRCPY_SHA256, &|path| {
            std::fs::write(path, b"half")?;
            Err(MirrorError::Download("cut".into()))
        });
        assert!(matches!(result, Err(MirrorError::Download(_))));
        assert!(entries(&root.path().join("tools")).is_empty());
    }

    #[test]
    fn a_failed_extraction_leaves_nothing() {
        let root = tempfile::tempdir().unwrap();
        let zip = zip_of(&[
            ("scrcpy-win64-v4.0/scrcpy.exe", b"scrcpy"),
            ("scrcpy-win64-v4.0/../escape", b"x"),
        ]);
        let result = install(root.path(), &zip, &sha256_of(&zip));
        assert!(matches!(result, Err(MirrorError::Archive(_))));
        assert!(entries(&root.path().join("tools")).is_empty());
    }

    #[test]
    fn leftovers_of_an_interrupted_extraction_are_not_accepted() {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        // A killed process leaves its staging folder; an incomplete final
        // folder can come from a file removed later.
        for folder in [".scrcpy-dead/scrcpy-4.0", "scrcpy-4.0"] {
            std::fs::create_dir_all(tools.join(folder)).unwrap();
            std::fs::write(tools.join(folder).join("scrcpy.exe"), b"old").unwrap();
        }
        let zip = release();
        let dir = install(root.path(), &zip, &sha256_of(&zip)).unwrap();
        assert_eq!(std::fs::read(dir.join("scrcpy.exe")).unwrap(), b"scrcpy");
        assert!(dir.join("adb.exe").is_file());
    }

    #[test]
    fn the_next_download_removes_old_staging_folders_and_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        let outside = root.path().join("outside");
        for folder in [
            tools.join(".scrcpy-old").join("unpacked"),
            tools.join("scrcpy-3.0"),
            tools.join(".scrcpy"),
            root.path().join(".scrcpy-above"),
            outside.clone(),
        ] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(tools.join(".scrcpy-file"), b"x").unwrap();
        std::fs::write(outside.join("keep"), b"x").unwrap();
        // A junction needs no privilege, unlike a symlink.
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(tools.join(".scrcpy-link"))
                .arg(&outside)
                .output()
                .unwrap()
                .status
                .success()
        );
        let zip = release();
        install(root.path(), &zip, &sha256_of(&zip)).unwrap();

        let mut left = entries(&tools);
        left.sort();
        let mut want = vec![".scrcpy", ".scrcpy-file", "scrcpy-3.0", "scrcpy-4.0"];
        if cfg!(windows) {
            want.insert(2, ".scrcpy-link");
        }
        assert_eq!(left, want);
        assert!(outside.join("keep").is_file(), "the link was not followed");
        assert!(root.path().join(".scrcpy-above").is_dir());
    }

    #[test]
    fn a_complete_folder_is_reused_without_network() {
        let root = tempfile::tempdir().unwrap();
        let zip = release();
        let dir = install(root.path(), &zip, &sha256_of(&zip)).unwrap();
        assert_eq!(
            ensure_package(root.path(), SCRCPY_SHA256, &no_network).unwrap(),
            dir
        );
    }

    #[test]
    fn a_second_caller_waits_for_the_running_download_and_uses_it() {
        use std::sync::mpsc;

        let root = tempfile::tempdir().unwrap();
        let zip = release();
        let sha = sha256_of(&zip);
        let (started, running) = mpsc::channel();
        let (release_first, held) = mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                let held = std::sync::Mutex::new(held);
                ensure_package(root.path(), &sha, &|path| {
                    started.send(()).unwrap();
                    held.lock().unwrap().recv().unwrap();
                    Ok(std::fs::write(path, &zip)?)
                })
            });
            running.recv().unwrap();
            let second = scope.spawn(|| ensure_package(root.path(), &sha, &no_network));
            std::thread::sleep(std::time::Duration::from_millis(200));
            let waited = !second.is_finished();
            release_first.send(()).unwrap();
            let dir = first.join().unwrap().unwrap();
            assert!(waited);
            assert_eq!(second.join().unwrap().unwrap(), dir);
        });
        assert_eq!(entries(&root.path().join("tools")), ["scrcpy-4.0"]);
    }

    #[test]
    fn device_state_matches_the_whole_serial() {
        let list = "HA1\tunauthorized\nHA12\tdevice\n";
        assert_eq!(device_state(list, "HA1"), Some("unauthorized"));
        assert_eq!(device_state(list, "HA12"), Some("device"));
        assert_eq!(device_state(list, "HA"), None);
    }
}
