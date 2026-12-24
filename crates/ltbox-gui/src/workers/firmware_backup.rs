//! Firmware backup workers: check the tablet, then read its ROM into a
//! firmware folder both flash modes accept. Nothing here writes to the tablet.

use super::edl_transition::{AbortGuard, open_edl_session, preflight_loader};
use crate::{BackupScan, ConnectionStatus, PhaseReporter, ensure_edl, format_bytes_auto};
use ltbox_core::i18n::tr;
use ltbox_core::{live, live_tr, tr_args};
use ltbox_device::edl::{EdlSession, GptPartitionInfo};
use ltbox_device::firmware_backup::{
    self as fwb, ActiveSlot, BackupPlan, Efisp, MergeStatus, gpt, xml,
};
use ltbox_patch::super_metadata::{self, Slot, SuperError};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Most sectors asked for at once, 4 MiB on UFS.
const READ_SECTORS: u64 = 1024;
/// Large reads leave the USB endpoint draining; a reset right after them can
/// race it. Same wait as after a partition dump.
const STABILIZE: Duration = Duration::from_secs(15);
/// How long a file of the backup may stay open elsewhere, by a virus scanner say.
const RENAME_WAIT: Duration = Duration::from_secs(15);
const LOADER_FILE: &str = "xbl_s_devprg_ns.melf";
const INCOMPLETE: &str = ".incomplete";

/// The tablet, as far as a backup needs it.
trait BackupSource {
    fn sector_size(&self) -> usize;
    fn luns(&mut self) -> Result<Vec<u8>, String>;
    fn primary_gpt(&mut self, lun: u8) -> Result<Vec<u8>, String>;
    fn active_slot(&mut self) -> Result<Option<&'static str>, String>;
    fn read(&mut self, lun: u8, start: u64, count: usize) -> Result<Vec<u8>, String>;
    /// Dump `part` to `output`, which must appear only once it is complete.
    fn save(&mut self, part: &GptPartitionInfo, output: &Path) -> Result<(), String>;
}

impl BackupSource for EdlSession {
    fn sector_size(&self) -> usize {
        self.storage_sector_size()
    }
    fn luns(&mut self) -> Result<Vec<u8>, String> {
        self.backup_luns().map_err(|e| e.to_string())
    }
    fn primary_gpt(&mut self, lun: u8) -> Result<Vec<u8>, String> {
        self.read_primary_gpt(lun).map_err(|e| e.to_string())
    }
    fn active_slot(&mut self) -> Result<Option<&'static str>, String> {
        self.active_slot_suffix().map_err(|e| e.to_string())
    }
    fn read(&mut self, lun: u8, start: u64, count: usize) -> Result<Vec<u8>, String> {
        self.read_sectors(lun, start, count)
            .map_err(|e| e.to_string())
    }
    fn save(&mut self, part: &GptPartitionInfo, output: &Path) -> Result<(), String> {
        self.backup_partition(part, output)
            .map_err(|e| e.to_string())
    }
}

/// What the tablet looks like right now.
struct Check {
    plan: BackupPlan,
    merge: MergeStatus,
    sector_size: usize,
    /// The tables of every LUN, with slot A selected.
    tables: BTreeMap<u8, gpt::GptImages>,
}

#[derive(Debug)]
struct Backup {
    folder: PathBuf,
    /// What to know before Flash Firmware is used on it.
    note: Option<String>,
}

/// Why Flash Firmware would not take the firmware in `image` as it is, though
/// the simple flasher does.
fn flash_note(identity: Option<&crate::FirmwareIdentity>, image: &Path) -> Option<String> {
    let no_avb = |image: &str| Some(tr_args!("live_fwbackup_no_avb", image = image));
    let Some(identity) = identity else {
        return no_avb("vbmeta_system");
    };
    if identity.key_class == ltbox_patch::key_map::KeyClass::Unknown {
        return Some(tr("live_fwbackup_unknown_key"));
    }
    // Read there for its rollback index.
    if ltbox_patch::avb::extract_image_avb_info(&image.join("boot.img")).is_err() {
        return no_avb("boot");
    }
    (identity.uses_gbl() && !identity.abl_passes()).then(|| tr("live_fwbackup_needs_abl"))
}

/// Give a finished folder its final name. Windows refuses that while any file
/// in it is open.
fn finish(work: &Path, done: &Path) -> std::io::Result<()> {
    let start = std::time::Instant::now();
    loop {
        match fs::rename(work, done) {
            Err(_) if start.elapsed() < RENAME_WAIT => {
                std::thread::sleep(Duration::from_millis(250));
            }
            result => return result,
        }
    }
}

fn read_error(part: &str, error: impl std::fmt::Display) -> String {
    tr_args!("err_fwbackup_read", part = part, error = error)
}

fn build_error(error: impl std::fmt::Display) -> String {
    tr_args!("err_fwbackup_build", error = error)
}

fn super_error(error: SuperError) -> String {
    match error {
        SuperError::OtherSlotHasData => tr("err_fwbackup_other_slot"),
        error => tr_args!("err_fwbackup_super", error = error),
    }
}

fn super_slot(active: ActiveSlot) -> Slot {
    match active {
        ActiveSlot::A => Slot::A,
        ActiveSlot::B => Slot::B,
    }
}

