//! Reads for a firmware backup. Nothing here writes to the device.

use super::{
    EdlError, EdlSession, GptPartitionInfo, Result, atomic_dump, begin_partition_progress,
    padded_transfer_bytes, update_flash_progress,
};
use ltbox_core::live_tr;
use qdl::types::QdlChan;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

/// Largest read kept in memory.
const MAX_READ_BYTES: usize = 16 * 1024 * 1024;

/// How `qdl` words a read the programmer answered with a NAK.
const READ_REFUSED: &str = "Read request was NAKed";

/// Add to the total the operation's progress is measured against.
pub fn register_backup_bytes(bytes: u64) {
    super::register_flash_bytes(bytes);
}

impl EdlSession {
    pub fn storage_sector_size(&self) -> usize {
        self.dev.fh_config().storage_sector_size
    }

    /// Read exactly `count` sectors.
    ///
    /// A USB read can garble its final sector, so up to two more are requested
    /// and dropped. Only a read that ends with the LUN has nothing to spare.
    pub fn read_sectors(&mut self, lun: u8, start: u64, count: usize) -> Result<Vec<u8>> {
        let sector_size = self.storage_sector_size();
        let wanted = count
            .checked_mul(sector_size)
            .filter(|bytes| (1..=MAX_READ_BYTES).contains(bytes))
            .ok_or_else(|| EdlError::Session(format!("Cannot read {count} sectors at once")))?;
        let total = self.lun_sector_count(lun)?;
        let spare = start
            .checked_add(count as u64)
            .and_then(|end| total.checked_sub(end))
            .ok_or_else(|| {
                EdlError::Session(format!(
                    "Sectors {start}+{count} are outside LUN {lun} ({total} sectors)"
                ))
            })?;
        let margin = spare.min(Self::GPT_READ_TAIL_MARGIN as u64) as usize;
        let mut data = Vec::with_capacity(wanted + margin * sector_size);
        qdl::firehose_read_storage(&mut self.dev, &mut data, count + margin, 0, lun, start)
            .map_err(|e| EdlError::Session(format!("LUN {lun} read failed: {e}")))?;
        if data.len() < wanted {
            return Err(EdlError::Session(format!("LUN {lun} read ended early")));
        }
        data.truncate(wanted);
        Ok(data)
    }

    /// Sectors `0..first_usable_lba` of `lun`.
    pub fn read_primary_gpt(&mut self, lun: u8) -> Result<Vec<u8>> {
        let mut sector = self.probe_lun_header_sector(lun)?;
        let header = gpt_header(lun, &mut sector)?;
        let sectors = Self::gpt_read_sectors(header.first_usable_lba)?;
        self.read_sectors(lun, 0, sectors)
    }

    /// Dump `part` to `output`, which appears only once it is complete.
    ///
    /// The last sector is read a second time with a margin: it holds the AVB
    /// footer of many images, and is the one a USB read can garble.
    pub fn backup_partition(&mut self, part: &GptPartitionInfo, output: &Path) -> Result<()> {
        let sectors = usize::try_from(part.num_sectors)
            .map_err(|_| EdlError::Session("Partition sector count exceeds usize".into()))?;
        let bytes = padded_transfer_bytes(sectors, self.storage_sector_size())?;
        live_tr!(
            "EDL",
            "log_edl_read_image",
            part = part.name,
            path = output.display(),
            lun = part.lun
        );
        begin_partition_progress(&part.name, bytes, false);
        atomic_dump::write_dump(output, bytes, |file| {
            let mut counted = CountedWriter {
                file,
                label: &part.name,
                done: 0,
                total: bytes,
                last_percent: None,
            };
            qdl::firehose_read_storage(
                &mut self.dev,
                &mut counted,
                sectors,
                0,
                part.lun,
                part.start_sector,
            )
            .map_err(|e| EdlError::Session(format!("Partition read failed: {e}")))?;
            let last = sectors as u64 - 1;
            let tail = self.read_sectors(part.lun, part.start_sector + last, 1)?;
            file.seek(SeekFrom::Start(bytes - tail.len() as u64))?;
            file.write_all(&tail)?;
            Ok(())
        })?;
        live_tr!("EDL", "log_edl_dumped", part = part.name);
        Ok(())
    }

