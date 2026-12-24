//! Turn the running ROM into a firmware folder both flash modes accept.
//!
//! Nothing here talks to the device: it decides what to read, where each image
//! belongs, and what the rawprogram XMLs say. The flash modes always write and
//! boot slot A, so a ROM running on slot B is planned as slot A firmware.

pub mod gpt;
pub mod xml;

use crate::edl::GptPartitionInfo;
use ltbox_core::partition_lun::strip_slot_suffix;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveSlot {
    A,
    B,
}

/// What the running ROM does with the `efisp` partition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Efisp {
    Blank,
    /// It has content, but the ROM's ABL does not load it.
    Unused,
    Firmware,
}

/// What a backup does with a partition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartitionClass {
    /// Part of the firmware: read and referenced by the XML.
    Rom,
    /// Belongs to this tablet alone: read, but never flashed back by the XML.
    Private,
    /// User data, logs and scratch space: not read.
    Skip,
}

/// One partition to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRead {
    pub source: GptPartitionInfo,
    /// File name inside `image/`, or `device-private/` when `private`.
    pub file: String,
    pub private: bool,
}

/// One rawprogram `<program>` entry; without a file it only marks the place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlEntry {
    pub label: String,
    pub lun: u8,
    pub start_sector: u64,
    pub num_sectors: u64,
    pub file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupPlan {
    pub active: ActiveSlot,
    pub reads: Vec<ImageRead>,
    pub entries: Vec<XmlEntry>,
    /// Partitions no rule knows. They are read as private.
    pub unknown: Vec<String>,
    pub total_bytes: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PlanError {
    #[error("partition {0} is missing")]
    Missing(String),
    #[error("partition {0} appears more than once")]
    Duplicate(String),
    #[error("the two slots of {0} differ in size")]
    SlotSize(String),
    #[error("partition sizes overflow")]
    Overflow,
}

/// State of the last OTA according to the bootloader message in `misc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeStatus {
    Idle,
    Pending,
    Unknown,
}

const ROM: &[&str] = &[
    "apdp",
    "apdpb",
    "efisp",
    "lenovocust",
    "lenovoraw",
    "logfs",
    "storsec",
    "super",
    "toolsfv",
    "vm-persist",
];

const SKIP: &[&str] = &[
    "align_to_128k_1",
    "align_to_128k_2",
    "ddr",
    "last_parti",
    "logdump",
    "mdcompress",
    "metadata",
    "misc",
    "pstoredump",
    "rawdump",
    "userdata",
    "xbl_sc_logs",
    "xbl_sc_test_mode",
];

const PRIVATE: &[&str] = &[
    "cdt",
    "connsec",
    "devinfo",
    "dpm",
    "frp",
    "fs_bkup",
    "fsc",
    "fsg",
    "keystore",
    "lenovolock",
    "modemst1",
    "modemst2",
    "oemowninfo",
    "persist",
    "proinfo",
    "qmcs",
    "secdata",
    "spunvm",
    "ssd",
    "tzsc",
    "uefivarstore",
];

/// Without these the folder is not a firmware either flash mode can use.
const REQUIRED: &[&str] = &["super", "boot_a", "vbmeta_a", "vbmeta_system_a", "abl_a"];

/// Class of a GPT label, and whether a rule names it. Every slotted partition
/// is firmware unless its base name is listed as private or skipped.
pub fn classify(label: &str) -> (PartitionClass, bool) {
    let label = label.to_ascii_lowercase();
    let base = strip_slot_suffix(&label);
    if SKIP.contains(&base) {
        (PartitionClass::Skip, true)
    } else if PRIVATE.contains(&base) {
        (PartitionClass::Private, true)
    } else if base != label || ROM.contains(&base) {
        (PartitionClass::Rom, true)
    } else {
        (PartitionClass::Private, false)
    }
}

/// File name without extension. GPT labels come from the device, so anything
/// but plain ASCII name characters is replaced.
fn file_stem(label: &str) -> String {
    label
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            c if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') => c,
            _ => '_',
        })
        .collect()
}

fn file_extension(stem: &str) -> &'static str {
    // The name both flash modes look for.
    if stem == "abl" { "elf" } else { "img" }
}

