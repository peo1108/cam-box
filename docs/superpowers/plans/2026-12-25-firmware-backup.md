# Firmware Backup Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Back up the running ROM into a firmware folder that Flash Firmware and Simple Flash accept unchanged.

**Architecture:** Pure planning, XML and GPT code lives in `ltbox-device::firmware_backup`; `super` metadata editing lives in `ltbox-patch`. A read-only `EdlSession` extension reads the device. The GUI adds a Flash | Backup switch and a four-step wizard driving one scan worker and one backup worker.

**Tech Stack:** Rust 1.100.1 (MSVC), iced 0.14, `gptman`, `crc32fast`, `sha2`, `roxmltree`.

**Spec:** `docs/superpowers/specs/2026-12-25-firmware-backup-design.md`

## Global Constraints

- In Git Bash first: `export RUSTUP_TOOLCHAIN=1.100.1-x86_64-pc-windows-msvc`.
- Work on branch `feat/firmware-backup`. Never push, tag or merge without being asked.
- The working tree already holds unrelated uncommitted changes. Never stash, revert or commit them; commit by explicit path. Tasks 5 and 6 edit files that are already modified, so they start only after the user has committed those changes or said how to handle them.
- Backup sends no program, erase, patch or set-bootable command.
- `workers/flash/*`, `edl/rawprogram.rs` and `edl/firmware_xml.rs` are not changed.
- Images always target `_a`. `device-private/` files are never referenced by any XML.
- Every UI string exists in all 7 `lang/*.json`, keys sorted, and passes `locale_guards`.
- Each task ends with `cargo fmt --all -- --check`, the named tests, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and a commit ending with `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>`.

## Review Focus

- After an OTA to B, metadata slot 0 of `super` is stale and still names `_a`: the backup must use slot 1's copy everywhere (Task 1).
- A tablet swapped between Check and Start: refuse before reading images (Task 6).
- The last sector of a USB read arriving garbled: the AVB footer of `boot.img` must still be right (Task 4).
- A rooted or custom-key ROM: the backup succeeds, and says when only Simple Flash will accept it (Task 6).
- Cable pulled during `super`: the folder stays `.incomplete`, holds no rawprogram XML, and neither flash mode accepts it (Task 6).

## File Map

| File | Responsibility |
|---|---|
| `crates/ltbox-patch/src/super_metadata.rs` | Parse, check and re-slot `super` metadata |
| `crates/ltbox-device/src/firmware_backup/mod.rs` | Partition classes, `BackupPlan`, `misc` merge status |
| `crates/ltbox-device/src/firmware_backup/gpt.rs` | Primary/backup GPT images, slot A normalisation |
| `crates/ltbox-device/src/firmware_backup/xml.rs` | `rawprogram<LUN>.xml` text |
| `crates/ltbox-device/src/edl/backup_read.rs` | Raw sector reads, partition dump with progress and tail check |
| `crates/ltbox-gui/src/{model/wizard,update,view,workers}/firmware_backup.rs` | Wizard and workers |

---

### Task 1: Re-slot `super` metadata

**Files:** Create `crates/ltbox-patch/src/super_metadata.rs`; modify `crates/ltbox-patch/src/lib.rs`

**Interfaces (produces):**
```rust
pub enum Slot { A, B }
pub struct SuperMetadata { pub slot_count: u32, pub metadata_max_size: u32, /* private tables */ }
/// Bytes to read from the start of `super` to cover both geometries and every metadata copy.
pub fn region_len(head: &[u8]) -> Result<u64, SuperError>; // head = first 12288 bytes
pub fn parse_active(region: &[u8], active: Slot) -> Result<SuperMetadata, SuperError>;
impl SuperMetadata {
    /// Err(PendingOta) for a `*-cow` partition or nonempty `cow` group;
    /// Err(OtherSlotHasData) when the inactive suffix owns extents;
    /// Err(ActiveSlotEmpty) when the active suffix owns none.
    pub fn check_backup_ready(&self, active: Slot) -> Result<(), SuperError>;
}
/// Region with slot B's metadata renamed to `_a` and written to every copy.
pub fn region_as_slot_a(region: &[u8]) -> Result<Vec<u8>, SuperError>;
```