fn check(source: &mut impl BackupSource) -> Result<Check, String> {
    let layout = |error: &dyn std::fmt::Display| tr_args!("err_fwbackup_layout", error = error);
    let sector_size = source.sector_size();
    let mut primary = BTreeMap::new();
    let mut parts = Vec::new();
    for lun in source.luns().map_err(|e| read_error("GPT", e))? {
        let table = source.primary_gpt(lun).map_err(|e| read_error("GPT", e))?;
        parts.extend(gpt::partitions(lun, &table, sector_size).map_err(|e| layout(&e))?);
        primary.insert(lun, table);
    }
    let active = match source.active_slot().map_err(|e| read_error("GPT", e))? {
        Some("_a") => ActiveSlot::A,
        Some("_b") => ActiveSlot::B,
        _ => return Err(tr("err_fwbackup_slot")),
    };
    let mut tables = BTreeMap::new();
    for (lun, table) in primary {
        let images = gpt::build(&table, sector_size, active)
            .map_err(|e| layout(&format!("LUN {lun}: {e}")))?;
        tables.insert(lun, images);
    }
    let named = |label: &str| parts.iter().find(|p| p.name.eq_ignore_ascii_case(label));

    let efisp = match named("efisp") {
        Some(part) if !is_blank(source, part)? => {
            let abl = named(match active {
                ActiveSlot::A => "abl_a",
                ActiveSlot::B => "abl_b",
            });
            let load = match abl {
                Some(abl) => ltbox_patch::abl::detect_efisp(&read_start(
                    source,
                    abl,
                    abl.size_bytes,
                    sector_size,
                )?),
                None => Default::default(),
            };
            // Flash Firmware refuses an efisp image next to an ABL like that.
            match load {
                ltbox_patch::abl::EfispLoad::No => Efisp::Unused,
                _ => Efisp::Firmware,
            }
        }
        _ => Efisp::Blank,
    };
    let plan = fwb::build_plan(&parts, active, efisp).map_err(|e| layout(&e))?;

    let message_end = (fwb::MERGE_MESSAGE_OFFSET + fwb::MERGE_MESSAGE_LEN) as u64;
    let merge = named("misc")
        .and_then(|part| read_start(source, part, message_end, sector_size).ok())
        .map_or(MergeStatus::Unknown, |misc| fwb::merge_status(&misc));
    // An unfinished update leaves both slots in use, which is no layout error.
    if merge != MergeStatus::Pending
        && let Some(part) = named("super")
    {
        let head = read_start(source, part, super_metadata::HEAD_LEN as u64, sector_size)?;
        let len = super_metadata::region_len(&head).map_err(super_error)?;
        let region = read_start(source, part, len, sector_size)?;
        let slot = super_slot(active);
        super_metadata::parse_active(&region, slot)
            .and_then(|metadata| metadata.check_backup_ready(slot))
            .map_err(super_error)?;
    }
    Ok(Check {
        plan,
        merge,
        sector_size,
        tables,
    })
}

/// The first `len` bytes of `part`.
fn read_start(
    source: &mut impl BackupSource,
    part: &GptPartitionInfo,
    len: u64,
    sector_size: usize,
) -> Result<Vec<u8>, String> {
    if len > part.size_bytes {
        return Err(read_error(&part.name, "partition is too small"));
    }
    let mut data = Vec::new();
    let sectors = len.div_ceil(sector_size as u64);
    let mut at = 0;
    while at < sectors {
        let count = READ_SECTORS.min(sectors - at);
        let chunk = source
            .read(part.lun, part.start_sector + at, count as usize)
            .map_err(|e| read_error(&part.name, e))?;
        data.extend(chunk);
        at += count;
    }
    data.truncate(len as usize);
    Ok(data)
}

fn is_blank(source: &mut impl BackupSource, part: &GptPartitionInfo) -> Result<bool, String> {
    let mut at = 0;
    while at < part.num_sectors {
        let count = READ_SECTORS.min(part.num_sectors - at);
        let chunk = source
            .read(part.lun, part.start_sector + at, count as usize)
            .map_err(|e| read_error(&part.name, e))?;
        if chunk.iter().any(|byte| *byte != 0) {
            return Ok(false);
        }
        at += count;
    }
    Ok(true)
}

/// Back up into a new folder below `output`. The tablet must still match
/// `scan`; until then neither a folder is made nor an image read.
fn backup(
    source: &mut impl BackupSource,
    loader: &Path,
    output: &Path,
    scan: &BackupScan,
    free_bytes: Option<u64>,
    phases: &PhaseReporter,
) -> Result<Backup, String> {
    let needed = scan.needed_bytes();
    if let Some(free) = free_bytes.filter(|free| *free < needed) {
        return Err(tr_args!(
            "start_blocked_fwbackup_space",
            needed = format_bytes_auto(needed),
            free = format_bytes_auto(free)
        ));
    }
    // FAT32 has room for the images but not for `super` in one file.
    let sizes = scan.plan.reads.iter().map(|read| read.source.size_bytes);
    let largest = sizes.max().unwrap_or(0);
    tempfile::tempfile_in(output)
        .and_then(|file| file.set_len(largest))
        .map_err(|error| {
            tr_args!(
                "err_fwbackup_large_file",
                size = format_bytes_auto(largest),
                error = error
            )
        })?;

    let check = check(source)?;
    if check.merge == MergeStatus::Pending {
        return Err(tr("start_blocked_fwbackup_ota"));
    }
    if check.plan != scan.plan {
        return Err(tr("err_fwbackup_changed"));
    }

    let (work, done) = reserve(output, scan.model.as_deref()).map_err(build_error)?;
    let result = fill(source, loader, &work, scan, &check, phases).and_then(|note| {
        finish(&work, &done).map_err(build_error)?;
        Ok(note)
    });
    match result {
        Ok(note) => Ok(Backup { folder: done, note }),
        Err(error) => {
            // Without them no flash mode takes the folder for a firmware.
            for lun in check.tables.keys() {
                let _ = fs::remove_file(work.join("image").join(xml::rawprogram_file(*lun)));
            }
            live_tr!("Backup", "live_fwbackup_incomplete", path = work.display());
            Err(error)
        }
    }
}

