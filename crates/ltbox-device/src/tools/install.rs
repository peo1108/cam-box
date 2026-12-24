//! Install APKs, app bundles (`.xapk`, `.apks`, `.apkm`) and their OBB files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ltbox_core::live_tr;
use thiserror::Error;

use crate::adb::AdbError;
use crate::tools::{DeviceShell, SameTablet, is_package_name};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstallFlags {
    pub replace: bool,
    pub downgrade: bool,
    pub grant: bool,
    pub test: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApkSet {
    pub apks: Vec<PathBuf>,
    /// (package, file)
    pub obbs: Vec<(String, PathBuf)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitApp {
    pub name: String,
    pub apks: Vec<PathBuf>,
}

#[derive(Debug, Error)]
pub enum InstallError {
    #[error(transparent)]
    Connection(#[from] AdbError),
    /// The device's own words.
    #[error("{0}")]
    Rejected(String),
    #[error("Bad package: {0}")]
    BadPackage(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

fn file_name(entry: &str) -> &str {
    entry.rsplit('/').next().unwrap_or(entry)
}

/// Base APK first, then by name. `base-master.apk` is bundletool's base and
/// only counts when there is no `base.apk`.
fn sort_apks<T>(apks: &mut [T], name: impl Fn(&T) -> String) {
    apks.sort_by_cached_key(|apk| {
        let full = name(apk).to_ascii_lowercase();
        let rank = match file_name(&full) {
            "base.apk" => 0,
            "base-master.apk" => 1,
            _ => 2,
        };
        (rank, full)
    });
}

/// The apps in the kit folder: one subfolder per app, holding its APKs.
pub fn read_kit(apps_dir: &Path) -> Vec<KitApp> {
    let Ok(dirs) = fs::read_dir(apps_dir) else {
        return Vec::new();
    };
    let mut kit: Vec<KitApp> = dirs
        .flatten()
        .filter_map(|dir| {
            let mut apks: Vec<PathBuf> = fs::read_dir(dir.path())
                .ok()?
                .flatten()
                .map(|file| file.path())
                .filter(|path| path.is_file() && has_extension(&path.to_string_lossy(), "apk"))
                .collect();
            sort_apks(&mut apks, |path| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
            (!apks.is_empty()).then(|| KitApp {
                name: dir.file_name().to_string_lossy().into_owned(),
                apks,
            })
        })
        .collect();
    kit.sort_by_cached_key(|app| (app.name.to_lowercase(), app.name.clone()));
    kit
}

/// Whether an entry name tries to leave the folder it is extracted to.
/// Expects `/` separators.
fn is_hostile(entry: &str) -> bool {
    entry.starts_with('/') || entry.contains(':') || entry.split('/').any(|part| part == "..")
}

/// Whether Windows treats `file` as a device, whatever its extension.
fn is_reserved_name(file: &str) -> bool {
    let stem = file.split('.').next().unwrap_or(file).to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            stem.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        )
}

/// The package an OBB entry belongs to (its parent folder), or `None` when the
/// package or file name is not safe to use on the device.
fn obb_package(entry: &str) -> Option<&str> {
    let mut parts = entry.rsplit('/');
    let file = parts.next()?;
    let package = parts.next()?;
    let safe_file = file
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    (safe_file && !is_reserved_name(file) && is_package_name(package)).then_some(package)
}

/// The APKs and OBBs of `file`. A plain `.apk` is used as it is; a bundle is
/// extracted under `scratch`.
pub fn open_package(file: &Path, scratch: &Path) -> Result<ApkSet, InstallError> {
    if has_extension(&file.to_string_lossy(), "apk") {
        fs::metadata(file)?;
        return Ok(ApkSet {
            apks: vec![file.to_path_buf()],
            obbs: Vec::new(),
        });
    }

    let bad = |why: String| InstallError::BadPackage(why);
    let mut zip = zip::ZipArchive::new(fs::File::open(file)?).map_err(|e| bad(e.to_string()))?;

    // (index, name). Every name is checked before anything is written.
    let mut apks = Vec::new();
    let mut obbs = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|e| bad(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|e| bad(e.to_string()))?
            .replace('\\', "/");
        let is_apk = has_extension(&name, "apk");
        if !is_apk && !has_extension(&name, "obb") {
            continue;
        }
        if is_hostile(&name) {
            return Err(bad(format!("unsafe entry name: {name}")));
        }
        if is_apk {
            apks.push((index, name));
        } else {
            obbs.push((index, name));
        }
    }

    // A bundletool `.apks` also carries whole-app APKs, which must not be mixed
    // with the splits.
    if apks.iter().any(|(_, name)| name.starts_with("splits/")) {
        apks.retain(|(_, name)| !name.starts_with("standalones/") && name != "universal.apk");
    }
    if apks.is_empty() {
        return Err(bad("no APK inside".into()));
    }
    sort_apks(&mut apks, |(_, name)| name.clone());

    // Entry names never become disk paths: each file gets its own folder and a
    // name that is generated or validated.
    let mut extract = |index: usize, name: &str| -> Result<PathBuf, InstallError> {
        let mut entry = zip.by_index(index).map_err(|e| bad(e.to_string()))?;
        let dir = scratch.join(index.to_string());
        fs::create_dir_all(&dir)?;
        let dest = dir.join(name);
        io::copy(&mut entry, &mut fs::File::create(&dest)?)?;
        Ok(dest)
    };

    let mut set = ApkSet {
        apks: Vec::with_capacity(apks.len()),
        obbs: Vec::new(),
    };
    for (index, _) in apks {
        set.apks.push(extract(index, "0.apk")?);
    }
    for (index, name) in obbs {
        let Some(package) = obb_package(&name) else {
            live_tr!("Install", "log_install_obb_skipped", name = name);
            continue;
        };
        let obb = extract(index, file_name(&name))?;
        set.obbs.push((package.to_string(), obb));
    }
    Ok(set)
}

fn succeeded(output: &str) -> bool {
    output
        .lines()
        .any(|line| line.trim().starts_with("Success"))
}

/// The session id in `Success: created install session [42]`.
fn session_id(output: &str) -> Option<u32> {
    let (_, rest) = output.split_once("Success: created install session [")?;
    rest.split_once(']')?.0.parse().ok()
}

/// Install the APKs of `set` in one session, then push its OBBs.
pub fn install(
    sh: &mut dyn DeviceShell,
    set: &ApkSet,
    flags: InstallFlags,
) -> Result<(), InstallError> {
    install_as(sh, set, flags, None)
}

/// [`install`], refused by the tablet at commit unless the APKs are those of
/// the `expected` package, when one is given.
pub fn install_as(
    sh: &mut dyn DeviceShell,
    set: &ApkSet,
    flags: InstallFlags,
    expected: Option<&str>,
) -> Result<(), InstallError> {
    if set.apks.is_empty() {
        return Err(InstallError::BadPackage("no APK to install".into()));
    }
    let named = set.obbs.iter().map(|(package, _)| package.as_str());
    if let Some(package) = named.chain(expected).find(|p| !is_package_name(p)) {
        return Err(InstallError::BadPackage(format!(
            "invalid package name: {package}"
        )));
    }
    let sizes = set
        .apks
        .iter()
        .map(|apk| fs::metadata(apk).map(|m| m.len()))
        .collect::<io::Result<Vec<u64>>>()?;

    let options: String = [
        (flags.replace, "-r "),
        (flags.downgrade, "-d "),
        (flags.grant, "-g "),
        (flags.test, "-t "),
    ]
    .iter()
    .filter_map(|&(on, option)| on.then_some(option))
    .collect();
    let only = expected.map_or_else(String::new, |package| format!("--pkg {package} "));
    let total: u64 = sizes.iter().sum();
    let created = sh.shell(&format!(
        "pm install-create {options}{only}--user 0 -S {total}"
    ))?;
    let Some(session) = session_id(&created) else {
        return Err(InstallError::Rejected(created));
    };

    let mut remotes = Vec::with_capacity(set.apks.len());
    let written = write_apks(sh, session, &set.apks, &sizes, &mut remotes);
    let (result, abandon) = match written {
        Ok(()) => (commit(sh, session), false),
        Err(e) => (Err(e), true),
    };

    // Cleanup is attempted even after a lost connection (a push can also fail
    // on a live one). A loss seen here replaces a rejection, so the caller
    // stops; it does not undo a committed install.
    let mut lost = None;
    if abandon {
        lost = sh.shell(&format!("pm install-abandon {session}")).err();
    }
    if let Err(e) = sh.shell(&format!("rm -f {}", remotes.join(" "))) {
        lost.get_or_insert(e);
    }
    match (result, lost) {
        (Err(InstallError::Rejected(_)), Some(e)) => return Err(e.into()),
        (result, _) => result?,
    }

    for (package, obb) in &set.obbs {
        push_obb(sh, package, obb)?;
    }
    Ok(())
}

fn write_apks(
    sh: &mut dyn DeviceShell,
    session: u32,
    apks: &[PathBuf],
    sizes: &[u64],
    remotes: &mut Vec<String>,
) -> Result<(), InstallError> {
    for (n, (apk, size)) in apks.iter().zip(sizes).enumerate() {
        // Generated, so no local file name ever reaches the shell.
        let remote = format!("/data/local/tmp/cambox-{}-{n}.apk", std::process::id());
        remotes.push(remote.clone());
        sh.push_file(apk, &remote)?;
        let output = sh.shell(&format!(
            "pm install-write -S {size} {session} {n}.apk {remote}"
        ))?;
        if !succeeded(&output) {
            return Err(InstallError::Rejected(output));
        }
    }
    Ok(())
}

fn commit(sh: &mut dyn DeviceShell, session: u32) -> Result<(), InstallError> {
    let output = sh.shell(&format!("pm install-commit {session}"))?;
    if succeeded(&output) {
        Ok(())
    } else {
        Err(InstallError::Rejected(output))
    }
}

fn push_obb(sh: &mut dyn DeviceShell, package: &str, obb: &Path) -> Result<(), InstallError> {
    let dir = format!("/sdcard/Android/obb/{package}/");
    let output = sh.shell(&format!("mkdir -p {dir}"))?;
    if !output.trim().is_empty() {
        return Err(InstallError::Rejected(output));
    }
    let name = obb.file_name().unwrap_or_default().to_string_lossy();
    sh.push_file(obb, &format!("{dir}{name}"))?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallItem {
    Kit(KitApp),
    File(PathBuf),
}

impl InstallItem {
    pub fn name(&self) -> String {
        match self {
            Self::Kit(app) => app.name.clone(),
            Self::File(file) => file
                .file_name()
                .unwrap_or(file.as_os_str())
                .to_string_lossy()
                .into_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    Done,
    /// The device's own words, or why the file could not be read.
    Failed(String),
    NotRun,
}

/// Install a kit app over any older copy, with all permissions. Chrome also
/// becomes the default browser.
pub fn install_kit_app(sh: &mut dyn DeviceShell, app: &KitApp) -> Result<(), InstallError> {
    let set = ApkSet {
        apks: app.apks.clone(),
        obbs: Vec::new(),
    };
    let flags = InstallFlags {
        replace: true,
        grant: true,
        ..InstallFlags::default()
    };
    install(sh, &set, flags)?;
    if app.name.to_ascii_lowercase().contains("chrome") {
        // The app is installed by now, so nothing here fails it.
        let reason = match sh
            .shell("cmd role add-role-holder android.app.role.BROWSER com.android.chrome 0")
        {
            Ok(output) => output.trim().to_string(),
            Err(e) => e.to_string(),
        };
        if !reason.is_empty() {
            live_tr!("Install", "log_install_browser_failed", reason = reason);
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    pub items: Vec<(String, InstallOutcome)>,
    pub connection_lost: bool,
}

/// Install each item in turn. After each one the tablet with `serial` must
/// still answer; once it does not, the rest are not run.
/// Bundles are extracted under `scratch`, which this owns: it is deleted before
/// the run and after every item. `on_item` gets each item's index and name,
/// without an outcome when it starts and with one when it is decided.
pub fn install_batch(
    sh: &mut dyn DeviceShell,
    serial: &str,
    items: &[InstallItem],
    flags: InstallFlags,
    scratch: &Path,
    on_item: &mut dyn FnMut(usize, &str, Option<&InstallOutcome>),
) -> InstallReport {
    let clear = || {
        // Usually not there: only bundles extract anything.
        let _ = fs::remove_dir_all(scratch);
    };
    clear();
    let mut sh = SameTablet::new(sh, serial);
    let mut results = Vec::with_capacity(items.len());
    for (n, item) in items.iter().enumerate() {
        let name = item.name();
        let outcome = if sh.lost() {
            InstallOutcome::NotRun
        } else {
            on_item(n, &name, None);
            let result = match item {
                InstallItem::Kit(app) => install_kit_app(&mut sh, app),
                InstallItem::File(file) => {
                    open_package(file, scratch).and_then(|set| install(&mut sh, &set, flags))
                }
            };
            clear();
            sh.answers();
            match result {
                Ok(()) => InstallOutcome::Done,
                Err(e) => InstallOutcome::Failed(e.to_string()),
            }
        };
        on_item(n, &name, Some(&outcome));
        results.push((name, outcome));
    }
    InstallReport {
        items: results,
        connection_lost: sh.lost(),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::tools::{Event, FakeShell};

    /// A zip at `<dir>/<name>`; each entry holds its own name.
    fn bundle(dir: &Path, name: &str, entries: &[&str]) -> PathBuf {
        let path = dir.join(name);
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for entry in entries {
            zip.start_file(*entry, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(entry.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn open(entries: &[&str]) -> (tempfile::TempDir, Result<ApkSet, InstallError>) {
        let dir = tempfile::tempdir().unwrap();
        let file = bundle(dir.path(), "app.xapk", entries);
        let set = open_package(&file, &dir.path().join("scratch"));
        (dir, set)
    }

    /// The bundle entry each extracted file came from.
    fn contents<'a>(files: impl IntoIterator<Item = &'a PathBuf>) -> Vec<String> {
        files
            .into_iter()
            .map(|file| fs::read_to_string(file).unwrap())
            .collect()
    }

    #[test]
    fn a_plain_apk_is_passed_through() {
        let dir = tempfile::tempdir().unwrap();
        let apk = dir.path().join("Ứng dụng.APK");
        fs::write(&apk, "x").unwrap();
        let set = open_package(&apk, &dir.path().join("scratch")).unwrap();
        assert_eq!(set.apks, [apk]);
        assert!(set.obbs.is_empty());
    }

    #[test]
    fn a_missing_file_is_an_io_error() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["gone.apk", "gone.xapk"] {
            let got = open_package(&dir.path().join(name), dir.path());
            assert!(matches!(got, Err(InstallError::Io(_))), "{got:?}");
        }
    }

    #[test]
    fn an_xapk_yields_base_first_and_its_obbs() {
        let (_dir, set) = open(&[
            "a_config.apk",
            "Android/obb/com.foo.game/main.1.com.foo.game.obb",
            "manifest.json",
            "base.apk",
        ]);
        let set = set.unwrap();
        assert_eq!(contents(&set.apks), ["base.apk", "a_config.apk"]);
        assert_eq!(set.obbs.len(), 1);
        let (package, obb) = &set.obbs[0];
        assert_eq!(package, "com.foo.game");
        assert_eq!(obb.file_name().unwrap(), "main.1.com.foo.game.obb");
        assert_eq!(
            contents([obb]),
            ["Android/obb/com.foo.game/main.1.com.foo.game.obb"]
        );
    }

    #[test]
    fn splits_win_over_standalones_and_universal() {
        let (_dir, set) = open(&[
            "standalones/standalone-xxhdpi.apk",
            "splits/base-de.apk",
            "universal.apk",
            "splits/base-master.apk",
            "asset-slices/textures-master.apk",
        ]);
        assert_eq!(
            contents(&set.unwrap().apks),
            [
                "splits/base-master.apk",
                "asset-slices/textures-master.apk",
                "splits/base-de.apk"
            ]
        );
    }

    #[test]
    fn equal_file_names_are_kept_apart() {
        let (_dir, set) = open(&["a/x.apk", "b/x.apk"]);
        assert_eq!(contents(&set.unwrap().apks), ["a/x.apk", "b/x.apk"]);

        // One file on a case-insensitive disk.
        let (_dir, set) = open(&["X.apk", "x.apk"]);
        assert_eq!(contents(&set.unwrap().apks), ["X.apk", "x.apk"]);
    }

    #[test]
    fn entry_names_windows_cannot_create_still_install() {
        let (_dir, set) = open(&["what?.apk", "a*b/\"c\".apk"]);
        assert_eq!(contents(&set.unwrap().apks), ["a*b/\"c\".apk", "what?.apk"]);
    }

    #[test]
    fn a_traversing_entry_is_an_error_and_writes_nothing() {
        for evil in [
            "../x.apk",
            "a/../../../x.apk",
            "..\\x.apk",
            "../x.obb",
            "a/C:x.apk",
            "splits/D:/Windows/x.apk",
            "/x.apk",
            "\\x.apk",
            "a\\C:\\x.obb",
        ] {
            let (dir, set) = open(&["base.apk", evil]);
            assert!(matches!(set, Err(InstallError::BadPackage(_))), "{set:?}");
            let left: Vec<_> = fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            assert_eq!(left, ["app.xapk"], "{evil}");
        }
    }

    #[test]
    fn a_bundle_without_apks_or_not_a_zip_is_bad() {
        let (_dir, set) = open(&["manifest.json"]);
        assert!(matches!(set, Err(InstallError::BadPackage(_))), "{set:?}");

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app.apkm");
        fs::write(&file, "not a zip").unwrap();
        let set = open_package(&file, dir.path());
        assert!(matches!(set, Err(InstallError::BadPackage(_))), "{set:?}");
    }

    #[test]
    fn unsafe_obbs_are_skipped() {
        let (_dir, set) = open(&[
            "base.apk",
            "loose.obb",
            "Android/obb/not a package/main.obb",
            "Android/obb/com.foo;reboot/main.obb",
            "Android/obb/com.foo/bad name.obb",
            "Android/obb/com.foo/patch-2_a.obb",
        ]);
        let obbs = set.unwrap().obbs;
        assert_eq!(
            contents(obbs.iter().map(|(_, file)| file)),
            ["Android/obb/com.foo/patch-2_a.obb"]
        );
    }

    #[test]
    fn reserved_windows_names_are_skipped() {
        for name in [
            "CON",
            "prn.obb",
            "Aux.1.obb",
            "nul.obb",
            "COM1.obb",
            "lpt9.obb",
        ] {
            assert!(is_reserved_name(name), "{name}");
        }
        for name in [
            "main.obb",
            "console.obb",
            "com.obb",
            "com0.obb",
            "lpt10.obb",
        ] {
            assert!(!is_reserved_name(name), "{name}");
        }
        let (_dir, set) = open(&["base.apk", "Android/obb/com.foo/Nul.obb"]);
        assert!(set.unwrap().obbs.is_empty());
    }

    #[test]
    fn a_kit_is_sorted_and_skips_folders_without_apks() {
        let dir = tempfile::tempdir().unwrap();
        for file in [
            "zalo/zalo.apk",
            "Chrome/config.vi.apk",
            "Chrome/base.apk",
            "Chrome/note.txt",
            "empty/readme.txt",
            "loose.apk",
        ] {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let chrome = dir.path().join("Chrome");
        assert_eq!(
            read_kit(dir.path()),
            [
                KitApp {
                    name: "Chrome".into(),
                    apks: vec![chrome.join("base.apk"), chrome.join("config.vi.apk")],
                },
                KitApp {
                    name: "zalo".into(),
                    apks: vec![dir.path().join("zalo").join("zalo.apk")],
                },
            ]
        );
        assert!(read_kit(&dir.path().join("missing")).is_empty());
    }

    const CREATE: &str = "pm install-create -r -g --user 0 -S 7";
    const CREATED: &str = "Success: created install session [42]";
    const COMMIT: &str = "pm install-commit 42";
    const ABANDON: &str = "pm install-abandon 42";
    const FLAGS: InstallFlags = InstallFlags {
        replace: true,
        downgrade: false,
        grant: true,
        test: false,
    };

    fn remote(n: usize) -> String {
        format!("/data/local/tmp/cambox-{}-{n}.apk", std::process::id())
    }

    fn write(n: usize, size: u64) -> String {
        format!("pm install-write -S {size} 42 {n}.apk {}", remote(n))
    }

    fn remove(count: usize) -> String {
        format!(
            "rm -f {}",
            (0..count).map(remote).collect::<Vec<_>>().join(" ")
        )
    }

    fn shell(cmd: impl Into<String>) -> Event {
        Event::Shell(cmd.into())
    }

    /// Two APKs of 3 and 4 bytes and one OBB.
    fn set(dir: &Path) -> ApkSet {
        let apks = vec![dir.join("Ứng dụng 'a' b.apk"), dir.join("split.apk")];
        fs::write(&apks[0], "abc").unwrap();
        fs::write(&apks[1], "abcd").unwrap();
        let obb = dir.join("main.obb");
        fs::write(&obb, "o").unwrap();
        ApkSet {
            apks,
            obbs: vec![("com.foo".into(), obb)],
        }
    }

    /// A shell that accepts the session and both writes.
    fn written_shell() -> FakeShell {
        let mut sh = FakeShell::default();
        sh.reply(CREATE, CREATED);
        sh.reply(&write(0, 3), "Success: streamed 3 bytes");
        sh.reply(&write(1, 4), "Success: streamed 4 bytes");
        sh
    }

    #[test]
    fn a_session_writes_each_apk_commits_cleans_up_then_pushes_obbs() {
        let dir = tempfile::tempdir().unwrap();
        let set = set(dir.path());
        let mut sh = written_shell();
        sh.reply(COMMIT, "Success");
        sh.reply(&remove(2), "");
        sh.reply("mkdir -p /sdcard/Android/obb/com.foo/", "");
        install(&mut sh, &set, FLAGS).unwrap();
        assert_eq!(
            sh.log,
            [
                shell(CREATE),
                Event::Push(set.apks[0].clone(), remote(0)),
                shell(write(0, 3)),
                Event::Push(set.apks[1].clone(), remote(1)),
                shell(write(1, 4)),
                shell(COMMIT),
                shell(remove(2)),
                shell("mkdir -p /sdcard/Android/obb/com.foo/"),
                Event::Push(
                    set.obbs[0].1.clone(),
                    "/sdcard/Android/obb/com.foo/main.obb".into()
                ),
            ]
        );
    }

    #[test]
    fn every_flag_is_passed() {
        let dir = tempfile::tempdir().unwrap();
        let cmd = "pm install-create -r -d -g -t --user 0 -S 7";
        let mut sh = FakeShell::default();
        sh.reply(cmd, "Error: no space");
        let flags = InstallFlags {
            downgrade: true,
            test: true,
            ..FLAGS
        };
        let got = install(&mut sh, &set(dir.path()), flags);
        assert!(
            matches!(&got, Err(InstallError::Rejected(t)) if t == "Error: no space"),
            "{got:?}"
        );
        assert_eq!(sh.log, [shell(cmd)]);
    }

    #[test]
    fn a_failed_write_abandons_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = FakeShell::default();
        sh.reply(CREATE, CREATED);
        sh.reply(&write(0, 3), "Failure [INSTALL_FAILED_INVALID_APK]");
        sh.reply(ABANDON, "Success");
        sh.reply(&remove(1), "");
        let got = install(&mut sh, &set(dir.path()), FLAGS);
        assert!(
            matches!(&got, Err(InstallError::Rejected(t)) if t == "Failure [INSTALL_FAILED_INVALID_APK]"),
            "{got:?}"
        );
        assert_eq!(sh.log[3..], [shell(ABANDON), shell(remove(1))]);
    }

    #[test]
    fn a_failed_commit_cleans_up_and_returns_the_device_text() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = written_shell();
        sh.reply(COMMIT, "Failure [INSTALL_FAILED_VERSION_DOWNGRADE]");
        sh.reply(&remove(2), "");
        let got = install(&mut sh, &set(dir.path()), FLAGS);
        assert!(
            matches!(&got, Err(InstallError::Rejected(t)) if t == "Failure [INSTALL_FAILED_VERSION_DOWNGRADE]"),
            "{got:?}"
        );
        // Nothing follows the cleanup: no abandon, no OBB.
        assert_eq!(sh.log.last(), Some(&shell(remove(2))));
    }

    #[test]
    fn a_lost_connection_is_reported_over_failed_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = FakeShell::default();
        sh.reply(CREATE, CREATED);
        sh.fail_push(&remote(0));
        sh.fail(ABANDON);
        sh.fail(&remove(1));
        let got = install(&mut sh, &set(dir.path()), FLAGS);
        assert!(matches!(got, Err(InstallError::Connection(_))), "{got:?}");
        assert_eq!(sh.log.len(), 4);
    }

    #[test]
    fn a_connection_lost_during_cleanup_replaces_a_rejection() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = written_shell();
        sh.reply(COMMIT, "Failure [NOPE]");
        sh.fail(&remove(2));
        let got = install(&mut sh, &set(dir.path()), FLAGS);
        assert!(matches!(got, Err(InstallError::Connection(_))), "{got:?}");
    }

    #[test]
    fn a_refused_obb_folder_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = written_shell();
        sh.reply(COMMIT, "Success");
        sh.reply(&remove(2), "");
        sh.reply("mkdir -p /sdcard/Android/obb/com.foo/", "Permission denied");
        let got = install(&mut sh, &set(dir.path()), FLAGS);
        assert!(matches!(got, Err(InstallError::Rejected(_))), "{got:?}");
    }

    #[test]
    fn a_failed_cleanup_does_not_undo_a_committed_install() {
        let dir = tempfile::tempdir().unwrap();
        let mut set = set(dir.path());
        set.obbs.clear();
        let mut sh = written_shell();
        sh.reply(COMMIT, "Success");
        sh.fail(&remove(2));
        install(&mut sh, &set, FLAGS).unwrap();
    }

    #[test]
    fn a_connection_lost_during_abandon_replaces_a_rejection() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = FakeShell::default();
        sh.reply(CREATE, CREATED);
        sh.reply(&write(0, 3), "Failure [NOPE]");
        sh.fail(ABANDON);
        sh.fail(&remove(1));
        let got = install(&mut sh, &set(dir.path()), FLAGS);
        assert!(matches!(got, Err(InstallError::Connection(_))), "{got:?}");
        assert_eq!(sh.log[3..], [shell(ABANDON), shell(remove(1))]);
    }

    #[test]
    fn an_invalid_obb_package_sends_no_command() {
        let dir = tempfile::tempdir().unwrap();
        let mut set = set(dir.path());
        set.obbs[0].0 = "com.foo;reboot".into();
        let mut sh = FakeShell::default();
        let got = install(&mut sh, &set, FLAGS);
        assert!(matches!(got, Err(InstallError::BadPackage(_))), "{got:?}");
        assert!(sh.log.is_empty());
    }

    const BROWSER: &str = "cmd role add-role-holder android.app.role.BROWSER com.android.chrome 0";

    /// A kit app of one 3-byte APK.
    fn kit(dir: &Path, name: &str) -> KitApp {
        let apk = dir.join(format!("{name}.apk"));
        fs::write(&apk, "abc").unwrap();
        KitApp {
            name: name.into(),
            apks: vec![apk],
        }
    }

    /// Script one accepted or refused single-APK install of 3 bytes.
    fn script(sh: &mut FakeShell, options: &str, commit: &str) {
        sh.reply(
            &format!("pm install-create {options}--user 0 -S 3"),
            CREATED,
        );
        sh.reply(&write(0, 3), "Success");
        sh.reply(COMMIT, commit);
        sh.reply(&remove(1), "");
    }

    #[test]
    fn kit_installs_replace_and_grant_and_chrome_becomes_the_browser() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = FakeShell::default();
        script(&mut sh, "-r -g ", "Success");
        sh.reply(BROWSER, "");
        install_kit_app(&mut sh, &kit(dir.path(), "Google Chrome")).unwrap();
        assert_eq!(sh.log.last(), Some(&shell(BROWSER)));

        let mut sh = FakeShell::default();
        script(&mut sh, "-r -g ", "Success");
        install_kit_app(&mut sh, &kit(dir.path(), "zalo")).unwrap();

        // A refused Chrome is not made the browser.
        let mut sh = FakeShell::default();
        script(&mut sh, "-r -g ", "Failure [NOPE]");
        assert!(install_kit_app(&mut sh, &kit(dir.path(), "chrome")).is_err());
    }

    const SERIALNO: &str = "getprop ro.serialno";

    fn batch(sh: &mut FakeShell, items: &[InstallItem], scratch: &Path) -> InstallReport {
        let flags = InstallFlags {
            replace: true,
            ..InstallFlags::default()
        };
        let mut seen = Vec::new();
        let report = install_batch(sh, "SER", items, flags, scratch, &mut |n, name, outcome| {
            if let Some(outcome) = outcome {
                assert_eq!(n, seen.len());
                seen.push((name.to_string(), outcome.clone()));
            }
        });
        assert_eq!(seen, report.items);
        report
    }

    /// A file of 3 bytes to install.
    fn file(dir: &Path, name: &str) -> InstallItem {
        let apk = dir.join(name);
        fs::write(&apk, "abc").unwrap();
        InstallItem::File(apk)
    }

    fn outcomes(report: &InstallReport) -> Vec<&InstallOutcome> {
        report.items.iter().map(|(_, outcome)| outcome).collect()
    }

    fn sessions(sh: &FakeShell) -> usize {
        sh.log
            .iter()
            .filter(|e| matches!(e, Event::Shell(c) if c.starts_with("pm install-create")))
            .count()
    }

    #[test]
    fn a_rejected_app_does_not_stop_the_next_and_scratch_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let scratch = dir.path().join("scratch");
        // Left over from an interrupted run.
        fs::create_dir_all(scratch.join("old")).unwrap();
        let xapk = bundle(dir.path(), "a.xapk", &["base.apk"]);
        let apk = dir.path().join("Ứng dụng.apk");
        fs::write(&apk, "abc").unwrap();
        let mut sh = FakeShell::default();
        sh.reply("pm install-create -r --user 0 -S 8", CREATED);
        sh.reply(&write(0, 8), "Success");
        sh.reply(COMMIT, "Failure [INSTALL_FAILED_OLDER_SDK]");
        sh.reply(&remove(1), "");
        sh.reply(SERIALNO, "SER");
        script(&mut sh, "-r ", "Success");
        sh.reply(SERIALNO, "SER");
        let got = batch(
            &mut sh,
            &[InstallItem::File(xapk), InstallItem::File(apk.clone())],
            &scratch,
        );
        assert_eq!(
            got.items,
            [
                (
                    "a.xapk".into(),
                    InstallOutcome::Failed("Failure [INSTALL_FAILED_OLDER_SDK]".into())
                ),
                ("Ứng dụng.apk".into(), InstallOutcome::Done),
            ]
        );
        assert!(!got.connection_lost);
        assert!(!scratch.exists());
        assert!(apk.exists(), "the user's own file is not scratch");
    }

    #[test]
    fn a_failed_push_on_a_live_tablet_fails_only_its_item() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = FakeShell::default();
        sh.reply("pm install-create -r --user 0 -S 3", CREATED);
        sh.fail_push(&remote(0));
        sh.reply(SERIALNO, "SER");
        sh.reply(ABANDON, "Success");
        sh.reply(&remove(1), "");
        sh.reply(SERIALNO, "SER");
        script(&mut sh, "-r ", "Success");
        sh.reply(SERIALNO, "SER");
        let got = batch(
            &mut sh,
            &[file(dir.path(), "a.apk"), file(dir.path(), "b.apk")],
            &dir.path().join("scratch"),
        );
        assert_eq!(
            outcomes(&got),
            [
                &InstallOutcome::Failed("Command failed: push failed".into()),
                &InstallOutcome::Done
            ]
        );
        assert!(!got.connection_lost);
    }

    #[test]
    fn a_drop_on_the_browser_command_keeps_chrome_as_installed() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = FakeShell::default();
        script(&mut sh, "-r -g ", "Success");
        sh.fail(BROWSER);
        sh.fail(SERIALNO);
        let got = batch(
            &mut sh,
            &[
                InstallItem::Kit(kit(dir.path(), "chrome")),
                InstallItem::Kit(kit(dir.path(), "two")),
            ],
            &dir.path().join("scratch"),
        );
        assert_eq!(
            outcomes(&got),
            [&InstallOutcome::Done, &InstallOutcome::NotRun]
        );
        assert!(got.connection_lost);
        assert_eq!(sessions(&sh), 1);
    }

    #[test]
    fn a_drop_during_cleanup_after_a_commit_stops_the_batch() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = FakeShell::default();
        sh.reply("pm install-create -r --user 0 -S 3", CREATED);
        sh.reply(&write(0, 3), "Success");
        sh.reply(COMMIT, "Success");
        sh.fail(&remove(1));
        sh.fail(SERIALNO);
        let got = batch(
            &mut sh,
            &[file(dir.path(), "a.apk"), file(dir.path(), "b.apk")],
            &dir.path().join("scratch"),
        );
        assert_eq!(
            outcomes(&got),
            [&InstallOutcome::Done, &InstallOutcome::NotRun]
        );
        assert!(got.connection_lost);
        assert_eq!(sessions(&sh), 1);
    }

    #[test]
    fn a_drop_on_the_last_item_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = FakeShell::default();
        sh.fail("pm install-create -r --user 0 -S 3");
        sh.fail(SERIALNO);
        let got = batch(
            &mut sh,
            &[file(dir.path(), "a.apk")],
            &dir.path().join("scratch"),
        );
        assert!(matches!(outcomes(&got)[..], [InstallOutcome::Failed(_)]));
        assert!(got.connection_lost);
    }

    #[test]
    fn a_replacement_tablet_is_sent_no_install() {
        let dir = tempfile::tempdir().unwrap();
        let items = [file(dir.path(), "a.apk"), file(dir.path(), "b.apk")];
        let scratch = dir.path().join("scratch");

        // Swapped between two items.
        let mut sh = FakeShell::default();
        script(&mut sh, "-r ", "Success");
        sh.reply(SERIALNO, "OTHER");
        let got = batch(&mut sh, &items, &scratch);
        assert_eq!(
            outcomes(&got),
            [&InstallOutcome::Done, &InstallOutcome::NotRun]
        );
        assert!(got.connection_lost);
        assert_eq!(sh.log.last(), Some(&shell(SERIALNO)));
        assert_eq!(sessions(&sh), 1);

        // Swapped in the middle of one: not even its cleanup follows.
        let mut sh = FakeShell::default();
        sh.reply("pm install-create -r --user 0 -S 3", CREATED);
        sh.fail_push(&remote(0));
        sh.reply(SERIALNO, "OTHER");
        let got = batch(&mut sh, &items, &scratch);
        assert!(matches!(
            outcomes(&got)[..],
            [InstallOutcome::Failed(_), InstallOutcome::NotRun]
        ));
        assert!(got.connection_lost);
        assert_eq!(sh.log.last(), Some(&shell(SERIALNO)));
        assert_eq!(sh.log.len(), 3);
    }

    #[test]
    fn an_unreadable_serial_is_judged_by_the_one_the_connection_holds() {
        let dir = tempfile::tempdir().unwrap();
        let items = [file(dir.path(), "a.apk"), file(dir.path(), "b.apk")];
        let mut sh = FakeShell {
            serial: Some("SER".into()),
            ..FakeShell::default()
        };
        script(&mut sh, "-r ", "Success");
        sh.reply(SERIALNO, "");
        script(&mut sh, "-r ", "Success");
        sh.reply(SERIALNO, "");
        let got = batch(&mut sh, &items, &dir.path().join("scratch"));
        assert!(!got.connection_lost, "{got:?}");
    }

    #[test]
    fn a_blocked_command_says_so_in_the_users_language() {
        let mut sh = FakeShell::default();
        sh.fail("a");
        sh.fail(SERIALNO);
        let mut sh = SameTablet::new(&mut sh, "SER");
        assert!(sh.shell("a").is_err());
        let why = sh.shell("b").unwrap_err().to_string();
        assert_eq!(why, "err_tools_tablet_gone");
    }

    #[test]
    fn the_package_is_named_to_the_tablet_only_when_one_is_expected() {
        let dir = tempfile::tempdir().unwrap();
        for (expected, options) in [
            (Some("com.android.vending"), "-r --pkg com.android.vending "),
            (None, "-r "),
        ] {
            let mut sh = FakeShell::default();
            sh.reply(&format!("pm install-create {options}--user 0 -S 3"), "no");
            let got = install_as(
                &mut sh,
                &ApkSet {
                    apks: match file(dir.path(), "a.apk") {
                        InstallItem::File(path) => vec![path],
                        InstallItem::Kit(app) => app.apks,
                    },
                    obbs: Vec::new(),
                },
                InstallFlags {
                    replace: true,
                    ..InstallFlags::default()
                },
                expected,
            );
            assert!(got.is_err());
        }
        let mut sh = FakeShell::default();
        let set = ApkSet {
            apks: vec![dir.path().join("a.apk")],
            obbs: Vec::new(),
        };
        let got = install_as(&mut sh, &set, InstallFlags::default(), Some("a; reboot"));
        assert!(got.is_err());
        assert!(sh.log.is_empty());
    }

    #[test]
    fn a_lost_connection_stops_the_batch() {
        let dir = tempfile::tempdir().unwrap();
        let mut sh = FakeShell::default();
        sh.fail("pm install-create -r -g --user 0 -S 3");
        sh.fail(SERIALNO);
        let got = batch(
            &mut sh,
            &[
                InstallItem::Kit(kit(dir.path(), "one")),
                InstallItem::Kit(kit(dir.path(), "two")),
            ],
            &dir.path().join("scratch"),
        );
        assert!(
            matches!(&got.items[0].1, InstallOutcome::Failed(_)),
            "{got:?}"
        );
        assert_eq!(got.items[1], ("two".into(), InstallOutcome::NotRun));
        assert!(got.connection_lost);
        assert_eq!(sh.log.len(), 2);
    }
}