**Format (liblp 10.x, little-endian):** geometry at 4096 and 8192, magic `0x616c4467`; `struct_size` +4, SHA-256 +8 (computed with those 32 bytes zeroed), `metadata_max_size` +40, `metadata_slot_count` +44. Primary copy `n` at `12288 + n * max`; backup copies follow at `12288 + (slots + n) * max`. Header magic `0x414c5030`: `header_size` +8, header SHA-256 +12, `tables_size` +44, tables SHA-256 +48; table descriptors (`offset, num_entries, entry_size`) at +80 for partitions, extents, groups, block devices. Partition and group names are 36 bytes at entry offset 0. Metadata copy index: A = 0, B = 1.

- [ ] Write tests on a synthetic region (3 slots, `max` 65536; copy 0 stale with data in `system_a`, copy 1 with data in `system_b` and an empty `system_a`):
  - `slot_b_metadata_replaces_every_copy`: after `region_as_slot_a`, all 6 copies are byte-identical, checksums verify, `system_a` has copy 1's extents, `system_b` has none, and group `qti_dynamic_partitions_b` became `_a`.
  - `extents_and_block_devices_are_unchanged`: those two tables equal copy 1's.
  - `cow_partition_is_a_pending_ota`, `both_slots_with_data_is_refused`, `bad_checksum_is_refused`, `truncated_or_oversized_tables_are_refused` (no panic; `max` over 1 MiB, slot count over 8 or a table past `max` is an error).
  - If the active primary copy is corrupt but its backup copy is valid, `parse_active` uses the backup.
- [ ] Run `cargo test -p ltbox-patch super_metadata`; it fails to compile. Implement; it passes.
- [ ] Add an `#[ignore]` test reading `LTBOX_SUPER_HEAD` (a stock `super_1.img`): `parse_active(A)` finds `system_a` with data and `check_backup_ready(A)` is Ok. Run it once with the TB323 2.0.11.043 `super_1.img`.
- [ ] Commit `feat: Read and re-slot super metadata`.

### Task 2: Backup plan

**Files:** Create `crates/ltbox-device/src/firmware_backup/mod.rs`; modify `crates/ltbox-device/src/lib.rs`

**Interfaces (produces):**
```rust
pub enum ActiveSlot { A, B }
pub enum PartitionClass { Rom, Private, Skip }
pub fn classify(label: &str) -> (PartitionClass, bool /* known */);
pub struct ImageRead { pub source: GptPartitionInfo, pub file: String, pub private: bool }
pub struct XmlEntry { pub label: String, pub lun: u8, pub start_sector: u64, pub num_sectors: u64, pub file: Option<String> }
pub struct BackupPlan { pub active: ActiveSlot, pub reads: Vec<ImageRead>, pub entries: Vec<XmlEntry>, pub unknown: Vec<String>, pub total_bytes: u64 }
pub fn build_plan(parts: &[GptPartitionInfo], active: ActiveSlot, efisp_blank: bool) -> Result<BackupPlan, PlanError>;
pub enum MergeStatus { Idle, Pending, Unknown }
pub fn merge_status(misc: &[u8]) -> MergeStatus;
```

**Classes** (case-insensitive; any label ending `_a`/`_b` is `Rom`):
- `Rom`: `super efisp toolsfv logfs storsec vm-persist apdp apdpb lenovocust lenovoraw`
- `Skip`: `userdata metadata misc rawdump pstoredump logdump last_parti ddr align_to_128k_1 align_to_128k_2 xbl_sc_logs xbl_sc_test_mode mdcompress`
- `Private`: `persist devinfo oemowninfo proinfo ssd keystore frp lenovolock modemst1 modemst2 fsg fsc fs_bkup cdt secdata uefivarstore connsec tzsc spunvm dpm qmcs`
- Anything else: `Private`, `known = false`.

**Rules:** Every partition gets one `XmlEntry` at its own geometry. Only `Rom` entries that are `_a` or unslotted carry a file; a blank `efisp` does not. The read source for `X_a` is the active slot's `X`. Files are `<base>.img` in lower case, `abl` is `abl.elf`; a base used by more than one LUN becomes `<base>_lun<N>.img`. Names pass `safe_path::safe_join`.

`merge_status`: the message is at `misc` offset 32768: version u8, magic u32 LE `0x56740AB0`, status u8. Status 0 or 4 is `Idle`, 2 or 3 is `Pending`; other values, wrong magic or short input are `Unknown`.

