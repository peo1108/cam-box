//! Cam Kernel SU patch of a real stock `init_boot.img`.
//!
//! The repository carries no firmware. Opt in with a directory that holds
//! `init_boot.img`, `init` (`caminit-aarch64`) and `kernelsu.ko` (Cam's module):
//!
//! ```powershell
//! $env:LTBOX_CAM_FIXTURE = 'D:\fixtures\cam'
//! cargo test -p ltbox-patch --test cam_init_boot_fixture -- --ignored
//! ```

use std::path::{Path, PathBuf};

use ltbox_patch::root_pipeline::{RootImageTarget, RootProvider};
use ltbox_patch::{boot, ksu};

fn has(work: &Path, entry: &str) -> bool {
    boot::cpio(work, "ramdisk.cpio", &[&format!("exists {entry}")]).unwrap() == 0
}

#[test]
#[ignore = "needs a stock init_boot.img and a Cam payload"]
fn cam_patch_uses_camsu_ko_and_refuses_a_second_patch() {
    boot::register_magiskboot_host(env!("CARGO_BIN_EXE_ltbox-magiskboot").into()).unwrap();
    let fixture = PathBuf::from(std::env::var_os("LTBOX_CAM_FIXTURE").expect("fixture dir"));
    let module = RootProvider::CamKernelSU.ksu_module_name();
    let stage = |image: &Path| {
        let work = tempfile::tempdir().unwrap();
        std::fs::copy(image, work.path().join("init_boot.img")).unwrap();
        for name in ["init", "kernelsu.ko"] {
            std::fs::copy(fixture.join(name), work.path().join(name)).unwrap();
        }
        work
    };

    let first = stage(&fixture.join("init_boot.img"));
    let patched = ksu::patch_root_image(first.path(), RootImageTarget::InitBoot, module).unwrap();

    let check = tempfile::tempdir().unwrap();
    boot::unpack(&patched, check.path()).unwrap();
    assert!(has(check.path(), "init"));
    assert!(has(check.path(), "init.real"));
    assert!(has(check.path(), "camsu.ko"));
    assert!(!has(check.path(), "kernelsu.ko"));
    for (entry, source) in [("init", "init"), ("camsu.ko", "kernelsu.ko")] {
        let out = format!("{entry}.out");
        boot::cpio_checked(
            check.path(),
            "ramdisk.cpio",
            &[&format!("extract {entry} {out}")],
        )
        .unwrap();
        assert_eq!(
            std::fs::read(check.path().join(out)).unwrap(),
            std::fs::read(fixture.join(source)).unwrap(),
            "{entry}"
        );
    }

    let again = stage(&patched);
    let error = ksu::patch_root_image(again.path(), RootImageTarget::InitBoot, module)
        .unwrap_err()
        .to_string();
    assert!(error.contains("already KernelSU-patched"), "{error}");
}
