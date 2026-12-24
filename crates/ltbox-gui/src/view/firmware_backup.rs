//! Firmware backup wizard, the Back up side of the Flash firmware page.

use super::components::confirm_path_row;
use super::settings::settings_segmented_control;
use crate::*;
use iced::Element;
use iced::widget::column;
use ltbox_device::firmware_backup::{ActiveSlot, MergeStatus};

impl App {
    /// The Flash | Back up switch in the page's app bar.
    pub(crate) fn firmware_mode_switch(&self) -> Element<'static, Message> {
        let option = |label: &str, mode| {
            (
                self.t(label).to_string(),
                self.firmware_mode == mode,
                Message::FirmwareBackup(FirmwareBackupMsg::Mode(mode)),
            )
        };
        settings_segmented_control(
            vec![
                option("flash_step_flash", FirmwareMode::Flash),
                option("fwmode_backup", FirmwareMode::Backup),
            ],
            !self.firmware_mode_locked(),
        )
    }

    pub(crate) fn view_firmware_backup(&self) -> Element<'_, Message> {
        let wizard = &self.firmware_backup;
        let (subtitle, step_bar, body, nav) = if wizard.is_in_exec() {
            (
                self.exec_app_bar_subtitle(),
                empty_wizard_step_bar(),
                self.exec_step_view_with_inline_log(),
                empty_wizard_nav(),
            )
        } else {
            let labels: Vec<&str> = wizard
                .steps()
                .iter()
                .map(|step| self.t(step.label_key()))
                .collect();
            let step_bar =
                wizard_step_bar(&labels, wizard.step_index(), self.window_size_class(), true);
            let on_loader = wizard.step == FirmwareBackupStep::Loader;
            let body = match wizard.step {
                FirmwareBackupStep::Loader => self.wizard_picker_step(
                    self.t("fwbackup_source_title").to_string(),
                    self.firmware_backup_source_step(),
                ),
                FirmwareBackupStep::Check => wizard_step_body(
                    self.t("fwbackup_check_title").to_string(),
                    self.firmware_backup_check_step(),
                ),
                FirmwareBackupStep::Confirm | FirmwareBackupStep::Execute => wizard_step_body(
                    self.t("fwbackup_confirm_title").to_string(),
                    self.firmware_backup_confirm_step(),
                ),
            };
            let (leading, back_label) = match wizard.step {
                FirmwareBackupStep::Check => {
                    match partition_table_leading_action(wizard.entry_connection) {
                        WizardLeadingAction::Cancel => {
                            (WizardLeadingAction::Cancel, self.t("btn_cancel"))
                        }
                        other => (other, self.t("btn_back")),
                    }
                }
                _ => (WizardLeadingAction::back_if(!on_loader), self.t("btn_back")),
            };
            let nav = wizard_nav(
                leading,
                self.t(match wizard.step {
                    FirmwareBackupStep::Loader => "btn_scan",
                    FirmwareBackupStep::Check => "btn_next",
                    FirmwareBackupStep::Confirm | FirmwareBackupStep::Execute => "fwmode_backup",
                }),
                WizardPrimaryRole::Primary,
                self.firmware_backup_nav_can(),
                self.firmware_backup_block_reason(),
                back_label,
                Message::FirmwareBackup(FirmwareBackupMsg::Back),
                Message::FirmwareBackup(FirmwareBackupMsg::Next),
            );
            (
                on_loader.then(|| self.loader_picker_subtitle()),
                step_bar,
                body,
                nav,
            )
        };
        column![
            wizard_action_bar_with_trailing(
                self.window_size_class(),
                self.t("fwbackup_title").to_string(),
                subtitle,
                self.firmware_mode_switch(),
            ),
            step_bar,
            body,
            nav,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn firmware_backup_source_step(&self) -> Element<'_, Message> {
        let wizard = &self.firmware_backup;
        let label = |key: &str| {
            text(self.t(key).to_string())
                .size(theme::text_size::BODY_SMALL)
                .style(muted_style)
        };
        let mut content = column![
            label("edl_loader_label"),
            self.wizard_picker_row(
                wizard.loader_path.as_deref(),
                PickerPathKind::File,
                Some(Message::FirmwareBackup(FirmwareBackupMsg::SelectLoader)),
                None,
            ),
        ]
        .spacing(6)
        .width(Length::Fill);
        if let Some(error) = wizard.loader_error.as_ref().or(wizard.scan_error.as_ref()) {
            content = content.push(
                text(error.clone())
                    .size(theme::text_size::BODY_SMALL)
                    .width(Length::Fill)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                    .style(|t: &Theme| iced::widget::text::Style {
                        color: Some(pal_of(t).error),
                    }),
            );
        }
        let origin = self.picker_origin();
        content = content
            .push(Space::new().height(Length::Fixed(10.0)))
            .push(label("fwbackup_folder"))
            .push(self.wizard_picker_row(
                wizard.output_dir.as_deref(),
                PickerPathKind::Folder,
                Some(Message::FirmwareBackup(FirmwareBackupMsg::SelectFolder)),
                None,
            ))
            .push(
                self.recent_chips(
                    self.recent_paths
                        .recent(pickers::PickerKind::OutputFolder.storage_key()),
                    move |path| {
                        Message::FirmwareBackup(FirmwareBackupMsg::FolderChosen(
                            origin.clone(),
                            Some(path),
                        ))
                    },
                    "picker_recents",
                    false,
                ),
            );
        iced::widget::scrollable(content.padding(PICKER_BODY_PADDING))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(m3_scrollable_style)
            .into()
    }

    /// The rows Check and Confirm share: which ROM, how much, and where to.
    fn firmware_backup_rows(&self, scan: &BackupScan) -> Vec<Element<'_, Message>> {
        let dash = "—";
        vec![
            confirm_definition_row(
                self.t("unroot_backup_manifest_model"),
                scan.model.as_deref().unwrap_or(dash),
            ),
            confirm_definition_row(
                self.t("unroot_backup_manifest_slot"),
                match scan.plan.active {
                    ActiveSlot::A => "A",
                    ActiveSlot::B => self.t("fwbackup_slot_b_value"),
                },
            ),
            confirm_definition_row(
                self.t("fwbackup_needed"),
                &format_bytes_auto(scan.needed_bytes()),
            ),
            confirm_path_row(
                self.t("fwbackup_folder"),
                self.firmware_backup.output_dir.as_deref().unwrap_or(dash),
            ),
        ]
    }

    fn firmware_backup_check_step(&self) -> Element<'_, Message> {
        let Some(scan) = &self.firmware_backup.scan else {
            return Space::new().into();
        };
        let mut rows = self.firmware_backup_rows(scan);
        rows.insert(
            3,
            confirm_definition_row(
                self.t("fwbackup_free"),
                &scan
                    .free_bytes
                    .map_or_else(|| "—".to_string(), format_bytes_auto),
            ),
        );
        rows.push(confirm_definition_row(
            self.t("fwbackup_partitions"),
            &scan.plan.reads.len().to_string(),
        ));
        if !scan.plan.unknown.is_empty() {
            rows.push(confirm_definition_row(
                self.t("fwbackup_unknown"),
                &tr_args!(
                    "fwbackup_unknown_value",
                    names = scan.plan.unknown.join(", ")
                ),
            ));
        }
        self.confirm_step_frame(
            self.start_block_notices(self.firmware_backup_block_reason()),
            rows,
            vec![],
        )
    }

    fn firmware_backup_confirm_step(&self) -> Element<'_, Message> {
        let Some(scan) = &self.firmware_backup.scan else {
            return Space::new().into();
        };
        let warning = |title: &str, body: &str| {
            self.message_banner(
                BannerSeverity::Warning,
                icon::banner_warning(),
                self.t(title).to_string(),
                text(self.t(body).to_string())
                    .size(theme::text_size::BODY_MEDIUM)
                    .line_height(iced::widget::text::LineHeight::Absolute(20.0.into()))
                    .style(warning_container_text_style)
                    .width(Length::Fill)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            )
        };
        let mut leading = if self.firmware_backup_nav_can() {
            vec![]
        } else {
            self.start_block_notices(self.firmware_backup_block_reason())
        };
        leading.push(warning("fwbackup_own_title", "fwbackup_own_body"));
        if scan.merge == MergeStatus::Unknown {
            leading.push(warning(
                "fwbackup_merge_unknown_title",
                "fwbackup_merge_unknown_body",
            ));
        }
        self.confirm_step_frame(leading, self.firmware_backup_rows(scan), vec![])
    }
}