/// Create `<model>_<time>.incomplete`; also returns its final name.
fn reserve(output: &Path, model: Option<&str>) -> std::io::Result<(PathBuf, PathBuf)> {
    let model = crate::backup::path_component(model.unwrap_or_default(), "unknown_model");
    let stem = format!("{model}_{}", chrono::Local::now().format("%Y-%m-%d_%H%M%S"));
    let mut name = stem.clone();
    let mut attempt = 1;
    loop {
        let done = output.join(&name);
        let work = output.join(format!("{name}{INCOMPLETE}"));
        if !done.exists() {
            match fs::create_dir(&work) {
                Ok(()) => return Ok((work, done)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        attempt += 1;
        name = format!("{stem}_{attempt}");
    }
}

/// Fill `work`. The XMLs come after every image is there and checked, so a folder
/// that stopped earlier cannot be flashed. Returns [`flash_note`] for the result.
fn fill(
    source: &mut impl BackupSource,
    loader: &Path,
    work: &Path,
    scan: &BackupScan,
    check: &Check,
    phases: &PhaseReporter,
) -> Result<Option<String>, String> {
    let plan = &check.plan;
    let image = work.join("image");
    let private = work.join("device-private");
    fs::create_dir(&image).map_err(build_error)?;
    fs::create_dir(&private).map_err(build_error)?;
    let place = |read: &fwb::ImageRead| match read.private {
        true => private.join(&read.file),
        false => image.join(&read.file),
    };
    copy_loader(loader, &image, |name| {
        let is = |file: &str| file.eq_ignore_ascii_case(name);
        plan.reads.iter().any(|r| !r.private && is(&r.file))
            || check
                .tables
                .keys()
                .any(|lun| is(&xml::main_gpt_file(*lun)) || is(&xml::backup_gpt_file(*lun)))
            || name.to_ascii_lowercase().ends_with(".xml")
    })
    .map_err(|error| tr_args!("err_fwbackup_loader", error = error))?;

    live!("[Backup] {}", phases.marker(2));
    ltbox_device::edl::register_backup_bytes(plan.total_bytes);
    for read in &plan.reads {
        source
            .save(&read.source, &place(read))
            .map_err(|e| read_error(&read.source.name, e))?;
    }
    if !plan.unknown.is_empty() {
        let names = plan.unknown.join(", ");
        live_tr!("Backup", "live_fwbackup_unknown_parts", names = names);
    }

    live!("[Backup] {}", phases.marker(3));
    convert_super(&image.join("super.img"), plan.active)?;
    for (lun, images) in &check.tables {
        fs::write(image.join(xml::main_gpt_file(*lun)), &images.main).map_err(build_error)?;
        fs::write(image.join(xml::backup_gpt_file(*lun)), &images.backup).map_err(build_error)?;
    }

    live!("[Backup] {}", phases.marker(4));
    for read in &plan.reads {
        let saved = fs::metadata(place(read)).map_err(build_error)?.len();
        if saved != read.source.size_bytes {
            return Err(read_error(&read.source.name, format!("{saved} B")));
        }
    }
    let abl = fs::read(image.join("abl.elf")).map_err(build_error)?;
    let identity = crate::FirmwareIdentity::inspect(&image, Some(&abl)).ok();
    for (lun, images) in &check.tables {
        let text = xml::rawprogram(*lun, check.sector_size, &plan.entries, images);
        fs::write(image.join(xml::rawprogram_file(*lun)), text).map_err(build_error)?;
    }
    // The selection both flash modes start with.
    let (selected, _) = ltbox_device::edl::collect_firmware_sources_for_flash(&image, false)
        .map_err(build_error)?;
    if selected.len() != check.tables.len() {
        return Err(build_error("rawprogram"));
    }
    let known = identity.as_ref();
    let token = known.and_then(|identity| identity.model_token.as_deref());
    let fingerprint = known.and_then(|identity| identity.fingerprint.as_deref());
    let source_slot = match plan.active {
        ActiveSlot::A => "_a",
        ActiveSlot::B => "_b",
    };
    // Last, so that it lists every file.
    crate::backup::write_firmware_manifest(
        work,
        scan.model.as_deref().or(token),
        fingerprint,
        source_slot,
    )
    .map_err(build_error)?;
    Ok(flash_note(known, &image))
}

/// Copy the EDL loader, with every image its Sahara manifest names, into
/// `image`. `taken` tells which names the backup itself needs.
fn copy_loader(loader: &Path, image: &Path, taken: impl Fn(&str) -> bool) -> Result<(), String> {
    use ltbox_core::{safe_path::safe_join, sahara_xml};
    let encrypted = sahara_xml::is_encrypted_manifest_filename(loader);
    if !encrypted && !sahara_xml::is_manifest_filename(loader) {
        return fs::copy(loader, image.join(LOADER_FILE))
            .map(drop)
            .map_err(|e| e.to_string());
    }
    let manifest = image.join(sahara_xml::MANIFEST_FILENAME);
    if encrypted {
        ltbox_core::crypto::decrypt_file(loader, &manifest).map_err(|e| e.to_string())?;
    } else {
        fs::copy(loader, &manifest).map_err(|e| e.to_string())?;
    }
    let text = ltbox_core::xml::read(&manifest).map_err(|e| e.to_string())?;
    let from = loader.parent().unwrap_or(Path::new(""));
    for entry in sahara_xml::parse(&text).map_err(|e| e.to_string())? {
        let name = &entry.image_path;
        if taken(name) {
            return Err(format!("{name}: reserved name"));
        }
        let source = safe_join(from, name).map_err(|e| e.to_string())?;
        let target = safe_join(image, name).map_err(|e| e.to_string())?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&source, &target).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

/// Make the dumped `super` slot A firmware, and prove from the file that it is.
fn convert_super(path: &Path, active: ActiveSlot) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(build_error)?;
    if active == ActiveSlot::B {
        let region =
            super_metadata::region_as_slot_a(&super_region(&mut file)?).map_err(super_error)?;
        file.rewind()
            .and_then(|()| file.write_all(&region))
            .and_then(|()| file.sync_all())
            .map_err(build_error)?;
    }
    super_metadata::parse_active(&super_region(&mut file)?, Slot::A)
        .and_then(|metadata| metadata.check_backup_ready(Slot::A))
        .map_err(super_error)
}

fn super_region(file: &mut fs::File) -> Result<Vec<u8>, String> {
    let mut region = vec![0; super_metadata::HEAD_LEN];
    file.rewind()
        .and_then(|()| file.read_exact(&mut region))
        .map_err(build_error)?;
    let len = super_metadata::region_len(&region).map_err(super_error)?;
    region.resize(len as usize, 0);
    file.read_exact(&mut region[super_metadata::HEAD_LEN..])
        .map_err(build_error)?;
    Ok(region)
}

pub(crate) fn backup_scan(
    conn: ConnectionStatus,
    loader: String,
    output: String,
    model: String,
) -> Result<BackupScan, String> {
    let log = |error: &String| live!("[Backup] {error}");
    let loader = PathBuf::from(loader);
    preflight_loader(&loader).inspect_err(log)?;
    if ensure_edl(conn, "Backup").is_err() {
        return Err(tr("err_edl_transition_failed"));
    }
    std::thread::sleep(Duration::from_secs(2));
    let session = open_edl_session(&loader).inspect_err(log)?;
    let mut guard = AbortGuard::new(session, move |session: &mut EdlSession| {
        if conn == ConnectionStatus::Edl {
            let _ = session.reset_to_edl();
        } else {
            session.reset_tolerant();
        }
    });
    let check = check(&mut guard.transport).inspect_err(log)?;
    guard.disarm();
    // Back to Sahara, so the backup can open a session of its own.
    if let Err(error) = guard.transport.reset_to_edl() {
        live_tr!("Backup", "live_dumpparts_reset_failed", error = error);
    }
    let count = check.plan.entries.len();
    live_tr!("Backup", "live_parts_scan_complete", count = count);
    Ok(BackupScan {
        plan: check.plan,
        merge: check.merge,
        free_bytes: fs4::available_space(&output).ok(),
        model: Some(model.trim().to_owned()).filter(|model| !model.is_empty()),
    })
}

pub(crate) fn backup_execute(
    loader: String,
    output: String,
    scan: BackupScan,
    phases: PhaseReporter,
) -> Result<PathBuf, String> {
    let log = |error: &String| live!("[Backup] {error}");
    live!("[Backup] {}", phases.marker(1));
    std::thread::sleep(Duration::from_secs(2));
    let (loader, output) = (PathBuf::from(loader), PathBuf::from(output));
    let mut session = open_edl_session(&loader).inspect_err(log)?;
    let free = fs4::available_space(&output).ok();
    let result = backup(&mut session, &loader, &output, &scan, free, &phases).inspect_err(log);

    if result.is_ok() {
        live!("[Backup] {}", phases.marker(5));
    }
    let seconds = STABILIZE.as_secs();
    live_tr!("Backup", "live_dumpparts_stabilizing", seconds = seconds);
    std::thread::sleep(STABILIZE);
    live_tr!("Backup", "live_resetting_system");
    session.reset_tolerant();

    let done = result?;
    if let Some(note) = done.note {
        live!("[Backup] {note}");
    }
    live_tr!(
        "Backup",
        "live_fwbackup_saved",
        path = done.folder.display()
    );
    Ok(done.folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use avbtool_rs::builder::{PropertySpec, VbmetaImageArgs, make_vbmeta_image};
    use gptman::{GPT, GPTPartitionEntry};
    use sha2::{Digest, Sha256};
    use std::io::Cursor;

    const SECTOR: usize = 4096;
    const FINGERPRINT: &str = "Lenovo/TB323FU/TB323FU:16/example:user/release-keys";

    /// A tablet made of disk images. It can be read, and nothing else.
    #[derive(Clone)]
    struct Tablet {
        luns: BTreeMap<u8, Vec<u8>>,
        active: Option<&'static str>,
        /// The cable comes out while this partition is read.
        cut_at: Option<&'static str>,
        /// The dump of this partition loses its last sector.
        short: Option<&'static str>,
        saved: Vec<String>,
    }

    impl BackupSource for Tablet {
        fn sector_size(&self) -> usize {
            SECTOR
        }
        fn luns(&mut self) -> Result<Vec<u8>, String> {
            Ok(self.luns.keys().copied().collect())
        }
        fn primary_gpt(&mut self, lun: u8) -> Result<Vec<u8>, String> {
            let gpt = GPT::read_from(&mut Cursor::new(&self.luns[&lun]), SECTOR as u64).unwrap();
            self.read(lun, 0, gpt.header.first_usable_lba as usize)
        }
        fn active_slot(&mut self) -> Result<Option<&'static str>, String> {
            Ok(self.active)
        }
        fn read(&mut self, lun: u8, start: u64, count: usize) -> Result<Vec<u8>, String> {
            let start = start as usize * SECTOR;
            Ok(self.luns[&lun][start..start + count * SECTOR].to_vec())
        }
        fn save(&mut self, part: &GptPartitionInfo, output: &Path) -> Result<(), String> {
            if self.cut_at == Some(part.name.as_str()) {
                return Err("cable".into());
            }
            self.saved.push(part.name.clone());
            let lost = usize::from(self.short == Some(part.name.as_str()));
            let count = part.num_sectors as usize - lost;
            let data = self.read(part.lun, part.start_sector, count)?;
            fs::write(output, data).map_err(|e| e.to_string())
        }
    }

    fn disk(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
        const SECTORS: usize = 96;
        let mut disk = Cursor::new(vec![0; SECTOR * SECTORS]);
        let mut gpt = GPT::new_from(&mut disk, SECTOR as u64, [0x11; 16]).unwrap();
        let mut start = gpt.header.first_usable_lba;
        for (index, (name, data)) in parts.iter().enumerate() {
            let sectors = (data.len() / SECTOR) as u64;
            gpt[index as u32 + 1] = GPTPartitionEntry {
                partition_type_guid: [0x22; 16],
                unique_partition_guid: [index as u8 + 1; 16],
                starting_lba: start,
                ending_lba: start + sectors - 1,
                attribute_bits: 0,
                partition_name: (*name).into(),
            };
            let at = start as usize * SECTOR;
            disk.get_mut()[at..at + data.len()].copy_from_slice(data);
            start += sectors;
        }
        gpt.write_into(&mut disk).unwrap();
        disk.into_inner()
    }

    fn padded(mut data: Vec<u8>, sectors: usize) -> Vec<u8> {
        assert!(data.len() <= sectors * SECTOR);
        data.resize(sectors * SECTOR, 0);
        data
    }

    fn vbmeta(algorithm: &str, key: Option<&str>) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vbmeta.img");
        make_vbmeta_image(
            &path,
            &VbmetaImageArgs {
                algorithm_name: algorithm.into(),
                key_spec: key.map(Into::into),
                public_key_metadata: None,
                rollback_index: 7,
                flags: 0,
                rollback_index_location: 0,
                properties: vec![PropertySpec {
                    key: "com.android.build.system.fingerprint".into(),
                    value: FINGERPRINT.as_bytes().to_vec(),
                }],
                kernel_cmdlines: vec![],
                extra_descriptors: vec![],
                include_descriptors_from_images: vec![],
                chain_partitions: vec![],
                release_string: None,
                append_to_release_string: None,
                padding_size: SECTOR as u64,
            },
        )
        .unwrap();
        padded(fs::read(path).unwrap(), 2)
    }

    /// One metadata copy of 4 KiB in which each slot in `owners` has a system.
    fn super_copy(owners: &str) -> Vec<u8> {
        let name = |text: &str| {
            let mut name = [0; 36];
            name[..text.len()].copy_from_slice(text.as_bytes());
            name
        };
        let mut tables = Vec::new();
        let mut place = Vec::new();
        let mut table = |rows: &[Vec<u8>]| {
            let fields = [tables.len(), rows.len(), rows[0].len()];
            place.extend(
                fields
                    .iter()
                    .flat_map(|field| (*field as u32).to_le_bytes()),
            );
            tables.extend(rows.concat());
        };
        let words = |words: &[u32]| -> Vec<u8> {
            words.iter().flat_map(|word| word.to_le_bytes()).collect()
        };
        let partition = |slot: &str| {
            let owns = u32::from(owners.contains(slot));
            let row = words(&[1, 0, owns, 1]);
            [name(&format!("system{slot}")).to_vec(), row].concat()
        };
        table(&[partition("_a"), partition("_b")]);
        // 16 sectors of 512 bytes, linear, from sector 72: right behind the region.
        table(&[words(&[16, 0, 0, 72, 0, 0])]);
        let group = |text: &str| [name(text).to_vec(), words(&[0, 0, 0])].concat();
        table(&[group("default"), group("group_a"), group("group_b")]);
        let device = [
            words(&[72, 0, 0, 0, 0, 0]),
            name("super").to_vec(),
            words(&[0]),
        ];
        table(&[device.concat()]);

        let mut copy = vec![0; 256];
        copy[..4].copy_from_slice(&0x414C_5030u32.to_le_bytes());
        copy[4..12].copy_from_slice(&[10, 0, 2, 0, 0, 1, 0, 0]);
        copy[44..48].copy_from_slice(&(tables.len() as u32).to_le_bytes());
        copy[48..80].copy_from_slice(&Sha256::digest(&tables));
        copy[80..80 + place.len()].copy_from_slice(&place);
        let digest = Sha256::digest(&copy);
        copy[12..44].copy_from_slice(&digest);
        copy.extend(tables);
        padded(copy, 1)
    }

    /// `super` after an OTA to slot B: slot A's own metadata is out of date.
    fn super_image(slot_a: &str, slot_b: &str) -> Vec<u8> {
        let mut geometry = vec![0; SECTOR];
        for (at, value) in [
            (0, 0x616C_4467u32),
            (4, 52),
            (40, 4096),
            (44, 3),
            (48, 4096),
        ] {
            geometry[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        let digest = Sha256::digest(&geometry[..52]);
        geometry[8..40].copy_from_slice(&digest);
        let copies = [super_copy(slot_a), super_copy(slot_b), super_copy(slot_a)].concat();
        let data = vec![0x5a; 3 * SECTOR];
        [
            vec![0; SECTOR],
            geometry.clone(),
            geometry,
            copies.clone(),
            copies,
            data,
        ]
        .concat()
    }

    fn misc(status: u8) -> Vec<u8> {
        let mut misc = vec![0; fwb::MERGE_MESSAGE_OFFSET];
        misc.extend([2, 0xb0, 0x0a, 0x74, 0x56, status]);
        padded(misc, 16)
    }

    fn filled(byte: u8) -> Vec<u8> {
        vec![byte; 2 * SECTOR]
    }

    /// `(name, contents)` of LUN 0 and LUN 4.
    fn contents() -> [Vec<(&'static str, Vec<u8>)>; 2] {
        let signed = vbmeta("SHA256_RSA4096", Some("testkey_rsa4096"));
        [
            vec![
                ("super", super_image("_a", "_b")),
                ("misc", misc(0)),
                ("persist", filled(1)),
                ("efisp", vec![0; 2 * SECTOR]),
                ("mystery", filled(2)),
                ("userdata", filled(3)),
            ],
            vec![
                ("boot_a", filled(0xa0)),
                ("boot_b", filled(0xb0)),
                ("vbmeta_a", filled(0xa1)),
                ("vbmeta_b", filled(0xb1)),
                ("vbmeta_system_a", signed.clone()),
                ("vbmeta_system_b", signed),
                ("abl_a", filled(0xa2)),
                ("abl_b", filled(0xb2)),
                ("devinfo", filled(4)),
            ],
        ]
    }

    fn tablet_with(
        active: &'static str,
        edit: impl Fn(&mut Vec<(&'static str, Vec<u8>)>),
    ) -> Tablet {
        let mut luns = contents();
        luns.iter_mut().for_each(edit);
        Tablet {
            luns: BTreeMap::from([(0, disk(&luns[0])), (4, disk(&luns[1]))]),
            active: Some(active),
            cut_at: None,
            short: None,
            saved: Vec::new(),
        }
    }

    fn tablet(active: &'static str) -> Tablet {
        tablet_with(active, |_| {})
    }

    fn replace(name: &'static str, data: Vec<u8>) -> impl Fn(&mut Vec<(&'static str, Vec<u8>)>) {
        move |parts| {
            for part in parts.iter_mut().filter(|part| part.0 == name) {
                part.1.clone_from(&data);
            }
        }
    }

    fn scan(tablet: &Tablet) -> BackupScan {
        let check = check(&mut tablet.clone()).unwrap();
        BackupScan {
            plan: check.plan,
            merge: check.merge,
            free_bytes: None,
            model: Some("TB323FU".into()),
        }
    }

    struct Run {
        result: Result<Backup, String>,
        output: PathBuf,
        _dir: tempfile::TempDir,
    }

    impl Run {
        fn names(folder: &Path) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(folder)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        /// The folder of a run that failed after it began to read.
        fn left_over(&self) -> PathBuf {
            let names = Self::names(&self.output);
            assert_eq!(names.len(), 1, "{names:?}");
            assert!(names[0].ends_with(INCOMPLETE), "{names:?}");
            let folder = self.output.join(&names[0]);
            let image = Self::names(&folder.join("image"));
            assert!(
                !image.iter().any(|n| n.starts_with("rawprogram")),
                "{image:?}"
            );
            folder
        }
    }

    fn run_with_loader(tablet: &mut Tablet, scan: &BackupScan, loader: Option<&Path>) -> Run {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("out");
        fs::create_dir(&output).unwrap();
        let single = dir.path().join("prog.melf");
        fs::write(&single, b"loader").unwrap();
        let phases = PhaseReporter::from_labels(vec!["phase".into(); 5]);
        let loader = loader.unwrap_or(&single);
        let result = backup(tablet, loader, &output, scan, None, &phases);
        Run {
            result,
            output,
            _dir: dir,
        }
    }

    fn run(tablet: &mut Tablet, scan: &BackupScan) -> Run {
        run_with_loader(tablet, scan, None)
    }

    fn flash_rows(image: &Path) -> Vec<(String, String)> {
        let (xmls, patches) =
            ltbox_device::edl::collect_firmware_sources_for_flash(image, false).unwrap();
        assert!(patches.is_empty());
        let mut rows = Vec::new();
        for xml in xmls {
            let text = fs::read_to_string(xml.path()).unwrap();
            let doc = roxmltree::Document::parse(&text).unwrap();
            for node in doc.descendants().filter(|n| n.has_tag_name("program")) {
                let value = |name| node.attribute(name).unwrap().to_owned();
                rows.push((value("label"), value("filename")));
            }
        }
        rows
    }

    fn file_of<'a>(rows: &'a [(String, String)], label: &str) -> &'a str {
        &rows.iter().find(|row| row.0 == label).unwrap().1
    }

    #[test]
    fn slot_a_backup_is_a_flashable_folder() {
        let mut tablet = tablet("_a");
        let scan = scan(&tablet);
        let run = run(&mut tablet, &scan);
        let done = run.result.as_ref().unwrap();
        let name = done.folder.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("TB323FU_20"), "{name}");
        assert_eq!(Run::names(&run.output), [name]);
        let image = done.folder.join("image");

        let rows = flash_rows(&image);
        for (label, file) in rows.iter().filter(|row| !row.1.is_empty()) {
            assert!(image.join(file).is_file(), "{label}: {file}");
        }
        for (label, file) in [
            ("super", "super.img"),
            ("boot_a", "boot.img"),
            ("boot_b", ""),
            ("vbmeta_system_a", "vbmeta_system.img"),
            ("abl_a", "abl.elf"),
            ("userdata", ""),
            ("misc", ""),
            // Blank, as in a stock package: the flash mode decides.
            ("efisp", ""),
        ] {
            assert_eq!(file_of(&rows, label), file, "{label}");
        }
        assert!(fs::read(image.join("boot.img")).unwrap() == filled(0xa0));
        assert!(fs::read(image.join("super.img")).unwrap() == super_image("_a", "_b"));
        let main = fs::read(image.join("gpt_main4.bin")).unwrap();
        assert!(main == tablet.primary_gpt(4).unwrap());
        assert_eq!(fs::read(image.join(LOADER_FILE)).unwrap(), b"loader");

        let manifest = fs::read(done.folder.join("manifest.json")).unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
        assert_eq!(manifest["operation"], "firmware_backup");
        assert_eq!(manifest["model"], "TB323FU");
        assert_eq!(manifest["fingerprint"], FINGERPRINT);
        assert_eq!(
            (&manifest["slot"], &manifest["source_slot"]),
            (&"_a".into(), &"_a".into())
        );
        let files: Vec<_> = manifest["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| file["filename"].as_str().unwrap())
            .collect();
        for file in [
            "image/super.img",
            "image/gpt_backup0.bin",
            "image/rawprogram0.xml",
            "image/rawprogram4.xml",
            "device-private/persist.img",
        ] {
            assert!(files.contains(&file), "{file}: {files:?}");
        }
    }

    #[test]
    fn slot_b_backup_reads_b_and_restores_as_a() {
        let mut tablet = tablet("_b");
        let scan = scan(&tablet);
        let run = run(&mut tablet, &scan);
        let folder = &run.result.as_ref().unwrap().folder;
        let image = folder.join("image");
        let rows = flash_rows(&image);
        assert_eq!(file_of(&rows, "boot_a"), "boot.img");
        assert_eq!(file_of(&rows, "boot_b"), "");
        assert!(fs::read(image.join("boot.img")).unwrap() == filled(0xb0));
        assert!(fs::read(image.join("abl.elf")).unwrap() == filled(0xb2));
        assert!(!tablet.saved.iter().any(|name| name.ends_with("_a")));

        let saved = fs::read(image.join("super.img")).unwrap();
        let source = super_image("_a", "_b");
        let region = super_metadata::region_len(&source).unwrap() as usize;
        assert!(
            saved[region..] == source[region..],
            "the ROM itself changed"
        );
        for slot in [Slot::A, Slot::B] {
            let metadata = super_metadata::parse_active(&saved[..region], slot).unwrap();
            assert_eq!(metadata.check_backup_ready(Slot::A), Ok(()));
        }
        let manifest = fs::read_to_string(folder.join("manifest.json")).unwrap();
        assert!(manifest.contains("\"source_slot\": \"_b\""));
    }

    #[test]
    fn changed_layout_reads_no_image() {
        let mut now = tablet_with("_a", replace("persist", vec![1; 4 * SECTOR]));
        let run = run(&mut now, &scan(&tablet("_a")));
        assert_eq!(run.result.unwrap_err(), tr("err_fwbackup_changed"));
        assert!(now.saved.is_empty());
        assert!(Run::names(&run.output).is_empty());
    }

    #[test]
    fn switched_slot_or_new_update_reads_no_image() {
        let checked = scan(&tablet("_a"));
        for (mut now, error) in [
            (tablet("_b"), "err_fwbackup_changed"),
            (
                tablet_with("_a", replace("misc", misc(2))),
                "start_blocked_fwbackup_ota",
            ),
        ] {
            let run = run(&mut now, &checked);
            assert_eq!(run.result.unwrap_err(), tr(error));
            assert!(now.saved.is_empty());
        }
    }

    #[test]
    fn read_failure_leaves_no_xml_and_no_final_folder() {
        let mut tablet = tablet("_a");
        tablet.cut_at = Some("vbmeta_a");
        let scan = scan(&tablet);
        let run = run(&mut tablet, &scan);
        let error = run.result.as_ref().unwrap_err();
        assert!(
            error.contains("vbmeta_a") && error.contains("cable"),
            "{error}"
        );
        run.left_over();
    }

    #[test]
    fn verify_failure_removes_xml() {
        let mut tablet = tablet("_a");
        tablet.short = Some("vbmeta_a");
        let scan = scan(&tablet);
        let run = run(&mut tablet, &scan);
        assert!(run.result.as_ref().unwrap_err().contains("vbmeta_a"));
        let folder = run.left_over();
        assert!(folder.join("image/boot.img").is_file());
    }

    #[test]
    fn a_rom_flash_firmware_cannot_identify_is_success_with_a_note() {
        let no_avb = |image: &str| tr_args!("live_fwbackup_no_avb", image = image);
        for (name, image, note) in [
            (
                "vbmeta_system_a",
                vbmeta("NONE", None),
                tr("live_fwbackup_unknown_key"),
            ),
            ("vbmeta_system_a", filled(9), no_avb("vbmeta_system")),
            ("boot_a", filled(9), no_avb("boot")),
        ] {
            let mut tablet = tablet_with("_a", replace(name, image));
            let scan = scan(&tablet);
            let run = run(&mut tablet, &scan);
            assert_eq!(run.result.unwrap().note, Some(note));
        }
    }

    #[test]
    fn an_abl_flash_firmware_does_not_pass_gives_a_note() {
        use ltbox_patch::{abl::EfispLoad, key_map::KeyClass};
        let image = tempfile::tempdir().unwrap();
        let boot = vbmeta("SHA256_RSA4096", Some("testkey_rsa4096"));
        fs::write(image.path().join("boot.img"), boot).unwrap();
        for (model, efisp_load, key_class, noted) in [
            ("TB323FU", EfispLoad::Yes, KeyClass::Testkey, false),
            ("TB323FU", EfispLoad::No, KeyClass::Lenovo, false),
            ("TB323FU", EfispLoad::No, KeyClass::Testkey, true),
            ("TB323FU", EfispLoad::Undetermined, KeyClass::Lenovo, true),
            // No efisp there: Flash Firmware does not look at the ABL.
            ("TB320FC", EfispLoad::Undetermined, KeyClass::Testkey, false),
        ] {
            let identity = crate::FirmwareIdentity {
                efisp_load,
                key_class,
                fingerprint: None,
                model_token: Some(model.into()),
            };
            let note = flash_note(Some(&identity), image.path());
            let want = noted.then(|| tr("live_fwbackup_needs_abl"));
            assert_eq!(note, want, "{model} {efisp_load:?} {key_class:?}");
        }
    }

    /// An ABL that is read to the end and never loads `efisp`.
    fn abl_without_efisp() -> Vec<u8> {
        let mut data = vec![0; 6 * SECTOR];
        let mut put = |at: usize, bytes: &[u8]| data[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"MZ");
        put(0x3c, &[0x80]);
        put(0x80, b"PE\0\0");
        put(0x86, &[1]);
        put(0x94, &[0x60]);
        put(0x98, &0x20b_u16.to_le_bytes());
        put(0xd4, &0x200_u32.to_le_bytes());
        put(0xf8, b".text");
        put(0x104, &0x1000_u32.to_le_bytes());
        put(0x108, &0x5e00_u32.to_le_bytes());
        put(0x10c, &0x200_u32.to_le_bytes());
        put(0x11c, &0x2000_0000_u32.to_le_bytes());
        data
    }

    #[test]
    fn a_leftover_efisp_does_not_block_flash_firmware() {
        for active in ["_a", "_b"] {
            let mut tablet = tablet_with(active, |parts| {
                replace("efisp", filled(7))(parts);
                // Only the running slot's ABL counts.
                for (name, data) in parts.iter_mut().filter(|part| part.0.starts_with("abl_")) {
                    *data = match name.ends_with(active) {
                        true => abl_without_efisp(),
                        false => vec![5; 6 * SECTOR],
                    };
                }
            });
            let scan = scan(&tablet);
            let run = run(&mut tablet, &scan);
            let folder = &run.result.as_ref().unwrap().folder;
            let image = folder.join("image");
            let (xmls, _) =
                ltbox_device::edl::collect_firmware_sources_for_flash(&image, false).unwrap();
            let xmls: Vec<_> = xmls
                .iter()
                .map(|xml| ltbox_device::edl::RawprogramXml::read(xml.path()).unwrap())
                .collect();
            let abl = fs::read(image.join("abl.elf")).unwrap();
            let accepted =
                crate::workers::flash::validate_canoe_rawprogram(&xmls, Some(&abl), true);
            assert_eq!(accepted, Ok(()));
            let kept = fs::read(folder.join("device-private/efisp.img")).unwrap();
            assert!(kept == filled(7));
        }
    }

    #[test]
    fn a_table_that_cannot_become_slot_a_is_refused_by_the_check() {
        let mut tablet = tablet("_b");
        let disk = tablet.luns.get_mut(&4).unwrap();
        let mut gpt = GPT::read_from(&mut Cursor::new(&disk), SECTOR as u64).unwrap();
        for index in 1..=2 {
            // Boot control's mark for the slot that is not running.
            gpt[index].partition_type_guid = [
                0xd4, 0x6c, 0x03, 0x77, 0xd5, 0x03, 0xbb, 0x42, 0x8e, 0xd1, 0x37, 0xe5, 0xa8, 0x8b,
                0xaa, 0x34,
            ];
        }
        gpt.write_into(&mut Cursor::new(disk)).unwrap();
        let error = check(&mut tablet).err().unwrap();
        assert!(error.contains("boot_a"), "{error}");
    }

    #[test]
    fn a_file_held_open_for_a_moment_does_not_lose_the_backup() {
        let dir = tempfile::tempdir().unwrap();
        let (work, done) = (dir.path().join("x.incomplete"), dir.path().join("x"));
        fs::create_dir(&work).unwrap();
        fs::write(work.join("super.img"), b"rom").unwrap();
        // As a virus scanner does with a file that was just written.
        let held = fs::File::open(work.join("super.img")).unwrap();
        let scanner = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            drop(held);
        });
        finish(&work, &done).unwrap();
        scanner.join().unwrap();
        assert!(done.join("super.img").is_file() && !work.exists());
    }

    #[test]
    fn private_files_are_only_in_device_private() {
        let mut tablet = tablet("_b");
        let scan = scan(&tablet);
        let run = run(&mut tablet, &scan);
        let folder = &run.result.as_ref().unwrap().folder;
        let private = Run::names(&folder.join("device-private"));
        assert_eq!(private, ["devinfo.img", "mystery.img", "persist.img"]);
        let image = Run::names(&folder.join("image"));
        let rows = flash_rows(&folder.join("image"));
        for file in private {
            assert!(!image.contains(&file));
            let label = file.trim_end_matches(".img");
            assert_eq!(file_of(&rows, label), "");
        }
    }

    #[test]
    fn loader_manifest_copies_every_image() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("qsahara_device_programmer.xml");
        let write = |second: &str| {
            let text = format!(
                "<sahara_config><images><image image_id=\"13\" image_path=\"prog.melf\"/>\
                 <image image_id=\"34\" image_path=\"{second}\"/></images></sahara_config>"
            );
            fs::write(&manifest, text).unwrap();
        };
        fs::write(dir.path().join("prog.melf"), b"one").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub/two.elf"), b"two").unwrap();
        fs::write(dir.path().join("boot.img"), b"not the tablet's").unwrap();

        write("sub/two.elf");
        let mut source = tablet("_a");
        let scan = scan(&source);
        let run = run_with_loader(&mut source, &scan, Some(&manifest));
        let image = run.result.as_ref().unwrap().folder.join("image");
        assert_eq!(fs::read(image.join("prog.melf")).unwrap(), b"one");
        assert_eq!(fs::read(image.join("sub/two.elf")).unwrap(), b"two");
        assert!(!image.join(LOADER_FILE).exists());
        let found = crate::loader::find_edl_loader(&image).unwrap();
        assert!(preflight_loader(&found).is_ok());

        for bad in ["boot.img", "missing.elf"] {
            write(bad);
            let mut source = tablet("_a");
            let run = run_with_loader(&mut source, &scan, Some(&manifest));
            assert!(run.result.as_ref().unwrap_err().contains(bad));
            assert!(source.saved.is_empty());
            run.left_over();
        }
    }

    #[test]
    fn check_refuses_what_cannot_be_restored() {
        let error = |mut tablet: Tablet| check(&mut tablet).err();
        let mut no_slot = tablet("_a");
        no_slot.active = None;
        assert_eq!(error(no_slot), Some(tr("err_fwbackup_slot")));
        let shared = tablet_with("_a", replace("super", super_image("_a_b", "_b")));
        assert_eq!(error(shared), Some(tr("err_fwbackup_other_slot")));
        let empty = tablet_with("_a", replace("super", super_image("_b", "_b")));
        assert!(error(empty).is_some());
        let damaged = tablet_with("_a", replace("super", filled(0)));
        assert!(error(damaged).is_some());
        let missing = tablet_with("_a", |parts| parts.retain(|part| part.0 != "super"));
        assert!(error(missing).is_some_and(|error| error.contains("super")));
    }

    #[test]
    fn check_reports_an_unfinished_or_unreadable_update() {
        // Mid-update both slots own data; the update is the thing to report.
        let pending = tablet_with("_a", |parts| {
            replace("misc", misc(2))(parts);
            replace("super", super_image("_a_b", "_b"))(parts);
        });
        assert_eq!(scan(&pending).merge, MergeStatus::Pending);
        for misc in [filled(0), vec![0; 16 * SECTOR]] {
            let unknown = tablet_with("_a", replace("misc", misc));
            assert_eq!(scan(&unknown).merge, MergeStatus::Unknown);
        }
        let mut blank_misc = scan(&tablet("_a"));
        assert_eq!(blank_misc.merge, MergeStatus::Idle);
        blank_misc.free_bytes = Some(0);
        assert!(blank_misc.lacks_space());
    }

    #[test]
    fn an_efisp_with_content_is_part_of_the_firmware() {
        let mut data = vec![0; 2 * SECTOR];
        data[2 * SECTOR - 1] = 1;
        let tablet = tablet_with("_a", replace("efisp", data));
        let plan = scan(&tablet).plan;
        assert!(plan.reads.iter().any(|read| read.file == "efisp.img"));
    }

    #[test]
    fn low_space_is_refused_before_the_tablet_is_read() {
        let mut tablet = tablet("_a");
        let scan = scan(&tablet);
        let phases = PhaseReporter::from_labels(vec!["phase".into(); 5]);
        let dir = tempfile::tempdir().unwrap();
        let free = Some(scan.needed_bytes() - 1);
        let result = backup(
            &mut tablet,
            Path::new("x"),
            dir.path(),
            &scan,
            free,
            &phases,
        );
        assert!(result.is_err() && tablet.saved.is_empty());
        assert!(Run::names(dir.path()).is_empty());
    }
}
