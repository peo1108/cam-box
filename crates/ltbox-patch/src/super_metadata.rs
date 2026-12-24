//! Logical partition (liblp) metadata at the start of the `super` partition.
//!
//! Each boot slot has its own metadata copy, and only the running slot's copy
//! describes the installed ROM: an OTA rewrites the target slot's copy and
//! leaves the other one as it was. A firmware backup taken on slot B is turned
//! into slot A firmware by renaming slot B's metadata and writing it to every
//! copy. Partition contents are never touched.
//!
//! Layout: <https://android.googlesource.com/platform/system/core/+/refs/heads/main/fs_mgr/liblp/include/liblp/metadata_format.h>

use sha2::{Digest, Sha256};

const GEOMETRY_OFFSETS: [usize; 2] = [4096, 8192];
const GEOMETRY_SIZE: usize = 4096;
const GEOMETRY_MIN_STRUCT: usize = 52;
const GEOMETRY_MAGIC: u32 = 0x616c_4467;
const HEADER_MAGIC: u32 = 0x414c_5030;
const HEADER_MIN_SIZE: usize = 128;
const MAJOR_VERSION: u16 = 10;
/// Bytes before the first metadata copy.
pub const HEAD_LEN: usize = 12288;
const MAX_METADATA_SIZE: usize = 1024 * 1024;
const MAX_SLOTS: usize = 8;
const NAME_LEN: usize = 36;
const DESCRIPTORS: usize = 80;
/// Partitions an OTA keeps its copy-on-write data in, e.g. `system_b-cow`.
const COW_SUFFIX: &str = "-cow";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    A,
    B,
}

