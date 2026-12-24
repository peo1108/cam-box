//! GPT images for a backup: the tablet's own table, with slot A selected.

use super::ActiveSlot;
use crate::edl::GptPartitionInfo;

/// Type GUID Qualcomm's boot control HAL gives the partitions of the slot that
/// is not running, `77036cd4-03d5-42bb-8ed1-37e5a88baa34` in GPT byte order.
const INACTIVE_TYPE: [u8; 16] = [
    0xd4, 0x6c, 0x03, 0x77, 0xd5, 0x03, 0xbb, 0x42, 0x8e, 0xd1, 0x37, 0xe5, 0xa8, 0x8b, 0xaa, 0x34,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptImages {
    /// Sectors `0..first_usable_lba`.
    pub main: Vec<u8>,
    /// Everything after the last usable sector.
    pub backup: Vec<u8>,
    /// `backup` starts this many sectors before the end of the LUN.
    pub backup_from_end: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("GPT: {0}")]
pub struct GptError(String);

/// More than any real table needs, and little enough to hold in memory.
const MAX_BACKUP_SECTORS: u64 = 4096;
const HEADER_LEN: usize = 92;
const ENTRY_LEN: usize = 128;

/// Build both tables from the primary one, `primary` being the sectors
/// `0..first_usable_lba` as read from the LUN.
///
/// With slot B running, the type GUIDs and slot flags of each `_a`/`_b` pair in
/// the LUN are put back to the factory state, where slot A is the active one.
pub fn build(
    primary: &[u8],
    sector_size: usize,
    active: ActiveSlot,
) -> Result<GptImages, GptError> {
    let err = |what: &str| GptError(what.to_owned());
    if sector_size < 512 || primary.len() < 2 * sector_size {
        return Err(err("table is too short"));
    }
    let mut main = primary.to_vec();
    let mut header = main[sector_size..2 * sector_size].to_vec();
    if &header[..8] != b"EFI PART" {
        return Err(err("signature is missing"));
    }
    let header_len = u32_at(&header, 12) as usize;
    if !(HEADER_LEN..=sector_size).contains(&header_len) {
        return Err(err("header size is invalid"));
    }
    if header_crc(&header, header_len) != u32_at(&header, 16) {
        return Err(err("header checksum does not match"));
    }
    let own_lba = u64_at(&header, 24);
    let last_lba = u64_at(&header, 32);
    let first_usable = u64_at(&header, 40);
    let last_usable = u64_at(&header, 48);
    if own_lba != 1 || first_usable != (main.len() / sector_size) as u64 {
        return Err(err("header does not describe this table"));
    }
    if !main.len().is_multiple_of(sector_size)
        || last_usable < first_usable
        || last_lba <= last_usable
    {
        return Err(err("usable range is invalid"));
    }

    let entry_len = u32_at(&header, 84) as usize;
    let table_len = entry_len
        .checked_mul(u32_at(&header, 80) as usize)
        .filter(|_| entry_len >= ENTRY_LEN)
        .ok_or_else(|| err("entry size is invalid"))?;
    let table = usize::try_from(u64_at(&header, 72))
        .ok()
        .filter(|lba| *lba >= 2)
        .and_then(|lba| lba.checked_mul(sector_size))
        .and_then(|start| Some(start..start.checked_add(table_len)?))
        .filter(|range| range.end <= main.len())
        .ok_or_else(|| err("entries are outside the table"))?;
    if crc32fast::hash(&main[table.clone()]) != u32_at(&header, 88) {
        return Err(err("entry checksum does not match"));
    }

    let backup_from_end = last_lba - last_usable;
    let table_sectors = table_len.div_ceil(sector_size) as u64;
    if backup_from_end <= table_sectors || backup_from_end > MAX_BACKUP_SECTORS {
        return Err(err("backup table does not fit"));
    }

    if active == ActiveSlot::B {
        select_slot_a(&mut main[table.clone()], entry_len);
        // Written back, it would keep the tablet from starting slot A.
        if let Some(name) = main[table.clone()]
            .chunks_exact(entry_len)
            .filter(|entry| entry[..16] == INACTIVE_TYPE)
            .map(entry_name)
            .find(|name| name.ends_with("_a"))
        {
            return Err(GptError(format!("{name} is marked as not running")));
        }
        let crc = crc32fast::hash(&main[table.clone()]);
        header[88..92].copy_from_slice(&crc.to_le_bytes());
        seal(&mut header, header_len);
        main[sector_size..2 * sector_size].copy_from_slice(&header);
    }

    let mut backup = vec![0; backup_from_end as usize * sector_size];
    backup[..table_len].copy_from_slice(&main[table]);
    header[24..32].copy_from_slice(&last_lba.to_le_bytes());
    header[32..40].copy_from_slice(&own_lba.to_le_bytes());
    header[72..80].copy_from_slice(&(last_usable + 1).to_le_bytes());
    seal(&mut header, header_len);
    let at = backup.len() - sector_size;
    backup[at..].copy_from_slice(&header);
    Ok(GptImages {
        main,
        backup,
        backup_from_end,
    })
}

/// The partitions `primary` (as passed to [`build`]) describes.
pub fn partitions(
    lun: u8,
    primary: &[u8],
    sector_size: usize,
) -> Result<Vec<GptPartitionInfo>, GptError> {
    let err = |e: &dyn std::fmt::Display| GptError(format!("LUN {lun}: {e}"));
    // gptman reads ahead of the last entry, which can end the table.
    let mut table = primary.to_vec();
    table.resize(primary.len() + sector_size, 0);
    let gpt = gptman::GPT::read_from(&mut std::io::Cursor::new(table), sector_size as u64)
        .map_err(|e| err(&e))?;
    let mut parts = Vec::new();
    for (_, part) in gpt.iter().filter(|(_, part)| part.is_used()) {
        let num_sectors = part.size().map_err(|e| err(&e))?;
        parts.push(GptPartitionInfo {
            lun,
            name: part.partition_name.as_str().to_owned(),
            start_sector: part.starting_lba,
            num_sectors,
            size_bytes: num_sectors
                .checked_mul(sector_size as u64)
                .ok_or_else(|| err(&"partition is too large"))?,
        });
    }
    Ok(parts)
}

/// Undo what the boot control HAL did when it switched to slot B.
fn select_slot_a(table: &mut [u8], entry_len: usize) {
    let names: Vec<String> = table.chunks_exact(entry_len).map(entry_name).collect();
    for (a, name) in names.iter().enumerate() {
        let Some(base) = name.strip_suffix("_a") else {
            continue;
        };
        let partner = format!("{base}_b");
        let Some(b) = names.iter().position(|name| *name == partner) else {
            continue;
        };
        let (a, b) = (a * entry_len, b * entry_len);
        let kind_a: [u8; 16] = table[a..a + 16].try_into().unwrap();
        let kind_b: [u8; 16] = table[b..b + 16].try_into().unwrap();
        if kind_a == INACTIVE_TYPE && kind_b != INACTIVE_TYPE {
            table[a..a + 16].copy_from_slice(&kind_b);
            table[b..b + 16].copy_from_slice(&kind_a);
        }
        // Attribute bits 48..=55: priority, active, retry count, successful.
        table[a + 54] = 0;
        table[b + 54] = 0;
    }
}

fn entry_name(entry: &[u8]) -> String {
    let units = entry[56..ENTRY_LEN]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .take_while(|unit| *unit != 0);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn header_crc(header: &[u8], len: usize) -> u32 {
    let mut bytes = header[..len].to_vec();
    bytes[16..20].fill(0);
    crc32fast::hash(&bytes)
}

fn seal(header: &mut [u8], len: usize) {
    let crc = header_crc(header, len);
    header[16..20].copy_from_slice(&crc.to_le_bytes());
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gptman::{GPT, GPTPartitionEntry};
    use std::io::Cursor;

    pub(crate) const REAL: [u8; 16] = [0x22; 16];
    const SECTORS: usize = 256;

    /// A disk whose partitions are `(name, type GUID, attribute bits)`.
    pub(crate) fn disk(sector_size: usize, parts: &[(&str, [u8; 16], u64)]) -> Vec<u8> {
        let mut disk = Cursor::new(vec![0; sector_size * SECTORS]);
        let mut gpt = GPT::new_from(&mut disk, sector_size as u64, [0x11; 16]).unwrap();
        for (index, (name, kind, bits)) in parts.iter().enumerate() {
            let start = 64 + index as u64 * 4;
            gpt[index as u32 + 1] = GPTPartitionEntry {
                partition_type_guid: *kind,
                unique_partition_guid: [index as u8 + 1; 16],
                starting_lba: start,
                ending_lba: start + 3,
                attribute_bits: *bits,
                partition_name: (*name).into(),
            };
        }
        gpt.write_into(&mut disk).unwrap();
        disk.into_inner()
    }

    pub(crate) fn primary(disk: &[u8], sector_size: usize) -> &[u8] {
        let gpt = GPT::read_from(&mut Cursor::new(disk), sector_size as u64).unwrap();
        &disk[..gpt.header.first_usable_lba as usize * sector_size]
    }

    /// Put `images` on an empty disk and read back the primary table, or the
    /// backup one when the primary is left out.
    fn read_back(images: &GptImages, sector_size: usize, backup_only: bool) -> GPT {
        let mut disk = vec![0; sector_size * SECTORS];
        if !backup_only {
            disk[..images.main.len()].copy_from_slice(&images.main);
        }
        let at = (SECTORS - images.backup_from_end as usize) * sector_size;
        assert_eq!(at + images.backup.len(), disk.len());
        disk[at..].copy_from_slice(&images.backup);
        GPT::read_from(&mut Cursor::new(disk), sector_size as u64).unwrap()
    }

    fn rows(gpt: &GPT) -> Vec<(String, [u8; 16], u64)> {
        gpt.iter()
            .filter(|(_, p)| p.is_used())
            .map(|(_, p)| {
                (
                    p.partition_name.as_str().to_owned(),
                    p.partition_type_guid,
                    p.attribute_bits,
                )
            })
            .collect()
    }

    #[test]
    fn partitions_come_from_the_table_that_is_saved() {
        let disk = disk(4096, &[("boot_a", REAL, 0), ("misc", REAL, 0)]);
        let mut table = primary(&disk, 4096).to_vec();
        let rows = partitions(4, &table, 4096).unwrap();
        let rows: Vec<_> = rows
            .iter()
            .map(|p| {
                let place = (p.start_sector, p.num_sectors, p.size_bytes);
                (p.lun, p.name.as_str(), place)
            })
            .collect();
        assert_eq!(
            rows,
            [(4, "boot_a", (64, 4, 16384)), (4, "misc", (68, 4, 16384)),]
        );
        table[2 * 4096 + 40] ^= 1;
        assert!(partitions(4, &table, 4096).is_err());
    }

    #[test]
    fn slot_a_tables_are_the_devices_own() {
        for sector_size in [512, 4096] {
            let disk = disk(
                sector_size,
                &[("boot_a", REAL, 7 << 48), ("boot_b", INACTIVE_TYPE, 0)],
            );
            let images = build(primary(&disk, sector_size), sector_size, ActiveSlot::A).unwrap();
            assert!(images.main == primary(&disk, sector_size));
            // gptman wrote its own backup table to the end of the disk.
            assert!(images.backup == disk[disk.len() - images.backup.len()..]);
        }
    }

    #[test]
    fn slot_b_becomes_factory_slot_a() {
        const KEEP: u64 = 1 << 60;
        let disk = disk(
            4096,
            &[
                ("boot_a", INACTIVE_TYPE, 0x3a << 48),
                ("boot_b", REAL, KEEP | 0x6f << 48),
                ("misc", [0x33; 16], 5 << 48),
                ("xbl_b", [0x44; 16], 0x6f << 48),
            ],
        );
        let images = build(primary(&disk, 4096), 4096, ActiveSlot::B).unwrap();
        let want = [
            ("boot_a".to_owned(), REAL, 0),
            ("boot_b".to_owned(), INACTIVE_TYPE, KEEP),
            ("misc".to_owned(), [0x33; 16], 5 << 48),
            ("xbl_b".to_owned(), [0x44; 16], 0x6f << 48),
        ];
        for backup_only in [false, true] {
            assert_eq!(rows(&read_back(&images, 4096, backup_only)), want);
        }
        let ids: Vec<_> = read_back(&images, 4096, false)
            .iter()
            .filter(|(_, p)| p.is_used())
            .map(|(_, p)| (p.unique_partition_guid[0], p.starting_lba))
            .collect();
        assert_eq!(ids, [(1, 64), (2, 68), (3, 72), (4, 76)]);
    }

    #[test]
    fn a_slot_a_that_stays_inactive_is_refused() {
        // Its partner is on another LUN, or is marked inactive as well.
        for parts in [
            &[("xbl_a", INACTIVE_TYPE, 0)][..],
            &[
                ("boot_a", INACTIVE_TYPE, 0),
                ("boot_b", INACTIVE_TYPE, 0x6f << 48),
            ],
        ] {
            let disk = disk(4096, parts);
            let error = build(primary(&disk, 4096), 4096, ActiveSlot::B).unwrap_err();
            assert!(error.to_string().contains(parts[0].0), "{error}");
        }
    }

    #[test]
    fn both_real_types_are_left_alone() {
        let disk = disk(
            4096,
            &[
                ("vbmeta_system_a", REAL, 0),
                ("vbmeta_system_b", [0x55; 16], 0),
            ],
        );
        let images = build(primary(&disk, 4096), 4096, ActiveSlot::B).unwrap();
        assert!(images.main == primary(&disk, 4096));
    }

    #[test]
    fn damaged_tables_are_refused() {
        let disk = disk(4096, &[("boot_a", REAL, 0)]);
        let good = primary(&disk, 4096);
        assert!(build(good, 4096, ActiveSlot::A).is_ok());
        assert!(build(&good[..good.len() - 1], 4096, ActiveSlot::A).is_err());
        assert!(build(&good[..4096], 4096, ActiveSlot::A).is_err());
        assert!(build(&[], 4096, ActiveSlot::A).is_err());
        assert!(build(good, 0, ActiveSlot::A).is_err());
        // Signature, a header field, a partition entry.
        for at in [4096, 4096 + 40, 2 * 4096 + 56] {
            let mut bad = good.to_vec();
            bad[at] ^= 1;
            assert!(build(&bad, 4096, ActiveSlot::A).is_err(), "{at}");
        }
        // Valid checksums over hostile numbers.
        for (at, value) in [
            (12, u64::from(u32::MAX)),
            (48, u64::MAX),
            (48, 0),
            (72, u64::MAX),
            (80, u64::from(u32::MAX) << 32 | 128),
            (80, 128 << 32 | u64::from(u32::MAX)),
        ] {
            let mut bad = good.to_vec();
            let header = &mut bad[4096..8192];
            header[at..at + 8].copy_from_slice(&value.to_le_bytes());
            header[16..20].fill(0);
            let crc = crc32fast::hash(&header[..92]);
            header[16..20].copy_from_slice(&crc.to_le_bytes());
            assert!(build(&bad, 4096, ActiveSlot::B).is_err(), "{at} {value:x}");
        }
    }
}
