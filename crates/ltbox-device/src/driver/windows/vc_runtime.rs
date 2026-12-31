//! Microsoft Visual C++ runtime check + install, 2005 through v14.
//!
//! Qualcomm's `qdinstall.exe` links the v14 runtime dynamically but its
//! package does not ship it, so on a clean Windows the driver install exits
//! with `STATUS_DLL_NOT_FOUND` (-1073741515). The older runtimes are for
//! other programs on the PC.

use std::path::Path;

use ltbox_core::i18n::tr;
use ltbox_core::{live, live_tr, tr_args};

use super::{
    PrivateTempDir, download_with_progress, run_elevated_powershell, subject_attribute,
    verify_authenticode, windows_system32_dir,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arch {
    X86,
    X64,
    Arm64,
}

/// How an installed package is recognized.
#[derive(Debug, Clone, Copy)]
enum Probe {
    /// Every DLL is in the system directory of the package's architecture.
    Dlls(&'static [&'static str]),
    /// An Add/Remove Programs name starts with this: 2005 and 2008 install
    /// side by side, not into the system directory.
    Product(&'static str),
}

#[derive(Debug, Clone, Copy)]
struct Package {
    /// Short name for logs and errors; with `.exe`, also the file name.
    name: &'static str,
    arch: Arch,
    url: &'static str,
    args: &'static str,
    probe: Probe,
}

const BUNDLE_ARGS: &str = "/install /passive /norestart";
const V14_X86: Probe = Probe::Dlls(&["msvcp140.dll", "vcruntime140.dll"]);
/// Also the DLLs `qdinstall.exe` imports.
const V14_64: Probe = Probe::Dlls(&["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"]);
const V2013: Probe = Probe::Dlls(&["msvcp120.dll", "msvcr120.dll"]);
const V2012: Probe = Probe::Dlls(&["msvcp110.dll", "msvcr110.dll"]);
const V2010: Probe = Probe::Dlls(&["msvcp100.dll", "msvcr100.dll"]);
const V2008: Probe = Probe::Product("Microsoft Visual C++ 2008 Redistributable");
const V2005: Probe = Probe::Product("Microsoft Visual C++ 2005 Redistributable");

const fn package(
    name: &'static str,
    arch: Arch,
    url: &'static str,
    args: &'static str,
    probe: Probe,
) -> Package {
    Package {
        name,
        arch,
        url,
        args,
        probe,
    }
}

/// The last release of each redistributable, from Microsoft's own hosts. v14
/// comes first: it is the one the driver installer needs.
#[rustfmt::skip]
const PACKAGES: &[Package] = &[
    package("vc14_arm64", Arch::Arm64, "https://aka.ms/vc14/vc_redist.arm64.exe", BUNDLE_ARGS, V14_64),
    package("vc14_x64", Arch::X64, "https://aka.ms/vc14/vc_redist.x64.exe", BUNDLE_ARGS, V14_64),
    package("vc14_x86", Arch::X86, "https://aka.ms/vc14/vc_redist.x86.exe", BUNDLE_ARGS, V14_X86),
    package("vc2013_x64", Arch::X64, "https://aka.ms/highdpimfc2013x64enu", BUNDLE_ARGS, V2013),
    package("vc2013_x86", Arch::X86, "https://aka.ms/highdpimfc2013x86enu", BUNDLE_ARGS, V2013),
    package("vc2012_x64", Arch::X64, "https://download.microsoft.com/download/1/6/B/16B06F60-3B20-4FF2-B699-5E9B7962F9AE/VSU_4/vcredist_x64.exe", BUNDLE_ARGS, V2012),
    package("vc2012_x86", Arch::X86, "https://download.microsoft.com/download/1/6/B/16B06F60-3B20-4FF2-B699-5E9B7962F9AE/VSU_4/vcredist_x86.exe", BUNDLE_ARGS, V2012),
    package("vc2010_x64", Arch::X64, "https://download.microsoft.com/download/1/6/5/165255E7-1014-4D0A-B094-B6A430A6BFFC/vcredist_x64.exe", "/passive /norestart", V2010),
    package("vc2010_x86", Arch::X86, "https://download.microsoft.com/download/1/6/5/165255E7-1014-4D0A-B094-B6A430A6BFFC/vcredist_x86.exe", "/passive /norestart", V2010),
    package("vc2008_x64", Arch::X64, "https://download.microsoft.com/download/5/D/8/5D8C65CB-C849-4025-8E95-C3966CAFD8AE/vcredist_x64.exe", "/q", V2008),
    package("vc2008_x86", Arch::X86, "https://download.microsoft.com/download/5/D/8/5D8C65CB-C849-4025-8E95-C3966CAFD8AE/vcredist_x86.exe", "/q", V2008),
    package("vc2005_x64", Arch::X64, "https://download.microsoft.com/download/8/B/4/8B42259F-5D70-43F4-AC2E-4B208FD8D66A/vcredist_x64.EXE", "/Q", V2005),
    package("vc2005_x86", Arch::X86, "https://download.microsoft.com/download/8/B/4/8B42259F-5D70-43F4-AC2E-4B208FD8D66A/vcredist_x86.EXE", "/Q", V2005),
];

/// Packages for this build: its own architecture plus 32-bit x86.
fn packages() -> impl Iterator<Item = &'static Package> {
    let native = if cfg!(target_arch = "aarch64") {
        Arch::Arm64
    } else if cfg!(target_arch = "x86") {
        Arch::X86
    } else {
        Arch::X64
    };
    PACKAGES
        .iter()
        .filter(move |p| p.arch == native || p.arch == Arch::X86)
}