    /// The LUNs of this tablet, all of which have a GPT.
    ///
    /// Only a LUN the programmer refuses to read is absent. One that answers
    /// without a GPT is an error, or the backup would silently lack it.
    pub fn backup_luns(&mut self) -> Result<Vec<u8>> {
        let mut luns = Vec::new();
        for lun in 0..=5 {
            let mut sector = std::io::Cursor::new(Vec::new());
            match qdl::firehose_read_storage(&mut self.dev, &mut sector, 1, 0, lun, 1) {
                Ok(()) => {
                    sector.set_position(0);
                    gpt_header(lun, &mut sector)?;
                    luns.push(lun);
                }
                Err(e) if e.to_string() == READ_REFUSED => {}
                Err(e) => {
                    return Err(EdlError::Session(format!("LUN {lun} read failed: {e}")));
                }
            }
        }
        Ok(luns)
    }

    fn lun_sector_count(&mut self, lun: u8) -> Result<u64> {
        if let Some(Some(total)) = self.lun_sectors.get(&lun) {
            return Ok(*total);
        }
        let total = self.physical_lun_sector_count(lun)?;
        self.lun_sectors.insert(lun, Some(total));
        Ok(total)
    }
}

fn gpt_header(lun: u8, sector: &mut std::io::Cursor<Vec<u8>>) -> Result<gptman::GPTHeader> {
    gptman::GPTHeader::read_from(sector)
        .map_err(|e| EdlError::Session(format!("LUN {lun} has no valid GPT: {e}")))
}

/// Publishes progress as a dump is written.
struct CountedWriter<'a> {
    file: &'a mut std::fs::File,
    label: &'a str,
    done: u64,
    total: u64,
    last_percent: Option<u8>,
}