impl Slot {
    fn index(self) -> usize {
        match self {
            Self::A => 0,
            Self::B => 1,
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::A => "_a",
            Self::B => "_b",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SuperError {
    #[error("super metadata: {0}")]
    Invalid(String),
    #[error("super metadata: the inactive slot still owns partition data")]
    OtherSlotHasData,
    #[error("super metadata: the active slot owns no partition data")]
    ActiveSlotEmpty,
}

type Result<T> = std::result::Result<T, SuperError>;

fn invalid(message: impl Into<String>) -> SuperError {
    SuperError::Invalid(message.into())
}

/// `len` bytes at `at`; every offset comes from the image, so it is untrusted.
fn slice(bytes: &[u8], at: usize, len: usize) -> Result<&[u8]> {
    at.checked_add(len)
        .and_then(|end| bytes.get(at..end))
        .ok_or_else(|| invalid(format!("{len} bytes at {at} lie outside the data")))
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes([
        slice(bytes, at, 2)?[0],
        slice(bytes, at, 2)?[1],
    ]))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<usize> {
    let raw = slice(bytes, at, 4)?;
    usize::try_from(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
        .map_err(|_| invalid("value does not fit in memory"))
}

/// SHA-256 of `bytes` with the 32-byte checksum field at `field` read as zero.
fn sealed_digest(bytes: &[u8], field: usize) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(&bytes[..field]);
    hash.update([0; 32]);
    hash.update(&bytes[field + 32..]);
    hash.finalize().into()
}

#[derive(Debug, Clone, Copy)]
struct Geometry {
    max_size: usize,
    slots: usize,
}

impl Geometry {
    fn read(head: &[u8]) -> Result<Self> {
        let mut last = invalid("no geometry");
        for at in GEOMETRY_OFFSETS {
            match slice(head, at, GEOMETRY_SIZE).and_then(Self::parse) {
                Ok(geometry) => return Ok(geometry),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    fn parse(raw: &[u8]) -> Result<Self> {
        if u32_at(raw, 0)? != GEOMETRY_MAGIC as usize {
            return Err(invalid("bad geometry magic"));
        }
        let size = u32_at(raw, 4)?;
        if !(GEOMETRY_MIN_STRUCT..=GEOMETRY_SIZE).contains(&size) {
            return Err(invalid(format!("geometry size {size}")));
        }
        if sealed_digest(&raw[..size], 8)[..] != raw[8..40] {
            return Err(invalid("bad geometry checksum"));
        }
        let (max_size, slots) = (u32_at(raw, 40)?, u32_at(raw, 44)?);
        if max_size == 0 || max_size > MAX_METADATA_SIZE || !max_size.is_multiple_of(512) {
            return Err(invalid(format!("metadata size {max_size}")));
        }
        if slots == 0 || slots > MAX_SLOTS {
            return Err(invalid(format!("{slots} metadata slots")));
        }
        Ok(Self { max_size, slots })
    }

    fn region_len(self) -> usize {
        HEAD_LEN + 2 * self.slots * self.max_size
    }

    /// Copy `index`: the primaries come first, then the backups.
    fn copy(self, region: &[u8], index: usize) -> Result<&[u8]> {
        slice(region, HEAD_LEN + index * self.max_size, self.max_size)
    }
}

#[derive(Debug, Clone, Copy)]
struct Table {
    /// From the start of the metadata copy.
    at: usize,
    count: usize,
    entry: usize,
}

impl Table {
    fn entries(self) -> impl Iterator<Item = usize> {
        (0..self.count).map(move |index| self.at + index * self.entry)
    }
}

/// The checked metadata of one slot.
#[derive(Debug)]
pub struct SuperMetadata {
    /// Header and tables, without the padding up to the maximum size.
    bytes: Vec<u8>,
    header: usize,
    partitions: Table,
    groups: Table,
    /// Every logical partition and whether it owns data.
    owners: Vec<(String, bool)>,
}

fn entry_name(bytes: &[u8], at: usize) -> Result<String> {
    let raw = slice(bytes, at, NAME_LEN)?;
    let end = raw.iter().position(|b| *b == 0).unwrap_or(NAME_LEN);
    std::str::from_utf8(&raw[..end])
        .map(str::to_owned)
        .map_err(|_| invalid("name is not text"))
}

/// `name` with its slot suffix exchanged, also in front of `-cow`.
fn swapped(name: &str) -> Option<String> {
    let (base, tail) = match name.strip_suffix(COW_SUFFIX) {
        Some(base) => (base, COW_SUFFIX),
        None => (name, ""),
    };
    [("_a", "_b"), ("_b", "_a")]
        .iter()
        .find_map(|(from, to)| Some(format!("{}{to}{tail}", base.strip_suffix(from)?)))
}

impl SuperMetadata {
    fn parse(copy: &[u8]) -> Result<Self> {
        if u32_at(copy, 0)? != HEADER_MAGIC as usize {
            return Err(invalid("bad metadata magic"));
        }
        let major = u16_at(copy, 4)?;
        if major != MAJOR_VERSION {
            return Err(invalid(format!("unsupported version {major}")));
        }
        let header = u32_at(copy, 8)?;
        if header < HEADER_MIN_SIZE {
            return Err(invalid(format!("header size {header}")));
        }
        let raw = slice(copy, 0, header)?;
        if sealed_digest(raw, 12)[..] != raw[12..44] {
            return Err(invalid("bad header checksum"));
        }
        let tables_size = u32_at(copy, 44)?;
        let tables = slice(copy, header, tables_size)?;
        if Sha256::digest(tables)[..] != raw[48..80] {
            return Err(invalid("bad table checksum"));
        }
        let table = |index: usize, min_entry: usize| -> Result<Table> {
            let at = DESCRIPTORS + index * 12;
            let (offset, count, entry) =
                (u32_at(raw, at)?, u32_at(raw, at + 4)?, u32_at(raw, at + 8)?);
            let fits = count
                .checked_mul(entry)
                .and_then(|len| len.checked_add(offset))
                .is_some_and(|end| end <= tables_size);
            if entry < min_entry || !fits {
                return Err(invalid(format!("table {index} does not fit")));
            }
            Ok(Table {
                at: header + offset,
                count,
                entry,
            })
        };
        let partitions = table(0, NAME_LEN + 16)?;
        let extents = table(1, 24)?;
        let groups = table(2, NAME_LEN + 12)?;
        table(3, 64)?;
        let mut owners = Vec::with_capacity(partitions.count);
        for at in partitions.entries() {
            let first = u32_at(copy, at + NAME_LEN + 4)?;
            let count = u32_at(copy, at + NAME_LEN + 8)?;
            if first
                .checked_add(count)
                .is_none_or(|end| end > extents.count)
            {
                return Err(invalid("partition extents lie outside the table"));
            }
            owners.push((entry_name(copy, at)?, count > 0));
        }
        Ok(Self {
            bytes: copy[..header + tables_size].to_vec(),
            header,
            partitions,
            groups,
            owners,
        })
    }

    /// Whether this metadata describes one ROM, installed on `active`.
    pub fn check_backup_ready(&self, active: Slot) -> Result<()> {
        let owns = |slot: Slot| {
            self.owners
                .iter()
                .any(|(name, data)| *data && name.ends_with(slot.suffix()))
        };
        if !owns(active) {
            return Err(SuperError::ActiveSlotEmpty);
        }
        if owns(active.other()) {
            return Err(SuperError::OtherSlotHasData);
        }
        Ok(())
    }

    /// Whether an OTA left copy-on-write partitions. They stay behind after a
    /// finished merge until the next update, so they do not prove a pending one.
    pub fn has_cow(&self) -> bool {
        self.owners
            .iter()
            .any(|(name, _)| name.ends_with(COW_SUFFIX))
    }

    /// Exchange the slot suffix of every partition and group, and reseal.
    fn swap_slots(&mut self) -> Result<()> {
        for at in self.partitions.entries().chain(self.groups.entries()) {
            if let Some(name) = swapped(&entry_name(&self.bytes, at)?) {
                // Same length: only the suffix letter differs.
                self.bytes[at..at + name.len()].copy_from_slice(name.as_bytes());
            }
        }
        let tables = Sha256::digest(&self.bytes[self.header..]);
        self.bytes[48..80].copy_from_slice(&tables);
        let header = sealed_digest(&self.bytes[..self.header], 12);
        self.bytes[12..44].copy_from_slice(&header);
        Ok(())
    }
}

/// Length of the metadata region at the start of `super`, both geometries and
/// every copy included. `head` holds at least the first [`HEAD_LEN`] bytes.
pub fn region_len(head: &[u8]) -> Result<u64> {
    slice(head, 0, HEAD_LEN)?;
    Geometry::read(head).map(|geometry| geometry.region_len() as u64)
}

/// Metadata of slot `active`, from its backup copy when the primary is damaged.
pub fn parse_active(region: &[u8], active: Slot) -> Result<SuperMetadata> {
    let geometry = Geometry::read(region)?;
    if region.len() < geometry.region_len() {
        return Err(invalid("region is too short"));
    }
    let index = active.index();
    if index >= geometry.slots {
        return Err(invalid(format!("no metadata for slot{}", active.suffix())));
    }
    SuperMetadata::parse(geometry.copy(region, index)?).or_else(|primary| {
        SuperMetadata::parse(geometry.copy(region, geometry.slots + index)?).map_err(|_| primary)
    })
}

/// `region` with the ROM on slot B presented as slot A in every metadata copy.
pub fn region_as_slot_a(region: &[u8]) -> Result<Vec<u8>> {
    let geometry = Geometry::read(region)?;
    let mut metadata = parse_active(region, Slot::B)?;
    metadata.check_backup_ready(Slot::B)?;
    metadata.swap_slots()?;
    metadata.bytes.resize(geometry.max_size, 0);
    let mut out = region.to_vec();
    for copy in out[HEAD_LEN..geometry.region_len()].chunks_exact_mut(geometry.max_size) {
        copy.copy_from_slice(&metadata.bytes);
    }
    parse_active(&out, Slot::A)?.check_backup_ready(Slot::A)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = 65536;
    const SLOTS: usize = 3;

    fn put32(buf: &mut [u8], at: usize, value: u32) {
        buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn name(value: &str) -> [u8; NAME_LEN] {
        let mut out = [0; NAME_LEN];
        out[..value.len()].copy_from_slice(value.as_bytes());
        out
    }

    /// Metadata copy with one extent of `(name, sectors, target)` per entry;
    /// zero sectors means a partition without extents.
    fn metadata(parts: &[(&str, u64, u64)]) -> Vec<u8> {
        let (mut p, mut e, mut g, mut b) = (vec![], vec![], vec![], vec![]);
        let mut extents = 0u32;
        for (label, sectors, target) in parts {
            p.extend(name(label));
            for field in [1, extents, u32::from(*sectors > 0), 1] {
                p.extend(field.to_le_bytes());
            }
            if *sectors > 0 {
                extents += 1;
                e.extend(sectors.to_le_bytes());
                e.extend(0u32.to_le_bytes());
                e.extend(target.to_le_bytes());
                e.extend(0u32.to_le_bytes());
            }
        }
        for group in [
            "default",
            "qti_dynamic_partitions_a",
            "qti_dynamic_partitions_b",
        ] {
            g.extend(name(group));
            g.extend(0u32.to_le_bytes());
            g.extend(0u64.to_le_bytes());
        }
        b.extend(2048u64.to_le_bytes());
        b.extend([0; 16]);
        b.extend(name("super"));
        b.extend(0u32.to_le_bytes());
        let mut header = vec![0; 256];
        put32(&mut header, 0, HEADER_MAGIC);
        header[4] = 10;
        header[6] = 2;
        put32(&mut header, 8, 256);
        let mut tables: Vec<u8> = Vec::new();
        for (index, (table, size)) in [(p, 52), (e, 24), (g, 48), (b, 64)].iter().enumerate() {
            let at = DESCRIPTORS + index * 12;
            put32(&mut header, at, tables.len() as u32);
            put32(&mut header, at + 4, (table.len() / size) as u32);
            put32(&mut header, at + 8, *size as u32);
            tables.extend(table);
        }
        put32(&mut header, 44, tables.len() as u32);
        header.extend(tables);
        reseal(&mut header);
        header.resize(MAX, 0);
        header
    }

    /// Recompute both checksums after a test edits a copy.
    fn reseal(copy: &mut [u8]) {
        let size = u32::from_le_bytes(copy[44..48].try_into().unwrap()) as usize;
        if let Some(tables) = copy.get(256..256 + size) {
            let digest = Sha256::digest(tables);
            copy[48..80].copy_from_slice(&digest);
        }
        copy[12..44].fill(0);
        let digest = Sha256::digest(&copy[..256]);
        copy[12..44].copy_from_slice(&digest);
    }

    fn region(copies: [Vec<u8>; SLOTS]) -> Vec<u8> {
        let mut out = vec![0; HEAD_LEN];
        for at in GEOMETRY_OFFSETS {
            let geometry = &mut out[at..at + GEOMETRY_SIZE];
            put32(geometry, 0, GEOMETRY_MAGIC);
            put32(geometry, 4, 52);
            put32(geometry, 40, MAX as u32);
            put32(geometry, 44, SLOTS as u32);
            put32(geometry, 48, 4096);
            let digest = Sha256::digest(&geometry[..52]);
            geometry[8..40].copy_from_slice(&digest);
        }
        for _ in 0..2 {
            for copy in &copies {
                out.extend(copy);
            }
        }
        out
    }

    fn after_ota() -> Vec<u8> {
        region([
            metadata(&[("system_a", 100, 2048), ("system_b", 0, 0)]),
            metadata(&[
                ("system_b", 200, 4096),
                ("vendor_b", 50, 8192),
                ("system_a", 0, 0),
                ("system_b-cow", 30, 9000),
            ]),
            metadata(&[("system_a", 100, 2048), ("system_b", 0, 0)]),
        ])
    }

    fn copy(region: &[u8], index: usize) -> &[u8] {
        &region[HEAD_LEN + index * MAX..HEAD_LEN + (index + 1) * MAX]
    }

    fn copy_mut(region: &mut [u8], index: usize) -> &mut [u8] {
        &mut region[HEAD_LEN + index * MAX..HEAD_LEN + (index + 1) * MAX]
    }

    fn invalid<T: std::fmt::Debug>(result: Result<T>) {
        assert!(matches!(result, Err(SuperError::Invalid(_))), "{result:?}");
    }

    #[test]
    fn region_covers_every_copy() {
        let region = after_ota();
        assert_eq!(region_len(&region[..HEAD_LEN]), Ok(region.len() as u64));
        invalid(region_len(&region[..HEAD_LEN - 1]));
        // The second geometry stands in for a damaged first one.
        let mut damaged = region.clone();
        damaged[4096] ^= 1;
        assert_eq!(region_len(&damaged), Ok(region.len() as u64));
        damaged[8192] ^= 1;
        invalid(region_len(&damaged));
    }

    #[test]
    fn slot_b_metadata_replaces_every_copy() {
        let source = after_ota();
        let out = region_as_slot_a(&source).unwrap();
        assert_eq!(out.len(), source.len());
        assert_eq!(out[..HEAD_LEN], source[..HEAD_LEN]);
        // Exactly slot B's own metadata with the names swapped, resealed.
        let mut want = copy(&source, 1).to_vec();
        for (index, label) in ["system_a", "vendor_a", "system_b", "system_a-cow"]
            .iter()
            .enumerate()
        {
            want[256 + index * 52..][..NAME_LEN].copy_from_slice(&name(label));
        }
        let groups = 256 + 4 * 52 + 3 * 24;
        want[groups + 48..][..NAME_LEN].copy_from_slice(&name("qti_dynamic_partitions_b"));
        want[groups + 96..][..NAME_LEN].copy_from_slice(&name("qti_dynamic_partitions_a"));
        reseal(&mut want);
        for index in 0..2 * SLOTS {
            assert!(copy(&out, index) == want, "copy {index}");
        }
        for slot in [Slot::A, Slot::B] {
            let parsed = parse_active(&out, slot).unwrap();
            assert_eq!(parsed.check_backup_ready(Slot::A), Ok(()));
        }
    }

    #[test]
    fn only_a_populated_running_slot_is_ready() {
        let source = after_ota();
        let slot_a = parse_active(&source, Slot::A).unwrap();
        assert_eq!(slot_a.check_backup_ready(Slot::A), Ok(()));
        assert_eq!(
            slot_a.check_backup_ready(Slot::B),
            Err(SuperError::ActiveSlotEmpty)
        );
        let both = metadata(&[("system_a", 1, 0), ("system_b", 1, 9)]);
        let both = region([both.clone(), both.clone(), both]);
        assert_eq!(
            parse_active(&both, Slot::B)
                .unwrap()
                .check_backup_ready(Slot::B),
            Err(SuperError::OtherSlotHasData)
        );
        assert_eq!(
            region_as_slot_a(&both).unwrap_err(),
            SuperError::OtherSlotHasData
        );
    }

    #[test]
    fn leftover_cow_partitions_are_reported_but_not_refused() {
        let source = after_ota();
        let slot_b = parse_active(&source, Slot::B).unwrap();
        assert!(slot_b.has_cow());
        assert_eq!(slot_b.check_backup_ready(Slot::B), Ok(()));
        assert!(!parse_active(&source, Slot::A).unwrap().has_cow());
    }

    #[test]
    fn a_damaged_copy_falls_back_to_its_backup() {
        let mut source = after_ota();
        copy_mut(&mut source, 1)[300] ^= 1;
        assert!(parse_active(&source, Slot::B).unwrap().has_cow());
        let repaired = region_as_slot_a(&source).unwrap();
        assert!(repaired == region_as_slot_a(&after_ota()).unwrap());
        copy_mut(&mut source, SLOTS + 1)[300] ^= 1;
        invalid(parse_active(&source, Slot::B));
        assert!(parse_active(&source, Slot::A).is_ok());
    }

    #[test]
    fn implausible_geometry_and_tables_are_refused() {
        let source = after_ota();
        invalid(parse_active(&source[..source.len() - 1], Slot::A));
        // (offset in the geometry, value)
        for (at, value) in [
            (40, 0),
            (40, 2 * 1024 * 1024),
            (40, 1000),
            (44, 0),
            (44, 9),
            (4, 8),
            (4, 9000),
        ] {
            let mut bad = source.clone();
            for base in GEOMETRY_OFFSETS {
                let geometry = &mut bad[base..base + GEOMETRY_SIZE];
                put32(geometry, at, value);
                geometry[8..40].fill(0);
                let digest = Sha256::digest(&geometry[..52]);
                geometry[8..40].copy_from_slice(&digest);
            }
            invalid(region_len(&bad));
        }
        // (offset in the header, value): sizes, counts, offsets, extent index.
        for (at, value) in [
            (4, 11),
            (8, 64),
            (8, u32::MAX),
            (44, MAX as u32),
            (44, u32::MAX),
            (80, u32::MAX),
            (84, u32::MAX),
            (88, 8),
            (92, 100_000),
            (256 + 40, 77),
        ] {
            let mut bad = source.clone();
            for index in [0, SLOTS] {
                let copy = copy_mut(&mut bad, index);
                put32(copy, at, value);
                reseal(copy);
            }
            invalid(parse_active(&bad, Slot::A));
        }
    }

    #[test]
    #[ignore = "requires LTBOX_SUPER_HEAD=<stock super_1.img>"]
    fn stock_super_is_ready_on_slot_a() {
        use std::io::Read;
        let path = std::env::var_os("LTBOX_SUPER_HEAD").unwrap();
        let mut head = Vec::new();
        let file = std::fs::File::open(path).unwrap();
        file.take(16 << 20).read_to_end(&mut head).unwrap();
        // The first split file ends after the primary copies.
        let len = region_len(&head).unwrap() as usize;
        head.resize(len, 0);
        let parsed = parse_active(&head, Slot::A).unwrap();
        assert_eq!(parsed.check_backup_ready(Slot::A), Ok(()));
        assert!(!parsed.has_cow());
    }
}
