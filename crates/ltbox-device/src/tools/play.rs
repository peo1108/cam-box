//! Turn the ROM's Google Play stub into the real app, and download APKs.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ltbox_core::downloader::{DownloadEvent, stream_with_progress};
use ltbox_core::{live, live_tr};

use crate::adb::AdbError;
use crate::tools::install::open_package;
use crate::tools::setup::{Broken, StepOutcome, StepResult, failed, install_replacing, reason};
use crate::tools::{DeviceShell, is_package_name};

pub trait ApkFetcher {
    /// The newest APK or bundle of `package`, saved under `dir`. The error is
    /// readable text.
    fn fetch(&self, package: &str, dir: &Path) -> Result<PathBuf, String>;
}

/// `/b/APK/` serves only the base APK of a split app, which the tablet refuses.
/// `/b/XAPK/` serves the whole bundle, or the plain APK when there are no splits.
const HOSTS: [&str; 2] = [
    "https://d.apkpure.net/b/XAPK/",
    "https://d.cdnpure.com/b/XAPK/",
];
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0 Safari/537.36";
const CACHE_AGE: Duration = Duration::from_secs(3 * 24 * 60 * 60);

pub struct HttpApkFetcher;

impl ApkFetcher for HttpApkFetcher {
    fn fetch(&self, package: &str, dir: &Path) -> Result<PathBuf, String> {
        // The hosts refuse the app's own user agent.
        let agent = ureq::Agent::config_builder()
            .user_agent(BROWSER_UA)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(600)))
            .build()
            .new_agent();
        fetch_apk(package, dir, &|url, dest| {
            let progress_key = ltbox_core::live_sink::progress_key("apk-download");
            stream_with_progress(&agent, url, dest, |event| match event {
                DownloadEvent::Start => {
                    live_tr!("Download", "live_download_start", name = package, url = url);
                }
                DownloadEvent::ProgressPct { pct, .. } => {
                    ltbox_core::live_sink::progress(&progress_key, format!("[Download] {pct}%"));
                }
                _ => {}
            })
            .map_err(|e| e.to_string())
        })
    }
}

/// `download` must leave `dest` untouched when it fails.
fn fetch_apk(
    package: &str,
    dir: &Path,
    download: &dyn Fn(&str, &Path) -> Result<(), String>,
) -> Result<PathBuf, String> {
    if !is_package_name(package) {
        return Err(format!("invalid package name: {package}"));
    }
    // `open_package` tells a bundle from an APK by the extension.
    let apk = dir.join(format!("{package}.apk"));
    let bundle = dir.join(format!("{package}.xapk"));
    for cached in [&apk, &bundle] {
        let fresh = fs::metadata(cached)
            .and_then(|m| m.modified())
            .is_ok_and(|time| time.elapsed().is_ok_and(|age| age < CACHE_AGE));
        if fresh {
            if is_plain_apk(cached).is_some() {
                return Ok(cached.clone());
            }
            let _ = fs::remove_file(cached);
        }
    }

    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = dir.join(format!("{package}.download"));
    let mut errors = Vec::new();
    for host in HOSTS {
        let url = format!("{host}{package}?version=latest");
        let error = match download(&url, &part) {
            Ok(()) => match is_plain_apk(&part) {
                Some(plain) => {
                    let (dest, stale) = if plain {
                        (&apk, &bundle)
                    } else {
                        (&bundle, &apk)
                    };
                    let _ = fs::remove_file(stale);
                    fs::rename(&part, dest).map_err(|e| e.to_string())?;
                    return Ok(dest.clone());
                }
                None => {
                    let _ = fs::remove_file(&part);
                    reason("setup_download_not_apk", &url)
                }
            },
            Err(e) => e,
        };
        live!("[Download] {error}");
        errors.push(error);
    }
    Err(errors.join("\n"))
}

/// Whether the zip at `path` is a single APK rather than a bundle; `None` when
/// it is not a zip.
fn is_plain_apk(path: &Path) -> Option<bool> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path).ok()?).ok()?;
    Some(zip.by_name("AndroidManifest.xml").is_ok())
}