- [ ] Write tests with a TB323-shaped table (LUN 0, 1, 2, 4, 5) and a TB322-shaped one:
  - `slot_b_reads_b_and_targets_a`: `boot_a` entry has `boot.img`, its read source is `boot_b`; `xbl_a` (LUN 1) reads `xbl_b` (LUN 2); every `_b` entry has no file.
  - `private_images_are_never_in_an_entry`; `userdata_keeps_a_placeholder` with exact start and size.
  - `flash_facing_names`: `boot.img vendor_boot.img init_boot.img vbmeta.img vbmeta_system.img abl.elf super.img` all present.
  - `unknown_partition_is_private_and_reported`; `blank_efisp_is_a_placeholder`.
  - `mismatched_pair_size_is_refused` and `missing_a_partner_is_refused`, both for active B.
  - `merge_status_reads_the_misc_message` for all statuses above.
- [ ] Run `cargo test -p ltbox-device firmware_backup`; it fails to compile. Implement; it passes. Commit `feat: Plan a firmware backup from the device GPT`.

### Task 3: GPT images and rawprogram XML

**Files:** Create `firmware_backup/gpt.rs`, `firmware_backup/xml.rs`; modify `crates/ltbox-device/Cargo.toml` and `Cargo.lock` (`crc32fast = "1"`)

**Interfaces:**
- Consumes: `XmlEntry`, `ActiveSlot`.
- Produces:
```rust
pub struct GptImages { pub main: Vec<u8>, pub backup: Vec<u8>, pub backup_from_end: u64 /* sectors */ }
/// `primary` = sectors 0..first_usable_lba. CRCs are verified before use.
pub fn build(primary: &[u8], sector_size: usize, active: ActiveSlot) -> Result<GptImages, GptError>;
pub fn rawprogram(lun: u8, sector_size: usize, entries: &[XmlEntry], gpt: &GptImages) -> String;
```

**GPT rules:** Active A: `main` equals the input. Active B, for `X_a`/`X_b` pairs inside this LUN only: if `X_a` has the inactive type GUID `77036cd4-03d5-42bb-8ed1-37e5a88baa34` and `X_b` does not, swap the two type GUIDs; clear attribute bits 48..=55 on both. Unique GUIDs, names and bit 60 stay. Labels without a partner in the LUN (`xbl_a`, `xbl_b`) are untouched. `backup` is always built from `main`: entry array, then header with `my_lba`, `alternate_lba` and the entry-array LBA adjusted, both CRCs recomputed.

**XML rules:** `<data>` with one `<program>` per entry carrying `SECTOR_SIZE_IN_BYTES file_sector_offset="0" filename label num_partition_sectors physical_partition_number sparse="false" start_sector`; then `PrimaryGPT` (`gpt_main<LUN>.bin`, start 0) and `BackupGPT` (`gpt_backup<LUN>.bin`, `NUM_DISK_SECTORS-<n>.`). Attribute values are XML-escaped.

- [ ] Write tests:
  - `slot_a_primary_is_byte_identical`; `backup_header_and_crc_match_primary` (parsed back with `gptman`).
  - `slot_b_becomes_factory_slot_a`: GUIDs swapped for `boot`, bits 48..=55 zero, bit 60 kept, `xbl_b` alone in its LUN unchanged.
  - `both_real_guids_are_left_alone` (stock `vbmeta_system` has different real GUIDs per slot).
  - `corrupt_primary_crc_is_refused`.
  - `generated_folder_is_selected_for_flash`: write a plan's XMLs and small images to a temp folder; `collect_firmware_sources_for_flash(dir, false)` returns every LUN once and no patches.
- [ ] In `edl/partition_flash_tests.rs`, add `backup_xml_flashes_in_every_mode`, using the existing scripted transport: `KeepData` never touches the `userdata` range, `Wipe` erases it, `Verbatim` programs only entries with files.
- [ ] Run `cargo test -p ltbox-device`; see the new tests fail, implement, see them pass. Commit `feat: Generate GPT images and rawprogram XML for backups`.

### Task 4: Read-only EDL primitives

**Files:** Create `crates/ltbox-device/src/edl/backup_read.rs`; modify `crates/ltbox-device/src/edl.rs` (module line only)