/// Whether every Visual C++ runtime for this PC is installed.
pub fn vc_runtime_installed() -> bool {
    missing().is_empty()
}

fn missing() -> Vec<&'static Package> {
    packages().filter(|p| !is_installed(p)).collect()
}

fn is_installed(package: &Package) -> bool {
    match package.probe {
        Probe::Dlls(dlls) => {
            let Ok(system32) = windows_system32_dir() else {
                return false;
            };
            // 32-bit DLLs live beside System32, except on 32-bit Windows.
            let wow64 = system32.with_file_name("SysWOW64");
            let dir = if package.arch == Arch::X86 && wow64.is_dir() {
                wow64
            } else {
                system32
            };
            has_dlls(&dir, dlls)
        }
        Probe::Product(prefix) => uninstall_names(package.arch)
            .iter()
            .any(|name| name.starts_with(prefix)),
    }
}

fn has_dlls(dir: &Path, dlls: &[&str]) -> bool {
    dlls.iter().all(|dll| dir.join(dll).is_file())
}

/// Add/Remove Programs names in the machine-wide registry view of `arch`.
fn uninstall_names(arch: Arch) -> Vec<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, RRF_RT_REG_SZ,
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let path = wide(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall");
    let value = wide("DisplayName");
    let view = if arch == Arch::X86 {
        KEY_WOW64_32KEY
    } else {
        KEY_WOW64_64KEY
    };
    let mut names = Vec::new();
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: every pointer refers to a live, NUL-terminated or sized buffer,
    // and `key` is used only between a successful open and its close.
    unsafe {
        let opened = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            path.as_ptr(),
            0,
            KEY_READ | view,
            &mut key,
        );
        if opened != ERROR_SUCCESS {
            return names;
        }
        for index in 0.. {
            // Registry key names are at most 255 characters.
            let mut subkey = [0u16; 256];
            let mut len = subkey.len() as u32;
            let next = RegEnumKeyExW(
                key,
                index,
                subkey.as_mut_ptr(),
                &mut len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if next != ERROR_SUCCESS {
                break;
            }
            // A longer name fails the read and is skipped.
            let mut name = [0u16; 512];
            let mut bytes = std::mem::size_of_val(&name) as u32;
            let read = RegGetValueW(
                key,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                name.as_mut_ptr().cast(),
                &mut bytes,
            );
            if read == ERROR_SUCCESS {
                let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                names.push(String::from_utf16_lossy(&name[..end]));
            }
        }
        RegCloseKey(key);
    }
    names
}

fn signer_subject_is_microsoft(subject: &str) -> bool {
    subject_attribute(subject, "O")
        .is_some_and(|org| org.eq_ignore_ascii_case("Microsoft Corporation"))
}

fn file_name(package: &Package) -> String {
    format!("{}.exe", package.name)
}

/// Download one redistributable into `dir` and check who signed it.
fn fetch(agent: &ureq::Agent, package: &Package, dir: &Path) -> super::Result<()> {
    let name = file_name(package);
    let exe = dir.join(&name);
    download_with_progress(agent, package.url, &name, &exe)?;
    verify_authenticode(&exe, "Microsoft", signer_subject_is_microsoft)
}

/// Script that runs each downloaded installer in turn, so one UAC prompt
/// covers them all. Exits with the first failing installer's code, or 0.
fn install_script(dir: &Path, packages: &[&Package]) -> String {
    use std::fmt::Write;
    let dir = super::escape_powershell_single_quoted(&dir.to_string_lossy());
    // 3010: reboot pending. 1638 and 5100: a newer version is present.
    let mut script = format!(
        "$d = '{dir}'; $script:bad = 0\n\
         function I($f, $a) {{\n\
         try {{ $c = (Start-Process -FilePath (Join-Path $d $f) -ArgumentList $a -Wait -PassThru).ExitCode }} catch {{ $c = 1 }}\n\
         if ($script:bad -eq 0 -and 0, 3010, 1638, 5100 -notcontains $c) {{ $script:bad = $c }}\n\
         }}\n"
    );
    for package in packages {
        let _ = writeln!(script, "I '{}' '{}'", file_name(package), package.args);
    }
    script.push_str("exit $script:bad\n");
    script
}