const PLAY: &str = "com.android.vending";
const GMS_CORE: [&str; 3] = ["com.google.android.gsf", "com.google.android.gms", PLAY];
const GMS_EXTRA: [&str; 4] = [
    "com.google.android.ext.shared",
    "com.google.android.configupdater",
    "com.google.android.onetimeinitializer",
    "com.google.android.partnersetup",
];

pub(crate) fn has_package(sh: &mut dyn DeviceShell, package: &str) -> Result<bool, AdbError> {
    let path = sh.shell(&format!("pm path {package}"))?;
    Ok(path.trim().starts_with("package:"))
}

/// The real Play is an update over the stub, so its code is under `/data/app`.
pub(crate) fn has_real_play(sh: &mut dyn DeviceShell) -> Result<bool, AdbError> {
    Ok(sh.shell(&format!("pm path {PLAY}"))?.contains("/data/app/"))
}

/// Whether `package` ended up enabled.
fn enable(sh: &mut dyn DeviceShell, package: &str) -> Result<bool, AdbError> {
    if !has_package(sh, package)? {
        sh.shell(&format!("cmd package install-existing --user 0 {package}"))?;
        if !has_package(sh, package)? {
            return Ok(false);
        }
    }
    let enabled = |output: String| output.to_ascii_lowercase().contains("new state: enabled");
    if enabled(sh.shell(&format!("pm enable --user 0 {package}"))?) {
        return Ok(true);
    }
    // Disabled by the system: the shell user may not undo that, root may.
    Ok(enabled(
        sh.shell(&format!("su -c 'pm enable --user 0 {package}'"))?,
    ))
}

fn version(sh: &mut dyn DeviceShell, package: &str) -> Result<String, AdbError> {
    let line = sh.shell(&format!("dumpsys package {package} | grep -m1 versionName"))?;
    let version = line
        .split_once("versionName=")
        .and_then(|(_, rest)| rest.split_whitespace().next());
    Ok(version.unwrap_or("?").to_string())
}

/// Install the download `file`, which must be `package`. The inner error is why
/// it was not installed; the file is then deleted, so the next try downloads
/// again.
pub(crate) fn install_download(
    sh: &mut dyn DeviceShell,
    file: &Path,
    package: &str,
) -> Result<Result<(), String>, Broken> {
    let installed = install_file(sh, file, package)?;
    if installed.is_err() {
        let _ = fs::remove_file(file);
    }
    Ok(installed)
}

fn install_file(
    sh: &mut dyn DeviceShell,
    file: &Path,
    package: &str,
) -> Result<Result<(), String>, Broken> {
    let scratch = match tempfile::tempdir() {
        Ok(scratch) => scratch,
        Err(e) => return Ok(Err(e.to_string())),
    };
    match open_package(file, scratch.path()) {
        Ok(mut set) => {
            // Neither Play nor Laban Key needs an OBB, and a download must not
            // choose what else is written to the tablet.
            set.obbs.clear();
            // The tablet refuses another package (`--pkg`); the signature is
            // only checked against the same app already installed.
            install_replacing(sh, &set, Some(package))
        }
        Err(e) => Ok(Err(e.to_string())),
    }
}