**Interfaces (produces), on `EdlSession`:**
```rust
pub fn storage_sector_size(&self) -> usize;
/// Reads up to 2 extra sectors when the LUN has room, returns exactly `count` sectors.
pub fn read_sectors(&mut self, lun: u8, start: u64, count: usize) -> Result<Vec<u8>>;
pub fn read_primary_gpt(&mut self, lun: u8) -> Result<Vec<u8>>;
/// Atomic dump with progress; the file's last sector comes from a second `read_sectors`.
pub fn backup_partition(&mut self, part: &GptPartitionInfo, output: &Path) -> Result<()>;
/// LUNs whose GPT is readable. A LUN that answers but has no valid GPT is an error; a LUN the device rejects is absent.
pub fn backup_luns(&mut self) -> Result<Vec<u8>>;
```
`read_sectors` refuses more than 16 MiB. Progress uses `begin_partition_progress(label, bytes, false)` and `update_flash_progress`; the caller registers the total through `pub fn register_backup_bytes(bytes: u64)` in this module.

- [ ] Write tests on the scripted transport: `garbled_last_sector_is_repaired`; `read_at_lun_end_has_no_margin`; `backup_issues_only_read_commands`; `disconnect_leaves_no_output_file`; `invalid_gpt_is_not_a_missing_lun`.
- [ ] Run `cargo test -p ltbox-device backup_read`; fail, implement, pass. Commit `feat: Read partitions for firmware backups`.

### Task 5: Flash | Backup switch and wizard

**Files:** Create `model/wizard/firmware_backup.rs`, `update/firmware_backup.rs`, `view/firmware_backup.rs`; modify `app/mod.rs`, `app/operation.rs`, `message.rs`, `update/{mod,navigation,device_poll_gate,self_update_gate}.rs`, `view/{mod,flash}.rs`, `view/components/wizard.rs`, `main_tests.rs`, `lang/*.json`, `tests/locale_guards.rs` (all under `crates/ltbox-gui`)

**Interfaces (produces):**
```rust
pub enum FirmwareMode { Flash /* default */, Backup }          // App.firmware_mode
pub enum FirmwareBackupStep { Loader, Check, Confirm, Execute }
pub struct FirmwareBackupWizard { step, loader_path, loader_error, output_dir: Option<String>, scanning: bool, scan: Option<BackupScan>, scan_error: Option<String>, entry_connection, result_dir: Option<PathBuf> }
pub struct BackupScan { pub plan: BackupPlan, pub merge: MergeStatus, pub free_bytes: Option<u64>, pub model: Option<String> }
pub enum FirmwareBackupMsg { Mode(FirmwareMode), SelectLoader, LoaderChosen(PickerOrigin, Option<String>), SelectFolder, FolderChosen(PickerOrigin, Option<String>), Next, Back, Close, ScanDone(Result<BackupScan, String>), Start, OpenResult }
pub(crate) fn wizard_action_bar_with_trailing<'a>(size_class, title, subtitle, trailing: Option<Element<'a, Message>>) -> Element<'a, Message>;
```

**Behaviour:** `View::Flash` renders the wizard of the current mode. Both headers carry `settings_segmented_control` with "Flash" and "Sao lưu", disabled while an operation runs or either wizard is on its exec step. Titles: `nav_flash`, and "Sao lưu firmware". Switching keeps both wizards' state. In the Compact layout the switch goes under the title. Loader and scan handling follow `update_dump_parts`, including picker-origin checks and the EDL reboot offered on Back after a scan. Check lists slot, model, partition count, required and free space, folder and unknown partitions. Confirm shows: only for this tablet; about how much is read; for slot B, that the backup restores as slot A; for `MergeStatus::Unknown`, a reminder to let the OTA finish. `Pending` and low space block Next with the reason.

Gates: `Next`, `Start` are `Defer` + `Block`; `ScanDone` is `Immediate` + `Completion`; the rest are `Immediate` + `Block`.

