//! Cam Kernel SU's GKI kernels: published per ROM as `gki-<target>-<ver>.json`
//! plus `.Image.xz`, and put into the device's stock `boot`.
//!
//! Same rules as Cam's own installer (`camd`, `gki.rs` and `gki_pack.rs`): the
//! dumped boot must be the stock one the kernel was built from, the kernel must
//! have the published hash, and everything but the kernel, its size and the AVB
//! footer offsets stays byte for byte.

use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};

use fs_err as fs;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use ltbox_core::github::GitHubClient;
use ltbox_core::github_relay::download_to_file;
use ltbox_core::{LtboxError, Result, live_tr, tr_args};

/// Models Cam publishes a GKI kernel for that this app can root.
const MODELS: &[&str] = &["TB323FU", "TB324ZC"];

/// Staged kernels under the work directory.
const STAGE_DIR: &str = "cam_gki";

const PAGE: usize = 4096;
const FOOTER_SIZE: usize = 64;
/// Larger than any boot partition; bounds a hostile xz stream.
const MAX_KERNEL_BYTES: u64 = 200 * 1024 * 1024;

/// The canonical model name when Cam has a GKI kernel for `model`.
pub fn supported_model(model: &str) -> Option<&'static str> {
    let known = ltbox_core::model::known_model(model)?;
    MODELS.contains(&known).then_some(known)
}

/// The published description of one kernel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KernelInfo {
    target: String,
    model: String,
    rom: String,
    cam_version: u32,
    kernel_sha256: String,
    stock_boot_sha256: String,
    /// Missing in releases up to 1.2.7, which then fit only the named ROM.
    stock_kernel_sha256: Option<String>,
    /// `fixed` marks the beta `gkifix` kernels.
    variant: Option<String>,
}

impl KernelInfo {
    fn parse(json: &[u8], name: &str) -> Result<Self> {
        let info: Self =
            serde_json::from_slice(json).map_err(|e| LtboxError::Patch(format!("{name}: {e}")))?;
        // The hash becomes a file name.
        if !is_sha256(&info.kernel_sha256) {
            return Err(LtboxError::Patch(format!("{name}: bad kernel_sha256")));
        }
        Ok(info)
    }

    fn is_for(&self, model: &str) -> bool {
        self.model == model && self.variant.as_deref().is_none_or(|v| v == "standard")
    }
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn kernel_file(dir: &Path, info: &KernelInfo) -> PathBuf {
    dir.join(format!("{}.Image", info.kernel_sha256.to_ascii_lowercase()))
}

/// Release asset name and URL.
type Asset = (String, String);

/// Metadata assets of the regular kernels, as `(json, image)` pairs.
fn kernel_assets(assets: &[Asset]) -> Vec<(&Asset, &Asset)> {
    assets
        .iter()
        .filter_map(|json| {
            let stem = json.0.strip_suffix(".json")?;
            stem.strip_prefix("gki-")?;
            let image = format!("{stem}.Image.xz");
            Some((json, assets.iter().find(|(name, _)| *name == image)?))
        })
        .collect()
}

fn unpack_kernel(xz: impl Read, info: &KernelInfo) -> Result<Vec<u8>> {
    let mut kernel = Vec::new();
    liblzma::read::XzDecoder::new(xz)
        .take(MAX_KERNEL_BYTES)
        .read_to_end(&mut kernel)
        .map_err(|e| LtboxError::Patch(format!("{} kernel: {e}", info.target)))?;
    check_kernel(&kernel, info)?;
    Ok(kernel)
}

fn check_kernel(kernel: &[u8], info: &KernelInfo) -> Result<()> {
    let actual = sha256(kernel);
    if same(&actual, &info.kernel_sha256) {
        return Ok(());
    }
    Err(LtboxError::Patch(format!(
        "{} kernel sha256 is {actual}, expected {}",
        info.target, info.kernel_sha256
    )))
}

/// Download every kernel the release has for `model`. Which one fits is known
/// only once `boot` is dumped, when the network step is over.
pub fn stage(repo: &str, tag: Option<&str>, model: &str, work_dir: &Path) -> Result<()> {
    let dir = work_dir.join(STAGE_DIR);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    let client = GitHubClient::new(repo)?.with_relay();
    let (tag, assets) = client.selected_release_assets(tag)?;
    let mut found = false;
    for (index, (json, image)) in kernel_assets(&assets).into_iter().enumerate() {
        let json_path = dir.join(format!("{index}.download"));
        download_to_file(&json.1, &json_path)?;
        let info = KernelInfo::parse(&fs::read(&json_path)?, &json.0)?;
        fs::remove_file(&json_path)?;
        if !info.is_for(model) {
            continue;
        }
        let kernel_path = kernel_file(&dir, &info);
        // ROMs with the same stock kernel usually share one Cam kernel.
        if !kernel_path.exists() {
            let xz_path = dir.join(format!("{index}.xz"));
            download_to_file(&image.1, &xz_path)?;
            let kernel = unpack_kernel(fs::File::open(&xz_path)?, &info)?;
            fs::write(&kernel_path, kernel)?;
            fs::remove_file(&xz_path)?;
        }
        let json = serde_json::to_vec(&info).map_err(|e| LtboxError::Patch(e.to_string()))?;
        fs::write(dir.join(format!("{index}.json")), json)?;
        live_tr!(
            "GKI",
            "log_cam_gki_kernel_ready",
            rom = info.rom,
            version = info.cam_version
        );
        found = true;
    }
    if !found {
        return Err(LtboxError::Patch(tr_args!(
            "err_cam_gki_no_kernel",
            release = tag,
            model = model
        )));
    }
    Ok(())
}

fn staged(dir: &Path) -> Result<Vec<KernelInfo>> {
    let mut infos = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json") {
            infos.push(KernelInfo::parse(
                &fs::read(&path)?,
                &path.display().to_string(),
            )?);
        }
    }
    infos.sort_by(|a, b| a.target.cmp(&b.target));
    Ok(infos)
}