/// Download the missing redistributables, check their signatures and run them
/// elevated. One that fails does not stop the rest. Errors are ready to show
/// to the user.
pub fn install_vc_runtime() -> Result<(), String> {
    let wanted = missing();
    if wanted.is_empty() {
        return Ok(());
    }
    let tmp_dir = PrivateTempDir::create("ltbox_vc_redist").map_err(|e| e.to_string())?;
    let agent = ltbox_core::downloader::build_agent();
    let mut ready = Vec::new();
    let mut fetch_error = None;
    for package in wanted {
        match fetch(&agent, package, tmp_dir.path()) {
            Ok(()) => ready.push(package),
            Err(e) => {
                live!("[Driver] {}: {e}", package.name);
                fetch_error = Some(e.to_string());
            }
        }
    }
    if ready.is_empty() {
        return Err(fetch_error.unwrap_or_default());
    }

    live_tr!(
        "Driver",
        "live_vc_runtime_running_installer",
        count = ready.len()
    );
    let out = run_elevated_powershell(&install_script(tmp_dir.path(), &ready))
        .map_err(|e| e.to_string())?;
    let code = out.status.code().unwrap_or(-1);
    let detail = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !detail.is_empty() {
        live!("[Driver] {detail}");
    }
    // What is on the PC now decides the outcome, not the exit codes.
    let left: Vec<_> = missing().iter().map(|p| p.name).collect();
    if left.is_empty() {
        Ok(())
    } else if code == 1223 {
        Err(tr("vc_runtime_cancelled"))
    } else {
        Err(tr_args!(
            "vc_runtime_installer_failed",
            names = left.join(", "),
            exit = code
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Weekly network test (CI runs it via `weekly_fetch`): every link must
    /// still serve an installer signed by Microsoft. Nothing is started.
    #[test]
    #[ignore = "weekly_fetch: downloads the Visual C++ redistributables"]
    fn weekly_fetch_vc_redist() {
        let dir = PrivateTempDir::create("ltbox_vc_redist_test").unwrap();
        let agent = ltbox_core::downloader::build_agent();
        let failures: Vec<_> = PACKAGES
            .iter()
            .filter_map(|p| {
                let error = fetch(&agent, p, dir.path()).err()?;
                Some(format!("{}: {error}", p.name))
            })
            .collect();
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// Changes the PC: run only on a disposable clean Windows.
    #[test]
    #[ignore = "installs every Visual C++ runtime on this PC"]
    fn installs_every_runtime_on_a_clean_pc() {
        let before: Vec<_> = missing().iter().map(|p| p.name).collect();
        println!("missing before: {before:?}");
        assert!(!before.is_empty(), "not a clean PC");
        install_vc_runtime().unwrap();
        assert!(vc_runtime_installed());
    }

    #[test]
    fn a_runtime_needs_every_dll() {
        let Probe::Dlls(dlls) = V14_64 else {
            unreachable!()
        };
        let dir = tempfile::tempdir().unwrap();
        for dll in dlls {
            assert!(!has_dlls(dir.path(), dlls), "{dll} is still missing");
            std::fs::write(dir.path().join(dll), b"").unwrap();
        }
        assert!(has_dlls(dir.path(), dlls));
    }

    #[test]
    fn each_package_has_its_own_file_and_microsoft_link() {
        let mut names: Vec<_> = PACKAGES.iter().map(|p| p.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), PACKAGES.len());
        for p in PACKAGES {
            assert!(
                p.url.starts_with("https://aka.ms/")
                    || p.url.starts_with("https://download.microsoft.com/"),
                "{}",
                p.url
            );
        }
    }

    #[test]
    fn uninstall_names_reads_the_registry() {
        assert!(!uninstall_names(Arch::X64).is_empty());
    }

    #[test]
    fn only_microsoft_may_sign_the_redistributable() {
        assert!(signer_subject_is_microsoft(
            "CN=Microsoft Corporation, OU=MOPR, O=Microsoft Corporation, L=Redmond, S=Washington, C=US"
        ));
        for subject in [
            "",
            "CN=Microsoft Corporation",
            "CN=Microsoft Corporation, O=Microsoft Corporation Fans, C=US",
            r#"CN="Qualcomm Technologies, Inc.", O="Qualcomm Technologies, Inc.", C=US"#,
        ] {
            assert!(!signer_subject_is_microsoft(subject), "{subject}");
        }
    }

    /// Runs the real script over stand-in installers: all of them run, a
    /// pending reboot is no failure, and the first bad code comes back.
    #[test]
    fn script_runs_every_installer_and_reports_the_first_failure() {
        let dir = tempfile::Builder::new().prefix("it's ").tempdir().unwrap();
        let cmd = windows_system32_dir().unwrap().join("cmd.exe");
        let fake = |name, args| package(name, Arch::X86, "", args, V2005);
        let run = |packages: &[&Package]| {
            for p in packages {
                std::fs::copy(&cmd, dir.path().join(file_name(p))).unwrap();
            }
            super::super::silent_command(super::super::windows_powershell_exe().unwrap())
                .args(["-NoProfile", "-NonInteractive", "-Command"])
                .arg(install_script(dir.path(), packages))
                .status()
                .unwrap()
                .code()
        };
        let reboot = fake("a", "/c exit 3010");
        let bad = fake("b", "/c exit 1603");
        let worse = fake("c", "/c exit 7");
        assert_eq!(run(&[&reboot]), Some(0));
        assert_eq!(run(&[&reboot, &bad, &worse]), Some(1603));
    }
}