- [ ] Write tests in `main_tests.rs`: `firmware_mode_defaults_to_flash_and_keeps_both_wizards`; `mode_switch_is_locked_during_exec`; `pending_ota_and_low_space_block_backup`; `backup_scan_survives_a_sidebar_bounce_in_edl`; `stale_picker_reply_is_ignored_after_mode_switch`.
- [ ] Run `cargo test -p ltbox-gui firmware`; fail, implement with a stub scan returning an error, add strings in all 7 locales, pass. Run `cargo test -p ltbox-gui --test locale_guards`.
- [ ] Run the app and check the header at Compact and Expanded widths, light and dark, against Settings' Kernel | Userspace control.
- [ ] Commit `feat: Add the firmware backup wizard`.

### Task 6: Workers

**Files:** Create `crates/ltbox-gui/src/workers/firmware_backup.rs`; modify `workers/mod.rs`, `operation_phase.rs`, `update/firmware_backup.rs`, `backup.rs` (optional `source_slot` field, omitted when `None`), `lang/*.json`, `docs/FORK.md`

**Interfaces:** Consumes everything above. Produces:
```rust
pub(crate) fn backup_scan(conn: ConnectionStatus, loader: String, output: String, model: String) -> Result<BackupScan, String>;
pub(crate) fn backup_execute(loader: String, output: String, scan: BackupScan, phases: PhaseReporter) -> Result<PathBuf, String>;
trait BackupSource { /* read_sectors, read_primary_gpt, backup_partition, scan_partitions, active_slot_suffix, backup_luns */ } // EdlSession and a test fake
```

**Scan:** enter EDL, open, read LUNs and GPTs, active slot, `misc`, the `super` metadata region and `efisp`; run `check_backup_ready`; build the plan; return the device to EDL. An unknown slot, a missing slot flag and `PendingOta` are errors with their own strings.

**Execute, phases** `prepare`, `read`, `convert`, `verify`, `reboot` (`OperationPhaseKind::BackupFirmware`, work phase 2, transport EDL until reboot):
1. Create `<model>_<time>.incomplete/{image,device-private}`. Require `total_bytes` + 1 GiB free. Create a temp file and `set_len` it to the largest image; failure means the drive cannot hold it (FAT32). Copy the loader: a Sahara manifest with every image it names, or a single loader saved as `xbl_s_devprg_ns.melf`.
2. Reopen EDL; repeat the scan's plan and require it to equal the confirmed one before any image is read. Read every image. Any failure stops the run.
3. Slot B only: replace the region at the start of `super.img` with `region_as_slot_a`, then re-parse it from disk as slot A. Write GPT images for all LUNs.
4. Write the XMLs, run `collect_firmware_sources_for_flash(image, false)` and `FirmwareIdentity::inspect`, check every referenced file's size, write `manifest.json` in the backup root covering both subfolders (`operation` "firmware_backup", `slot` "a", `source_slot`). An `Unknown` key class is success with a note that only Simple Flash accepts the backup.
5. Rename without `.incomplete`; stabilise, then reset to system.

On failure after step 4 began, delete the XMLs so the `.incomplete` folder is not flashable. A reset runs on every exit path, as in `dump_parts_execute`.

- [ ] Write tests with the fake source: `slot_a_backup_is_a_flashable_folder`; `slot_b_backup_reads_b_and_restores_as_a`; `changed_layout_reads_no_image`; `read_failure_leaves_no_xml_and_no_final_folder`; `verify_failure_removes_xml`; `loader_manifest_copies_every_image`; `unknown_key_is_success_with_a_note`; `private_files_are_only_in_device_private`.
- [ ] Add one test that pads a stock-like ABL fixture to its partition size and checks `detect_efisp` gives the same result as unpadded.
- [ ] Run `cargo test -p ltbox-gui firmware_backup`; fail, implement, pass. Then `cargo test --workspace --locked`.
- [ ] Add a Vietnamese section on firmware backup to `docs/FORK.md`, including the four limits in the spec. Commit `feat: Back up the running firmware`.

### Task 7: Real tablet (user)

Not done by an agent. Before release, keep the matching stock firmware and loader ready for recovery.

- [ ] Running slot A: back up, restore with Flash Firmware (keep data), boot, check IMEI, Wi-Fi and root state.
- [ ] Same backup with Simple Flash.
- [ ] Take an OTA so slot B runs, wait for the merge, back up, restore with Flash Firmware (wipe), and check it boots on slot A with the same build number and IMEI.
- [ ] Same slot B backup with Simple Flash.