/// Plan the backup of the ROM on slot `active`. An `efisp` the ROM does not use
/// is left to the flash mode, as stock firmware does: an image there would tell
/// it that the package brings its own.
pub fn build_plan(
    parts: &[GptPartitionInfo],
    active: ActiveSlot,
    efisp: Efisp,
) -> Result<BackupPlan, PlanError> {
    let mut seen = BTreeSet::new();
    for part in parts {
        if !seen.insert((part.lun, part.name.to_ascii_lowercase())) {
            return Err(PlanError::Duplicate(part.name.clone()));
        }
    }
    for label in REQUIRED {
        find_one(parts, label)?;
    }

    // What each partition's image is read from: `Some((source, private, stem))`.
    let mut unknown = Vec::new();
    let mut picked = Vec::with_capacity(parts.len());
    for part in parts {
        let label = part.name.to_ascii_lowercase();
        let (class, known) = classify(&label);
        if !known {
            unknown.push(part.name.clone());
        }
        picked.push(match class {
            PartitionClass::Skip => None,
            PartitionClass::Private => Some((part, true, file_stem(&label))),
            PartitionClass::Rom if label == "efisp" && efisp != Efisp::Firmware => {
                (efisp == Efisp::Unused).then(|| (part, true, file_stem(&label)))
            }
            PartitionClass::Rom => match (label.strip_suffix("_b"), active) {
                (Some(base), ActiveSlot::B) => {
                    find_one(parts, &format!("{base}_a"))?;
                    None
                }
                (Some(_), ActiveSlot::A) => None,
                (None, _) => {
                    let source = match (label.strip_suffix("_a"), active) {
                        (Some(base), ActiveSlot::B) => find_one(parts, &format!("{base}_b"))?,
                        _ => part,
                    };
                    if source.num_sectors != part.num_sectors {
                        return Err(PlanError::SlotSize(part.name.clone()));
                    }
                    Some((source, false, file_stem(strip_slot_suffix(&label))))
                }
            },
        });
    }

    let mut uses = BTreeMap::new();
    for (_, private, stem) in picked.iter().flatten() {
        *uses.entry((*private, stem.clone())).or_insert(0u32) += 1;
    }
    let mut plan = BackupPlan {
        active,
        reads: Vec::new(),
        entries: Vec::with_capacity(parts.len()),
        unknown,
        total_bytes: 0,
    };
    let mut files = BTreeSet::new();
    for (part, pick) in parts.iter().zip(picked) {
        let mut entry = XmlEntry {
            label: part.name.clone(),
            lun: part.lun,
            start_sector: part.start_sector,
            num_sectors: part.num_sectors,
            file: None,
        };
        if let Some((source, private, stem)) = pick {
            let extension = file_extension(&stem);
            let file = if uses[&(private, stem.clone())] > 1 {
                format!("{stem}_lun{}.{extension}", part.lun)
            } else {
                format!("{stem}.{extension}")
            };
            // Labels that only differ in replaced characters.
            if !files.insert((private, file.clone())) {
                return Err(PlanError::Duplicate(part.name.clone()));
            }
            entry.file = (!private).then(|| file.clone());
            plan.total_bytes = plan
                .total_bytes
                .checked_add(source.size_bytes)
                .ok_or(PlanError::Overflow)?;
            plan.reads.push(ImageRead {
                source: source.clone(),
                file,
                private,
            });
        }
        plan.entries.push(entry);
    }
    Ok(plan)
}

/// The one partition called `label` on any LUN.
fn find_one<'a>(
    parts: &'a [GptPartitionInfo],
    label: &str,
) -> Result<&'a GptPartitionInfo, PlanError> {
    let mut matches = parts.iter().filter(|p| p.name.eq_ignore_ascii_case(label));
    let first = matches
        .next()
        .ok_or_else(|| PlanError::Missing(label.to_owned()))?;
    match matches.next() {
        Some(_) => Err(PlanError::Duplicate(label.to_owned())),
        None => Ok(first),
    }
}