/// The kernel built from this stock boot: the ROM's whole image, else any ROM
/// with the same stock kernel (the newest, when several share it).
fn matching<'a>(infos: &'a [KernelInfo], boot: &[u8], model: &str) -> Result<&'a KernelInfo> {
    let infos = || infos.iter().filter(|info| info.is_for(model));
    let boot_sha = sha256(boot);
    if let Some(info) = infos().find(|info| same(&info.stock_boot_sha256, &boot_sha)) {
        return Ok(info);
    }
    let kernel_sha = sha256(&boot[layout(boot)?.kernel]);
    infos()
        .rfind(|info| {
            info.stock_kernel_sha256
                .as_deref()
                .is_some_and(|sha| same(sha, &kernel_sha))
        })
        .ok_or_else(|| {
            let roms: Vec<&str> = infos().map(|info| info.rom.as_str()).collect();
            LtboxError::Patch(tr_args!(
                "err_cam_gki_boot_mismatch",
                roms = roms.join(", ")
            ))
        })
}

/// Put the matching staged kernel into `work_dir/boot.img`, giving
/// `work_dir/new-boot.img`. Refuses a boot that is not a matching stock one.
pub fn patch_boot(work_dir: &Path, model: &str) -> Result<PathBuf> {
    let dir = work_dir.join(STAGE_DIR);
    let stock = fs::read(work_dir.join("boot.img"))?;
    let infos = staged(&dir)?;
    let info = matching(&infos, &stock, model)?;
    live_tr!(
        "GKI",
        "log_cam_gki_matched",
        rom = info.rom,
        version = info.cam_version
    );
    let kernel = fs::read(kernel_file(&dir, info))?;
    check_kernel(&kernel, info)?;
    let output = work_dir.join("new-boot.img");
    fs::write(&output, pack(&stock, &kernel)?)?;
    live_tr!("GKI", "log_patch_complete");
    Ok(output)
}

const fn pad(n: usize) -> usize {
    n.div_ceil(PAGE) * PAGE
}

/// Where things are in a kernel-only boot v4 partition image.
struct Layout {
    kernel: Range<usize>,
    /// The GKI signature, from the padded kernel to the end of the image.
    trailer: Range<usize>,
    vbmeta: Range<usize>,
}