pub(crate) fn play(
    sh: &mut dyn DeviceShell,
    downloads: &Path,
    fetch: &dyn ApkFetcher,
) -> StepResult {
    let mut missing = Vec::new();
    for package in GMS_CORE {
        if !enable(sh, package)? {
            missing.push(package);
        }
    }
    for package in GMS_EXTRA {
        enable(sh, package)?;
    }
    if !missing.is_empty() {
        return Ok(failed("setup_play_core", &missing.join(", ")));
    }

    if !has_real_play(sh)? {
        let file = match fetch.fetch(PLAY, downloads) {
            Ok(file) => file,
            Err(e) => return Ok(failed("setup_play_download", &e)),
        };
        if let Err(why) = install_download(sh, &file, PLAY)? {
            return Ok(failed("setup_play_install", &why));
        }
        if !has_real_play(sh)? {
            return Ok(failed(
                "setup_play_stub",
                &sh.shell(&format!("pm path {PLAY}"))?,
            ));
        }
    }
    let version = version(sh, PLAY)?;
    // ZUI blocks Play until "Google Basic Services" is switched on, and that
    // screen can only be reached by hand from here.
    sh.shell("am start -n 'com.android.settings/.Settings$AppDashboardActivity'")?;
    live_tr!("Setup", "setup_play_enable_services");
    Ok(StepOutcome::Done(version))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Write;

    use super::*;

    const PKG: &str = "com.android.vending";

    fn zip_bytes(entry: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(entry, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap().into_inner()
    }

    /// Weekly network test (CI runs it via `weekly_fetch`): Laban Key needs its
    /// split APKs, so the download must be the whole bundle.
    #[test]
    #[ignore = "weekly_fetch: downloads Laban Key"]
    fn weekly_fetch_laban_key_has_its_splits() {
        let dir = tempfile::tempdir().unwrap();
        let file = HttpApkFetcher
            .fetch("com.vng.inputmethod.labankey", dir.path())
            .unwrap();
        let set = open_package(&file, &dir.path().join("scratch")).unwrap();
        assert!(set.apks.len() > 1, "only the base APK: {set:?}");
    }

    /// Serve `replies` in turn (`None` is a failed download) and record the URLs.
    fn fetch(dir: &Path, replies: &[Option<&[u8]>]) -> (Result<PathBuf, String>, Vec<String>) {
        let urls = RefCell::new(Vec::new());
        let got = fetch_apk(PKG, dir, &|url, dest| {
            let n = urls.borrow().len();
            urls.borrow_mut().push(url.to_string());
            match replies[n] {
                Some(body) => fs::write(dest, body).map_err(|e| e.to_string()),
                None => Err(format!("GET {url}: refused")),
            }
        });
        (got, urls.into_inner())
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_plain_apk_and_a_bundle_are_named_apart() {
        for (entry, name) in [
            ("AndroidManifest.xml", "com.android.vending.apk"),
            ("base.apk", "com.android.vending.xapk"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (got, urls) = fetch(dir.path(), &[Some(&zip_bytes(entry))]);
            assert_eq!(got.unwrap(), dir.path().join(name));
            assert_eq!(
                urls,
                ["https://d.apkpure.net/b/XAPK/com.android.vending?version=latest"]
            );
            assert_eq!(files(dir.path()), [name]);
        }
    }

    #[test]
    fn the_second_host_is_tried_when_the_first_fails_or_sends_a_web_page() {
        for first in [None, Some(&b"<html>"[..])] {
            let dir = tempfile::tempdir().unwrap();
            let apk = zip_bytes("AndroidManifest.xml");
            let (got, urls) = fetch(dir.path(), &[first, Some(&apk)]);
            assert!(got.is_ok(), "{got:?}");
            assert_eq!(
                urls[1],
                "https://d.cdnpure.com/b/XAPK/com.android.vending?version=latest"
            );
            assert_eq!(files(dir.path()), ["com.android.vending.apk"]);
        }
    }

    #[test]
    fn two_failures_leave_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (got, _) = fetch(dir.path(), &[None, Some(b"not a zip")]);
        let why = got.unwrap_err();
        assert!(why.contains("refused"), "{why}");
        assert!(why.contains("d.cdnpure.com"), "{why}");
        assert!(files(dir.path()).is_empty());
    }

    #[test]
    fn a_recent_download_is_reused_and_a_broken_or_old_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let cached = dir.path().join("com.android.vending.apk");
        let apk = zip_bytes("AndroidManifest.xml");

        fs::write(&cached, &apk).unwrap();
        let (got, urls) = fetch(dir.path(), &[]);
        assert_eq!(got.unwrap(), cached);
        assert!(urls.is_empty());

        fs::write(&cached, "broken").unwrap();
        let (got, urls) = fetch(dir.path(), &[Some(&apk)]);
        assert_eq!(got.unwrap(), cached);
        assert_eq!(urls.len(), 1);

        let old = std::time::SystemTime::now() - CACHE_AGE - Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(&cached)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let (_, urls) = fetch(dir.path(), &[Some(&apk)]);
        assert_eq!(urls.len(), 1);
    }

    #[test]
    fn a_bad_package_name_downloads_nothing() {
        let got = fetch_apk("../x", Path::new("unused"), &|_, _| panic!("downloaded"));
        assert!(got.is_err());
    }
}