/// Where the boot control HAL keeps the Virtual A/B message in `misc`:
/// version u8, magic u32, merge status u8.
/// <https://android.googlesource.com/platform/bootable/recovery/+/refs/heads/main/bootloader_message/include/bootloader_message/bootloader_message.h>
pub const MERGE_MESSAGE_OFFSET: usize = 32 * 1024;
pub const MERGE_MESSAGE_LEN: usize = 6;
const MERGE_MAGIC: u32 = 0x5674_0ab0;

/// OTA state from the start of `misc`, at least up to the message's end.
pub fn merge_status(misc: &[u8]) -> MergeStatus {
    let Some(message) = misc.get(MERGE_MESSAGE_OFFSET..MERGE_MESSAGE_OFFSET + MERGE_MESSAGE_LEN)
    else {
        return MergeStatus::Unknown;
    };
    if message[1..5] != MERGE_MAGIC.to_le_bytes() {
        return MergeStatus::Unknown;
    }
    match message[5] {
        // None, cancelled.
        0 | 4 => MergeStatus::Idle,
        // Snapshotted (installed, not booted or not merged yet), merging.
        2 | 3 => MergeStatus::Pending,
        _ => MergeStatus::Unknown,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn part(lun: u8, name: &str, start: u64, sectors: u64) -> GptPartitionInfo {
        GptPartitionInfo {
            lun,
            name: name.into(),
            start_sector: start,
            num_sectors: sectors,
            size_bytes: sectors * 4096,
        }
    }

    /// Partitions laid out back to back from sector 6, as `(lun, name, sectors)`.
    pub(crate) fn table(rows: &[(u8, &str, u64)]) -> Vec<GptPartitionInfo> {
        let mut next = [6u64; 8];
        rows.iter()
            .map(|(lun, name, sectors)| {
                let start = next[usize::from(*lun)];
                next[usize::from(*lun)] += sectors;
                part(*lun, name, start, *sectors)
            })
            .collect()
    }

    pub(crate) fn tb323() -> Vec<GptPartitionInfo> {
        table(&[
            (0, "oemowninfo", 256),
            (0, "ssd", 2),
            (0, "persist", 8192),
            (0, "misc", 256),
            (0, "frp", 128),
            (0, "super", 5_242_880),
            (0, "vbmeta_system_a", 16),
            (0, "vbmeta_system_b", 16),
            (0, "metadata", 16384),
            (0, "rawdump", 131_072),
            (0, "dataext_a", 131_072),
            (0, "dataext_b", 131_072),
            (0, "userdata", 50_000_000),
            (1, "xbl_a", 896),
            (1, "xbl_config_a", 115),
            (1, "apdp", 64),
            (1, "last_parti", 1),
            (2, "xbl_b", 896),
            (2, "xbl_config_b", 115),
            (2, "apdpb", 64),
            (2, "last_parti", 1),
            (4, "abl_a", 256),
            (4, "boot_a", 24576),
            (4, "vbmeta_a", 16),
            (4, "vendor_boot_a", 24576),
            (4, "init_boot_a", 2048),
            (4, "abl_b", 256),
            (4, "boot_b", 24576),
            (4, "vbmeta_b", 16),
            (4, "vendor_boot_b", 24576),
            (4, "init_boot_b", 2048),
            (4, "efisp", 768),
            (4, "devinfo", 1),
            (4, "toolsfv", 256),
            (5, "modemst1", 1024),
            (5, "fsg", 1024),
        ])
    }

    fn entry<'a>(plan: &'a BackupPlan, label: &str) -> &'a XmlEntry {
        plan.entries.iter().find(|e| e.label == label).unwrap()
    }

    fn read<'a>(plan: &'a BackupPlan, file: &str) -> &'a ImageRead {
        plan.reads.iter().find(|r| r.file == file).unwrap()
    }

    #[test]
    fn slot_b_reads_b_and_targets_a() {
        let parts = tb323();
        let plan = build_plan(&parts, ActiveSlot::B, Efisp::Firmware).unwrap();
        for (label, file, source) in [
            ("boot_a", "boot.img", "boot_b"),
            ("abl_a", "abl.elf", "abl_b"),
            ("xbl_a", "xbl.img", "xbl_b"),
        ] {
            let target = parts.iter().find(|p| p.name == label).unwrap();
            let entry = entry(&plan, label);
            assert_eq!(entry.file.as_deref(), Some(file));
            assert_eq!(
                (entry.lun, entry.start_sector),
                (target.lun, target.start_sector)
            );
            assert_eq!(read(&plan, file).source.name, source);
        }
        assert_eq!(read(&plan, "xbl.img").source.lun, 2);
        assert!(plan.reads.iter().all(|r| !r.source.name.ends_with("_a")));
    }

    #[test]
    fn slot_a_reads_a() {
        let plan = build_plan(&tb323(), ActiveSlot::A, Efisp::Firmware).unwrap();
        assert_eq!(read(&plan, "boot.img").source.name, "boot_a");
        assert!(plan.reads.iter().all(|r| !r.source.name.ends_with("_b")));
    }

    #[test]
    fn every_partition_has_one_entry_and_slot_b_is_a_placeholder() {
        let parts = tb323();
        for active in [ActiveSlot::A, ActiveSlot::B] {
            let plan = build_plan(&parts, active, Efisp::Firmware).unwrap();
            assert_eq!(plan.entries.len(), parts.len());
            for (entry, part) in plan.entries.iter().zip(&parts) {
                assert_eq!(
                    (
                        &entry.label,
                        entry.lun,
                        entry.start_sector,
                        entry.num_sectors
                    ),
                    (&part.name, part.lun, part.start_sector, part.num_sectors)
                );
                if part.name.ends_with("_b") {
                    assert_eq!(entry.file, None, "{}", part.name);
                }
            }
            for label in ["userdata", "metadata", "misc", "persist", "devinfo"] {
                assert_eq!(entry(&plan, label).file, None, "{label}");
            }
        }
    }

    #[test]
    fn private_images_are_never_in_an_entry() {
        let plan = build_plan(&tb323(), ActiveSlot::B, Efisp::Firmware).unwrap();
        let private: Vec<_> = plan.reads.iter().filter(|r| r.private).collect();
        for label in ["persist", "devinfo", "oemowninfo", "modemst1", "fsg", "frp"] {
            assert!(private.iter().any(|r| r.source.name == label), "{label}");
        }
        for read in &plan.reads {
            let used = plan
                .entries
                .iter()
                .any(|e| e.file.as_ref() == Some(&read.file));
            assert_eq!(used, !read.private, "{}", read.file);
        }
        for label in ["userdata", "metadata", "misc", "rawdump", "last_parti"] {
            assert!(
                plan.reads.iter().all(|r| r.source.name != label),
                "{label} is not read"
            );
        }
    }

    #[test]
    fn flash_facing_names_and_total() {
        let plan = build_plan(&tb323(), ActiveSlot::A, Efisp::Firmware).unwrap();
        for file in [
            "boot.img",
            "vendor_boot.img",
            "init_boot.img",
            "vbmeta.img",
            "vbmeta_system.img",
            "abl.elf",
            "super.img",
            "efisp.img",
        ] {
            assert!(!read(&plan, file).private, "{file}");
        }
        let total: u64 = plan.reads.iter().map(|r| r.source.size_bytes).sum();
        assert_eq!(plan.total_bytes, total);
        assert!(plan.unknown.is_empty());
    }

    #[test]
    fn blank_efisp_is_a_placeholder() {
        let plan = build_plan(&tb323(), ActiveSlot::A, Efisp::Blank).unwrap();
        assert_eq!(entry(&plan, "efisp").file, None);
        assert!(plan.reads.iter().all(|r| r.source.name != "efisp"));
    }

    #[test]
    fn unused_efisp_is_kept_private() {
        let plan = build_plan(&tb323(), ActiveSlot::A, Efisp::Unused).unwrap();
        assert_eq!(entry(&plan, "efisp").file, None);
        let read = plan.reads.iter().find(|r| r.source.name == "efisp");
        assert!(read.unwrap().private);
    }

    #[test]
    fn unknown_partition_is_private_and_reported() {
        let mut parts = tb323();
        parts.push(part(3, "../Odd Name", 6, 8));
        let plan = build_plan(&parts, ActiveSlot::A, Efisp::Firmware).unwrap();
        assert_eq!(plan.unknown, ["../Odd Name"]);
        assert_eq!(entry(&plan, "../Odd Name").file, None);
        let read = plan.reads.last().unwrap();
        assert!(read.private);
        assert_eq!(read.file, ".._odd_name.img");
    }

    #[test]
    fn a_name_on_two_luns_gives_two_files() {
        let mut parts = tb323();
        parts.push(part(3, "fsg", 6, 8));
        parts.push(part(3, "Toolsfv", 20, 8));
        let plan = build_plan(&parts, ActiveSlot::A, Efisp::Firmware).unwrap();
        for file in [
            "fsg_lun5.img",
            "fsg_lun3.img",
            "toolsfv_lun4.img",
            "toolsfv_lun3.img",
        ] {
            read(&plan, file);
        }
        let mut files: Vec<_> = plan.reads.iter().map(|r| (r.private, &r.file)).collect();
        files.sort();
        files.dedup();
        assert_eq!(files.len(), plan.reads.len());
    }

    #[test]
    fn unusable_layouts_are_refused() {
        let build = |edit: &dyn Fn(&mut Vec<GptPartitionInfo>), active| {
            let mut parts = tb323();
            edit(&mut parts);
            build_plan(&parts, active, Efisp::Firmware)
        };
        let resize = |parts: &mut Vec<GptPartitionInfo>| {
            let boot = parts.iter_mut().find(|p| p.name == "boot_b").unwrap();
            boot.num_sectors += 1;
        };
        assert_eq!(
            build(&resize, ActiveSlot::B),
            Err(PlanError::SlotSize("boot_a".into()))
        );
        assert!(build(&resize, ActiveSlot::A).is_ok());
        for (gone, active, missing) in [
            ("dataext_a", ActiveSlot::B, "dataext_a"),
            ("dataext_b", ActiveSlot::B, "dataext_b"),
            ("super", ActiveSlot::A, "super"),
            ("vbmeta_system_a", ActiveSlot::A, "vbmeta_system_a"),
            ("abl_a", ActiveSlot::A, "abl_a"),
        ] {
            assert_eq!(
                build(&|parts| parts.retain(|p| p.name != gone), active),
                Err(PlanError::Missing(missing.into()))
            );
        }
        assert_eq!(
            build(&|parts| parts.push(part(4, "boot_a", 0, 1)), ActiveSlot::A),
            Err(PlanError::Duplicate("boot_a".into()))
        );
    }

    #[test]
    fn tb322_only_partitions_are_classified() {
        for (label, class) in [
            ("lenovocust", PartitionClass::Rom),
            ("lenovoraw", PartitionClass::Rom),
            ("LENOVOLOCK", PartitionClass::Private),
            ("proinfo", PartitionClass::Private),
            ("pstoredump", PartitionClass::Skip),
            ("ALIGN_TO_128K_2", PartitionClass::Skip),
            ("devinfo_a", PartitionClass::Private),
            ("tz_a", PartitionClass::Rom),
        ] {
            assert_eq!(classify(label), (class, true), "{label}");
        }
        assert_eq!(classify("mystery"), (PartitionClass::Private, false));
    }

    #[test]
    fn merge_status_reads_the_misc_message() {
        let misc = |status: u8| {
            let mut bytes = vec![0; 40960];
            bytes[32768..32775].copy_from_slice(&[2, 0xb0, 0x0a, 0x74, 0x56, status, 0]);
            bytes
        };
        for (status, want) in [
            (0, MergeStatus::Idle),
            (1, MergeStatus::Unknown),
            (2, MergeStatus::Pending),
            (3, MergeStatus::Pending),
            (4, MergeStatus::Idle),
            (9, MergeStatus::Unknown),
        ] {
            assert_eq!(merge_status(&misc(status)), want, "{status}");
        }
        assert_eq!(merge_status(&[0; 40960]), MergeStatus::Unknown);
        assert_eq!(merge_status(&misc(0)[..32770]), MergeStatus::Unknown);
    }
}