fn layout(image: &[u8]) -> Result<Layout> {
    let bad = |what: &str| LtboxError::Patch(format!("boot.img: {what}"));
    let u32_le = |off: usize| {
        u32::from_le_bytes([image[off], image[off + 1], image[off + 2], image[off + 3]])
    };
    if image.len() < PAGE + FOOTER_SIZE || !image.starts_with(b"ANDROID!") {
        return Err(bad("not an Android boot image"));
    }
    if u32_le(40) != 4 {
        return Err(bad("expected boot header v4"));
    }
    if u32_le(12) != 0 {
        return Err(bad("has a ramdisk; expected a kernel-only GKI boot"));
    }
    let footer_at = image.len() - FOOTER_SIZE;
    let footer = &image[footer_at..];
    if !footer.starts_with(b"AVBf") {
        return Err(bad("no AVB footer at the end of the partition"));
    }
    let u64_be = |off: usize| {
        footer[off..off + 8]
            .iter()
            .fold(0u64, |value, byte| value << 8 | u64::from(*byte))
    };
    let field = |off| usize::try_from(u64_be(off)).map_err(|_| bad("AVB footer out of range"));
    let (image_size, vbmeta_at, vbmeta_size) = (field(12)?, field(20)?, field(28)?);
    let kernel_size = u32_le(8) as usize;
    let trailer_at = PAGE + pad(kernel_size);
    let vbmeta_end = vbmeta_at
        .checked_add(vbmeta_size)
        .filter(|end| *end <= footer_at)
        .ok_or_else(|| bad("AVB footer points past the partition"))?;
    if image_size < trailer_at || vbmeta_at < image_size {
        return Err(bad("AVB footer does not describe this image"));
    }
    Ok(Layout {
        kernel: PAGE..PAGE + kernel_size,
        trailer: trailer_at..image_size,
        vbmeta: vbmeta_at..vbmeta_end,
    })
}