impl Write for CountedWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.done += written as u64;
        update_flash_progress(&mut self.last_percent, self.label, self.done, self.total);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware_backup::gpt;
    use qdl::types::{FirehoseConfiguration, QdlBackend, QdlDevice, QdlReadWrite};
    use std::collections::BTreeMap;
    use std::io::{self, BufRead, Cursor, Read};
    use std::sync::{Arc, Mutex};

    const SECTOR: usize = 512;
    const ACK: &[u8] = b"<data><response value=\"ACK\" /></data>";
    const NAK: &[u8] = b"<data><response value=\"NAK\" /></data>";

    type Commands = Arc<Mutex<Vec<(String, u64, usize)>>>;

    /// A programmer that only knows how to read, and spoils the second half of
    /// the last sector of every read, as a USB transfer sometimes does.
    struct Device {
        now: std::time::Instant,
        luns: BTreeMap<u8, Vec<u8>>,
        responses: Cursor<Vec<u8>>,
        commands: Commands,
        /// The cable comes out during a read longer than this many sectors.
        cut_above: Option<usize>,
    }

    impl Read for Device {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.responses.read(buf)
        }
    }

    impl BufRead for Device {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            let bytes = self.responses.fill_buf()?;
            if bytes.is_empty() {
                self.now += std::time::Duration::from_secs(10);
                return Err(io::ErrorKind::TimedOut.into());
            }
            Ok(bytes)
        }

        fn consume(&mut self, amount: usize) {
            self.responses.consume(amount);
        }
    }

    impl Write for Device {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let document = roxmltree::Document::parse(std::str::from_utf8(bytes).unwrap()).unwrap();
            let command = document.root_element().first_element_child().unwrap();
            let number = |name| {
                command
                    .attribute(name)
                    .map_or(0, |value| value.parse::<u64>().unwrap())
            };
            let start = number("start_sector");
            let count = number("num_partition_sectors") as usize;
            let name = command.tag_name().name().to_owned();
            self.commands
                .lock()
                .unwrap()
                .push((name.clone(), start, count));
            let mut response = ACK.to_vec();
            if name == "read" {
                let lun = number("physical_partition_number") as u8;
                match self.luns.get(&lun) {
                    None => response = NAK.to_vec(),
                    Some(disk) => {
                        let start = start as usize * SECTOR;
                        let mut data = disk[start..start + count * SECTOR].to_vec();
                        let spoiled = data.len() - SECTOR / 2;
                        data[spoiled..].fill(0xee);
                        if self.cut_above.is_some_and(|limit| count > limit) {
                            data.truncate(data.len() / 2);
                            response.extend(data);
                        } else {
                            response.extend(data);
                            response.extend(ACK);
                        }
                    }
                }
            }
            self.responses = Cursor::new(response);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl QdlReadWrite for Device {
        fn transport_now(&self) -> std::time::Instant {
            self.now
        }
    }

    /// LUN 0 has a partition `boot_b` in sectors 64..68; every sector from 64
    /// on is filled with its own number.
    fn lun() -> Vec<u8> {
        let mut disk = gpt::tests::disk(SECTOR, &[("boot_b", gpt::tests::REAL, 0)]);
        for (index, sector) in disk.chunks_mut(SECTOR).enumerate().skip(64).take(100) {
            sector.fill(index as u8);
        }
        disk
    }

    fn session(luns: BTreeMap<u8, Vec<u8>>, cut_above: Option<usize>) -> (EdlSession, Commands) {
        let commands = Commands::default();
        let device = Device {
            now: std::time::Instant::now(),
            luns,
            responses: Cursor::default(),
            commands: Arc::clone(&commands),
            cut_above,
        };
        let session = EdlSession {
            dev: QdlDevice {
                rw: Box::new(device),
                fh_cfg: FirehoseConfiguration {
                    storage_sector_size: SECTOR,
                    backend: QdlBackend::Serial,
                    ..FirehoseConfiguration::default()
                },
                reset_on_drop: false,
            },
            lun_sectors: BTreeMap::new(),
            exited: false,
        };
        (session, commands)
    }

    fn boot(num_sectors: u64) -> GptPartitionInfo {
        GptPartitionInfo {
            lun: 0,
            name: "boot_b".into(),
            start_sector: 64,
            num_sectors,
            size_bytes: num_sectors * SECTOR as u64,
        }
    }

    #[test]
    fn garbled_last_sector_is_repaired() {
        let disk = lun();
        let (mut session, _) = session([(0, disk.clone())].into(), None);
        let read = session.read_sectors(0, 64, 4).unwrap();
        assert!(read == disk[64 * SECTOR..68 * SECTOR]);
        let table = session.read_primary_gpt(0).unwrap();
        assert!(table == gpt::tests::primary(&disk, SECTOR));

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("boot.img");
        for sectors in [1, 4] {
            session.backup_partition(&boot(sectors), &out).unwrap();
            let want = &disk[64 * SECTOR..(64 + sectors as usize) * SECTOR];
            assert!(std::fs::read(&out).unwrap() == want);
        }
    }

    #[test]
    fn reads_stay_inside_the_lun() {
        let (mut session, commands) = session([(0, lun())].into(), None);
        for start in [252, 253, 254] {
            assert_eq!(session.read_sectors(0, start, 2).unwrap().len(), 2 * SECTOR);
        }
        let reads: Vec<_> = commands
            .lock()
            .unwrap()
            .iter()
            .map(|c| (c.1, c.2))
            .collect();
        assert_eq!(reads, [(1, 1), (252, 4), (253, 3), (254, 2)]);
        assert!(session.read_sectors(0, 255, 2).is_err());
        assert!(session.read_sectors(0, u64::MAX, 2).is_err());
        assert!(session.read_sectors(0, 0, 0).is_err());
        assert!(
            session
                .read_sectors(0, 0, MAX_READ_BYTES / SECTOR + 1)
                .is_err()
        );
        assert_eq!(commands.lock().unwrap().len(), 4);
    }

    #[test]
    fn backup_issues_only_read_commands() {
        let (mut session, commands) = session([(0, lun()), (4, lun())].into(), None);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(session.backup_luns().unwrap(), [0, 4]);
        session.read_primary_gpt(4).unwrap();
        session
            .backup_partition(&boot(4), &dir.path().join("boot.img"))
            .unwrap();
        assert!(commands.lock().unwrap().iter().all(|c| c.0 == "read"));
    }

    #[test]
    fn disconnect_leaves_no_output_file() {
        let (mut session, _) = session([(0, lun())].into(), Some(3));
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("boot.img");
        assert!(session.backup_partition(&boot(4), &out).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn invalid_gpt_is_not_a_missing_lun() {
        let (mut blank, _) = session([(0, lun()), (1, vec![0; SECTOR * 256])].into(), None);
        let error = blank.backup_luns().unwrap_err().to_string();
        assert!(error.contains("LUN 1"), "{error}");
        // A dead cable is not a missing LUN either.
        let (mut dead, _) = session([(0, lun())].into(), Some(0));
        assert!(dead.backup_luns().is_err());
    }
}
