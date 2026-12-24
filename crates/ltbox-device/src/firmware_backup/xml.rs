//! Rawprogram XML for a backup.

use super::{XmlEntry, gpt::GptImages};

pub fn main_gpt_file(lun: u8) -> String {
    format!("gpt_main{lun}.bin")
}

pub fn backup_gpt_file(lun: u8) -> String {
    format!("gpt_backup{lun}.bin")
}

/// Name both flash modes pick up. LUN 0 has no persist variant beside it, so
/// they fall back to the plain name.
pub fn rawprogram_file(lun: u8) -> String {
    format!("rawprogram{lun}.xml")
}

/// The XML for `lun`, made of its entries in `entries` and both GPTs.
pub fn rawprogram(lun: u8, sector_size: usize, entries: &[XmlEntry], gpt: &GptImages) -> String {
    let mut xml = String::from("<?xml version=\"1.0\" ?>\n<data>\n");
    let mut program = |label: &str, file: &str, start: &str, sectors: u64| {
        xml.push_str(&format!(
            "  <program SECTOR_SIZE_IN_BYTES=\"{sector_size}\" file_sector_offset=\"0\" \
             filename=\"{}\" label=\"{}\" num_partition_sectors=\"{sectors}\" \
             physical_partition_number=\"{lun}\" sparse=\"false\" start_sector=\"{start}\" />\n",
            escape(file),
            escape(label),
        ));
    };
    for entry in entries.iter().filter(|entry| entry.lun == lun) {
        program(
            &entry.label,
            entry.file.as_deref().unwrap_or_default(),
            &entry.start_sector.to_string(),
            entry.num_sectors,
        );
    }
    let main_sectors = (gpt.main.len() / sector_size) as u64;
    program("PrimaryGPT", &main_gpt_file(lun), "0", main_sectors);
    let from_end = gpt.backup_from_end;
    program(
        "BackupGPT",
        &backup_gpt_file(lun),
        &format!("NUM_DISK_SECTORS-{from_end}."),
        from_end,
    );
    xml.push_str("</data>\n");
    xml
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace("\"", "&quot;")
}

#[cfg(test)]
mod tests {
    use super::super::{ActiveSlot, Efisp, build_plan, gpt, tests::tb323};
    use super::*;

    fn images() -> GptImages {
        let disk = gpt::tests::disk(4096, &[("boot_a", gpt::tests::REAL, 0)]);
        gpt::build(gpt::tests::primary(&disk, 4096), 4096, ActiveSlot::A).unwrap()
    }

    #[test]
    fn entries_carry_geometry_and_escaped_names() {
        let entry = |label: &str, lun, file: Option<&str>| XmlEntry {
            label: label.into(),
            lun,
            start_sector: 10,
            num_sectors: 20,
            file: file.map(str::to_owned),
        };
        let gpt = images();
        let text = rawprogram(
            4,
            4096,
            &[
                entry("boot_a", 4, Some("boot.img")),
                entry("a\"<&b", 4, None),
                entry("super", 0, Some("super.img")),
            ],
            &gpt,
        );
        let doc = roxmltree::Document::parse(&text).unwrap();
        let rows: Vec<Vec<&str>> = doc
            .descendants()
            .filter(|n| n.has_tag_name("program"))
            .map(|n| {
                assert_eq!(n.attribute("SECTOR_SIZE_IN_BYTES"), Some("4096"));
                assert_eq!(n.attribute("file_sector_offset"), Some("0"));
                assert_eq!(n.attribute("sparse"), Some("false"));
                assert_eq!(n.attribute("physical_partition_number"), Some("4"));
                ["label", "filename", "start_sector", "num_partition_sectors"]
                    .map(|a| n.attribute(a).unwrap())
                    .to_vec()
            })
            .collect();
        let main = (gpt.main.len() / 4096).to_string();
        let n = gpt.backup_from_end.to_string();
        let from_end = format!("NUM_DISK_SECTORS-{n}.");
        assert_eq!(
            rows,
            [
                vec!["boot_a", "boot.img", "10", "20"],
                vec!["a\"<&b", "", "10", "20"],
                vec!["PrimaryGPT", "gpt_main4.bin", "0", &main],
                vec!["BackupGPT", "gpt_backup4.bin", &from_end, &n],
            ]
        );
    }

    #[test]
    fn generated_folder_is_selected_for_flash() {
        let dir = tempfile::tempdir().unwrap();
        let plan = build_plan(&tb323(), ActiveSlot::B, Efisp::Firmware).unwrap();
        for lun in [0, 1, 2, 4, 5] {
            let text = rawprogram(lun, 4096, &plan.entries, &images());
            std::fs::write(dir.path().join(rawprogram_file(lun)), text).unwrap();
        }
        let (raw, patches) =
            crate::edl::collect_firmware_sources_for_flash(dir.path(), false).unwrap();
        let names: Vec<_> = raw
            .iter()
            .map(|xml| xml.path().file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, [0, 1, 2, 4, 5].map(rawprogram_file));
        assert!(patches.is_empty());
    }
}