fn pack(stock: &[u8], kernel: &[u8]) -> Result<Vec<u8>> {
    let at = layout(stock)?;
    let too_big = || {
        LtboxError::Patch(format!(
            "kernel of {} bytes does not fit a {} byte boot partition",
            kernel.len(),
            stock.len()
        ))
    };
    let trailer_at = PAGE + pad(kernel.len());
    let image_size = trailer_at + at.trailer.len();
    let vbmeta_at = image_size + (at.vbmeta.start - at.trailer.end);
    let vbmeta_end = vbmeta_at + at.vbmeta.len();
    let footer_at = stock.len() - FOOTER_SIZE;
    if vbmeta_end > footer_at {
        return Err(too_big());
    }
    let kernel_size = u32::try_from(kernel.len()).map_err(|_| too_big())?;

    let mut out = vec![0u8; stock.len()];
    out[..PAGE].copy_from_slice(&stock[..PAGE]);
    out[8..12].copy_from_slice(&kernel_size.to_le_bytes());
    out[PAGE..PAGE + kernel.len()].copy_from_slice(kernel);
    out[trailer_at..image_size].copy_from_slice(&stock[at.trailer]);
    out[vbmeta_at..vbmeta_end].copy_from_slice(&stock[at.vbmeta]);
    out[footer_at..].copy_from_slice(&stock[footer_at..]);
    out[footer_at + 12..footer_at + 20].copy_from_slice(&(image_size as u64).to_be_bytes());
    out[footer_at + 20..footer_at + 28].copy_from_slice(&(vbmeta_at as u64).to_be_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRAILER: [u8; 16384] = [0x11; 16384];
    const MODEL: &str = "TB323FU";

    /// Laid out like the Y700's boot: header, kernel, GKI signature, vbmeta, zeros, footer.
    fn boot(kernel: &[u8], vbmeta: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; 1 << 20];
        out[..8].copy_from_slice(b"ANDROID!");
        out[8..12].copy_from_slice(&(kernel.len() as u32).to_le_bytes());
        out[40] = 4;
        out[PAGE..PAGE + kernel.len()].copy_from_slice(kernel);
        let trailer = PAGE + pad(kernel.len());
        let size = trailer + TRAILER.len();
        out[trailer..size].copy_from_slice(&TRAILER);
        out[size..size + vbmeta.len()].copy_from_slice(vbmeta);
        let footer = out.len() - FOOTER_SIZE;
        out[footer..footer + 4].copy_from_slice(b"AVBf");
        for (off, value) in [(12, size), (20, size), (28, vbmeta.len())] {
            out[footer + off..footer + off + 8].copy_from_slice(&(value as u64).to_be_bytes());
        }
        out
    }

    fn info(target: &str, stock: &[u8], kernel: &[u8]) -> KernelInfo {
        KernelInfo {
            target: target.into(),
            model: MODEL.into(),
            rom: format!("rom-{target}"),
            cam_version: 33450,
            kernel_sha256: sha256(kernel),
            stock_boot_sha256: sha256(stock),
            stock_kernel_sha256: None,
            variant: None,
        }
    }

    fn stage_local(work: &Path, stock: &[u8], infos: &[(KernelInfo, &[u8])]) {
        let dir = work.join(STAGE_DIR);
        fs::create_dir_all(&dir).unwrap();
        fs::write(work.join("boot.img"), stock).unwrap();
        for (index, (info, kernel)) in infos.iter().enumerate() {
            fs::write(kernel_file(&dir, info), kernel).unwrap();
            let json = serde_json::to_vec(info).unwrap();
            fs::write(dir.join(format!("{index}.json")), json).unwrap();
        }
    }

    #[test]
    fn pack_moves_everything_behind_a_kernel_of_another_size() {
        let stock = boot(&[b'K'; 10000], b"VBMETA");
        assert_eq!(pack(&stock, &[b'K'; 10000]).unwrap(), stock);
        assert_eq!(
            pack(&stock, &[b'N'; 20000]).unwrap(),
            boot(&[b'N'; 20000], b"VBMETA")
        );
        assert!(pack(&stock, &vec![0; 1 << 20]).is_err());
    }

    #[test]
    fn malformed_boot_images_are_refused() {
        let good = boot(&[b'K'; 100], b"VBMETA");
        let footer = good.len() - FOOTER_SIZE;
        // magic, ramdisk, header version, footer magic, vbmeta offset, kernel size
        for at in [0, 12, 40, footer, footer + 20, 11] {
            let mut bad = good.clone();
            bad[at] ^= 0x7f;
            assert!(layout(&bad).is_err(), "byte {at}");
        }
        assert!(layout(b"ANDROID!").is_err());
    }

    #[test]
    fn stock_boot_is_matched_by_image_then_by_kernel() {
        let old = boot(b"stock", b"rom A");
        let new = boot(b"stock", b"rom B");
        let other_rom = boot(b"stock", b"rom C");
        let mut infos = vec![info("043", &old, b"1"), info("088", &new, b"2")];
        assert_eq!(matching(&infos, &old, MODEL).unwrap().target, "043");
        assert_eq!(matching(&infos, &new, MODEL).unwrap().target, "088");
        // 1.2.7 and older do not name the stock kernel.
        assert!(matching(&infos, &other_rom, MODEL).is_err());

        for info in &mut infos {
            info.stock_kernel_sha256 = Some(sha256(b"stock"));
        }
        assert_eq!(matching(&infos, &other_rom, MODEL).unwrap().target, "088");
        // An image that already carries another kernel is not stock.
        let patched = pack(&new, b"cam").unwrap();
        assert!(matching(&infos, &patched, MODEL).is_err());
        assert!(matching(&infos, &old, "TB522FU").is_err());
    }

    #[test]
    fn a_kernel_is_never_matched_for_the_other_model() {
        let stock = boot(b"stock", b"rom A");
        for (model, other) in [("TB323FU", "TB324ZC"), ("TB324ZC", "TB323FU")] {
            // Even a kernel claiming this very boot and stock kernel.
            let mut theirs = info("theirs", &stock, b"1");
            theirs.model = other.into();
            theirs.stock_kernel_sha256 = Some(sha256(b"stock"));
            assert!(matching(std::slice::from_ref(&theirs), &stock, model).is_err());
            let mut ours = info("ours", b"another rom", b"2");
            ours.model = model.into();
            ours.stock_kernel_sha256 = Some(sha256(b"stock"));
            let both = [ours, theirs];
            assert_eq!(matching(&both, &stock, model).unwrap().target, "ours");
            assert_eq!(matching(&both, &stock, other).unwrap().target, "theirs");
        }
    }

    #[test]
    fn beta_variant_is_never_matched() {
        let stock = boot(b"stock", b"rom A");
        let mut fixed = info("043", &stock, b"1");
        fixed.variant = Some("fixed".into());
        assert!(matching(&[fixed], &stock, MODEL).is_err());
    }

    #[test]
    fn patch_uses_the_matching_kernel_and_leaves_stock_alone() {
        let work = tempfile::tempdir().unwrap();
        let stock = boot(b"stock", b"rom B");
        let other = boot(b"stock", b"rom A");
        stage_local(
            work.path(),
            &stock,
            &[
                (info("043", &other, b"cam 043"), b"cam 043"),
                (info("088", &stock, b"cam 088"), b"cam 088"),
            ],
        );
        let output = patch_boot(work.path(), MODEL).unwrap();
        assert_eq!(fs::read(output).unwrap(), boot(b"cam 088", b"rom B"));
        assert_eq!(fs::read(work.path().join("boot.img")).unwrap(), stock);
    }

    #[test]
    fn wrong_boot_or_damaged_kernel_writes_no_image() {
        let stock = boot(b"stock", b"rom B");
        let other = boot(b"else", b"rom A");
        for (dumped, kernel) in [(&other, b"cam"), (&stock, b"bad")] {
            let work = tempfile::tempdir().unwrap();
            let published = info("088", &stock, b"cam");
            stage_local(work.path(), dumped, &[(published, kernel)]);
            assert!(patch_boot(work.path(), MODEL).is_err());
            assert!(!work.path().join("new-boot.img").exists());
        }
    }

    #[test]
    fn only_regular_kernels_with_an_image_are_listed() {
        let assets: Vec<(String, String)> = [
            "CamKernelSU.apk",
            "gki-y700g5-088-33450.Image.xz",
            "gki-y700g5-088-33450.json",
            "gki-y700g5-043-33450.json",
            "gkifix-y700g5-088-33450.Image.xz",
            "gkifix-y700g5-088-33450.json",
        ]
        .map(|name| (name.to_owned(), String::new()))
        .into();
        let names: Vec<_> = kernel_assets(&assets)
            .into_iter()
            .map(|(json, image)| (json.0.as_str(), image.0.as_str()))
            .collect();
        assert_eq!(
            names,
            [("gki-y700g5-088-33450.json", "gki-y700g5-088-33450.Image.xz")]
        );
    }

    #[test]
    fn metadata_hash_must_be_a_hash() {
        let mut published = info("088", b"stock", b"cam");
        assert!(KernelInfo::parse(&serde_json::to_vec(&published).unwrap(), "x").is_ok());
        published.kernel_sha256 = "../../evil".into();
        assert!(KernelInfo::parse(&serde_json::to_vec(&published).unwrap(), "x").is_err());
    }

    #[test]
    fn only_known_models_with_a_cam_kernel_are_supported() {
        assert_eq!(supported_model("tb323fu"), Some("TB323FU"));
        assert_eq!(supported_model("tb324zc"), Some("TB324ZC"));
        assert_eq!(supported_model("TB322FC"), None);
        assert_eq!(supported_model("TB522FU"), None);
        assert_eq!(supported_model(""), None);
    }

    /// Set LTBOX_CAM_GKI_FIXTURE to a directory with `stock.img`, `kernel.json`,
    /// `kernel.xz` and `reference.img` (from Cam's `gki/build.sh`).
    #[test]
    #[ignore = "needs a stock boot and Cam's reference image"]
    fn matches_cams_own_image() {
        let fixture = PathBuf::from(std::env::var_os("LTBOX_CAM_GKI_FIXTURE").expect("fixture"));
        let json = fs::read(fixture.join("kernel.json")).unwrap();
        let info = KernelInfo::parse(&json, "kernel.json").unwrap();
        let xz = fs::File::open(fixture.join("kernel.xz")).unwrap();
        let kernel = unpack_kernel(xz, &info).unwrap();
        let model = info.model.clone();
        let stock_path = fixture.join("stock.img");
        let work = tempfile::tempdir().unwrap();
        stage_local(
            work.path(),
            &fs::read(&stock_path).unwrap(),
            &[(info, &kernel)],
        );
        let model = supported_model(&model).expect("a model with a kernel");
        let output = patch_boot(work.path(), model).unwrap();
        // The pipeline's GBL step, which needs a signed stock image.
        let avb = crate::avb::extract_image_avb_info(&stock_path).unwrap();
        assert!(avb.public_key_sha1.is_some_and(|key| !key.is_empty()));
        assert_eq!(avb.partition_name.as_deref(), Some("boot"));
        crate::avb::preserve_stock_vbmeta(&stock_path, &output).unwrap();
        let (actual, expected) = (
            fs::read(output).unwrap(),
            fs::read(fixture.join("reference.img")).unwrap(),
        );
        assert!(actual == expected, "images differ");
    }

    #[test]
    #[ignore = "downloads from GitHub"]
    fn live_release_kernels_are_staged() {
        let repo = "peo1108/Cam-Kernel-SU";
        for (model, tag, kernels) in [
            ("TB323FU", None, 2),
            ("TB323FU", Some("cam-v1.2.8-beta.7"), 2),
            ("TB324ZC", Some("cam-v1.2.8-beta.8"), 1),
        ] {
            let work = tempfile::tempdir().unwrap();
            stage(repo, tag, model, work.path()).unwrap();
            let dir = work.path().join(STAGE_DIR);
            let infos = staged(&dir).unwrap();
            assert_eq!(infos.len(), kernels, "{model} {tag:?}");
            for info in &infos {
                assert_eq!(info.model, model);
                check_kernel(&fs::read(kernel_file(&dir, info)).unwrap(), info).unwrap();
            }
        }
        // 1.2.7 predates the Wuji kernel.
        let work = tempfile::tempdir().unwrap();
        let error = stage(repo, Some("cam-v1.2.7"), "TB324ZC", work.path())
            .unwrap_err()
            .to_string();
        assert!(error.contains("err_cam_gki_no_kernel"), "{error}");
    }
}
