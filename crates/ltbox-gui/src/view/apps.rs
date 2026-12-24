//! Apps page view and its confirm dialog.

use super::settings::settings_segmented_control;
use crate::focus_button;
use crate::*;
use iced::widget::{self, Space, column, container, row, scrollable, text};
use iced::{Element, Length, Theme};

const APPS_KIT_HEIGHT: f32 = 120.0;
const APPS_RESULTS_HEIGHT: f32 = 112.0;
const APPS_CONFIRM_LIST_HEIGHT: f32 = 280.0;

/// An option checkbox of the device-tool pages.
pub(super) fn tools_checkbox(
    label: String,
    checked: bool,
    enabled: bool,
    message: impl Fn(bool) -> Message + Copy + 'static,
) -> Element<'static, Message> {
    focus_button::actionable(
        widget::checkbox(checked)
            .label(label)
            .text_size(theme::text_size::BODY_SMALL)
            .style(m3_checkbox_style)
            .on_toggle_maybe(enabled.then_some(message)),
        enabled.then(|| message(!checked)),
    )
}

fn apps_checkbox(
    label: String,
    checked: bool,
    message: fn(bool) -> AppsMsg,
) -> Element<'static, Message> {
    tools_checkbox(label, checked, true, move |on| Message::Apps(message(on)))
}

pub(super) fn apps_note<'a>(copy: String) -> Element<'a, Message> {
    text(copy)
        .size(theme::text_size::BODY_SMALL)
        .style(muted_style)
        .width(Length::Fill)
        .wrapping(widget::text::Wrapping::WordOrGlyph)
        .into()
}

fn apps_heading<'a>(copy: &'a str) -> Element<'a, Message> {
    text(copy)
        .size(theme::text_size::BODY_MEDIUM)
        .font(theme::emphasis::medium())
        .into()
}

impl App {
    pub(crate) fn view_apps(&self) -> Element<'_, Message> {
        let state = &self.apps;
        let block = self.tools_block_reason();
        let ready = block.is_none();

        let tabs = settings_segmented_control(
            [
                (AppsTab::Install, "apps_install"),
                (AppsTab::Remove, "apps_remove"),
            ]
            .map(|(tab, key)| {
                (
                    self.t(key).to_string(),
                    state.tab == tab,
                    Message::Apps(AppsMsg::Tab(tab)),
                )
            })
            .into(),
            true,
        );
        let header = row![tabs, Space::new().width(Length::Fill)]
            .spacing(12)
            .align_y(iced::Alignment::Center);
        let header = match state.tab {
            AppsTab::Install => header
                .push(
                    m3_text_button(self.t("apps_kit_open").to_string())
                        .on_press(Message::Apps(AppsMsg::OpenKitFolder)),
                )
                .push(
                    m3_outlined_button(self.t("apps_kit_refresh").to_string())
                        .on_press(Message::Apps(AppsMsg::RefreshKit)),
                ),
            AppsTab::Remove => header.push(
                m3_filled_button(self.t("apps_scan").to_string())
                    .on_press_maybe(ready.then_some(Message::Apps(AppsMsg::Scan))),
            ),
        };

        let mut body = column![header]
            .spacing(10)
            .padding([16, 28])
            .width(Length::Fill)
            .height(Length::Fill);
        // Installing needs no scan, so only the list cares which tablet it was.
        let action_block = match state.tab {
            AppsTab::Install => block,
            AppsTab::Remove => self.apps_action_block_reason(),
        };
        let actions_ready = action_block.is_none();
        if let Some(reason) = action_block {
            body = body.push(apps_note(reason));
        }
        body = match state.tab {
            AppsTab::Install => self.apps_install_tab(body, actions_ready),
            AppsTab::Remove => self.apps_remove_tab(body, actions_ready),
        };

        column![
            large_top_app_bar(self.t("nav_apps").to_string(), None),
            body,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn apps_remove_tab<'a>(
        &'a self,
        body: widget::Column<'a, Message>,
        ready: bool,
    ) -> widget::Column<'a, Message> {
        let state = &self.apps;
        let search = widget::text_input(self.t("apps_search"), &state.search)
            .on_input(|query| Message::Apps(AppsMsg::Search(query)))
            .on_submit(Message::Noop)
            .width(Length::Fill)
            .padding([8, 12])
            .size(theme::text_size::BODY_MEDIUM)
            .style(m3_text_input_style);
        let filters = row![
            search,
            apps_checkbox(
                self.t("apps_bloat_only").to_string(),
                state.bloat_only,
                AppsMsg::BloatOnly,
            ),
            apps_checkbox(
                self.t("apps_hide_system").to_string(),
                state.hide_system,
                AppsMsg::HideSystem,
            ),
        ]
        .spacing(16)
        .align_y(iced::Alignment::Center);

        // Labels are looked up once, not per row.
        let labels = [
            "apps_label_protected",
            "apps_label_removed",
            "apps_label_disabled",
            "apps_label_bloat",
            "apps_label_system",
            "apps_label_app",
        ]
        .map(|key| (key, self.t(key)));
        let mut list = column![].spacing(2).width(Length::Fill);
        // Filtered once: the list, the counts and the buttons share it.
        let visible: Vec<&PackageEntry> = state.visible().collect();
        let shown = visible.len();
        let mut selected_shown = 0_usize;
        for &entry in &visible {
            let selected = state.selected.contains(&entry.name);
            selected_shown += usize::from(selected);
            let label_key = entry_label_key(entry);
            let label = labels
                .iter()
                .find(|(key, _)| *key == label_key)
                .map_or("", |(_, label)| *label);
            list = list.push(apps_row(entry, selected, label));
        }
        let list: Element<'a, Message> = if shown == 0 {
            let key = if state.serial.is_empty() {
                "apps_not_scanned"
            } else {
                "apps_no_match"
            };
            container(apps_note(self.t(key).to_string()))
                .height(Length::Fill)
                .into()
        } else {
            // Clear of the scrollbar, which would cover the labels.
            scrollable(list.padding(iced::Padding {
                right: 14.0,
                ..iced::Padding::ZERO
            }))
            .style(m3_scrollable_style)
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
        };

        let mut body = body.push(filters).push(list);
        if !state.results.is_empty() {
            let lines = state
                .results
                .iter()
                .map(|(name, outcome)| format!("{name}: {}", outcome_text(outcome)));
            body = body.push(self.apps_results(lines));
        }

        let options = row![
            apps_note(tr_args!(
                "apps_counts",
                shown = shown,
                selected = selected_shown
            )),
            apps_checkbox(
                self.t("apps_keep_data").to_string(),
                state.keep_data,
                AppsMsg::KeepData,
            ),
        ]
        .spacing(16)
        .align_y(iced::Alignment::Center);
        let mut actions = row![Space::new().width(Length::Fill)].spacing(10);
        for (action, filled) in [
            (AppsAction::Restore, false),
            (AppsAction::Disable, false),
            (AppsAction::Remove, true),
        ] {
            let label = self.t(action.label_key()).to_string();
            let button = if filled {
                m3_filled_button(label)
            } else {
                m3_outlined_button(label)
            };
            let fits = ready && state.has_target(&visible, action);
            actions = actions.push(
                button.on_press_maybe(fits.then_some(Message::Apps(AppsMsg::Request(action)))),
            );
        }
        body.push(widget::rule::horizontal(1).style(shell_rule_style))
            .push(options)
            .push(actions)
    }

    fn apps_install_tab<'a>(
        &'a self,
        body: widget::Column<'a, Message>,
        ready: bool,
    ) -> widget::Column<'a, Message> {
        let state = &self.apps;
        let kit: Element<'a, Message> = if state.kit.is_empty() {
            apps_note(tr_args!("apps_kit_empty", path = apps_dir().display()))
        } else {
            let apps = state.kit.iter().map(|app| {
                let toggle = || Message::Apps(AppsMsg::ToggleKit(app.name.clone()));
                focus_button::actionable(
                    widget::checkbox(state.ticked.contains(&app.name))
                        .label(app.name.as_str())
                        .text_size(theme::text_size::BODY_SMALL)
                        .style(m3_checkbox_style)
                        .on_toggle(move |_| toggle()),
                    Some(toggle()),
                )
            });
            let grid = row(apps).spacing(16).width(Length::Fill).wrap();
            container(
                scrollable(grid)
                    .style(m3_scrollable_style)
                    .width(Length::Fill),
            )
            .max_height(APPS_KIT_HEIGHT)
            .into()
        };
        let install_kit = m3_filled_button(self.t("apps_kit_install").to_string()).on_press_maybe(
            (ready && !state.ticked.is_empty()).then_some(Message::Apps(AppsMsg::InstallKit)),
        );

        let files_header = row![
            apps_heading(self.t("apps_files_title")),
            Space::new().width(Length::Fill),
            m3_text_button(self.t("apps_files_clear").to_string()).on_press_maybe(
                (!state.queue.is_empty()).then_some(Message::Apps(AppsMsg::ClearFiles)),
            ),
            m3_outlined_button(self.t("apps_files_choose").to_string())
                .on_press(Message::Apps(AppsMsg::PickFiles)),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);
        let queue: Element<'a, Message> = if state.queue.is_empty() {
            container(apps_note(self.t("apps_files_empty").to_string()))
                .height(Length::Fill)
                .into()
        } else {
            let mut list = column![].spacing(2).width(Length::Fill);
            for file in &state.queue {
                list = list.push(
                    row![
                        apps_note(file.display().to_string()),
                        m3_text_button(self.t("apps_file_remove").to_string())
                            .on_press(Message::Apps(AppsMsg::RemoveFile(file.clone()))),
                    ]
                    .spacing(12)
                    .align_y(iced::Alignment::Center),
                );
            }
            scrollable(list.padding(iced::Padding {
                right: 14.0,
                ..iced::Padding::ZERO
            }))
            .style(m3_scrollable_style)
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
        };

        let flags = state.flags;
        let options = row![
            apps_checkbox(
                self.t("apps_opt_replace").to_string(),
                flags.replace,
                AppsMsg::Replace,
            ),
            apps_checkbox(
                self.t("apps_opt_downgrade").to_string(),
                flags.downgrade,
                AppsMsg::Downgrade,
            ),
            apps_checkbox(
                self.t("apps_opt_grant").to_string(),
                flags.grant,
                AppsMsg::Grant,
            ),
            apps_checkbox(
                self.t("apps_opt_test").to_string(),
                flags.test,
                AppsMsg::TestOnly,
            ),
        ]
        .spacing(16)
        .width(Length::Fill)
        .wrap();
        let install_files = m3_filled_button(self.t("apps_files_install").to_string())
            .on_press_maybe(
                (ready && !state.queue.is_empty()).then_some(Message::Apps(AppsMsg::InstallFiles)),
            );

        // Buttons share their section's row: at the minimum height the queue
        // needs the room.
        let kit_header = row![
            apps_heading(self.t("apps_kit_title")),
            Space::new().width(Length::Fill),
            install_kit,
        ]
        .align_y(iced::Alignment::Center);
        let mut body = body
            .push(kit_header)
            .push(kit)
            .push(widget::rule::horizontal(1).style(shell_rule_style))
            .push(files_header)
            .push(queue);
        if !state.install_results.is_empty() {
            let lines = state
                .install_results
                .iter()
                .map(|(name, outcome)| format!("{name}: {}", install_outcome_text(outcome)));
            body = body.push(self.apps_results(lines));
        }
        body.push(
            row![options, install_files]
                .spacing(16)
                .align_y(iced::Alignment::Center),
        )
    }

    fn apps_results(&self, lines: impl Iterator<Item = String>) -> Element<'_, Message> {
        let mut list = column![].spacing(2).width(Length::Fill);
        for line in lines {
            list = list.push(apps_note(line));
        }
        column![
            text(self.t("apps_results_title").to_string())
                .size(theme::text_size::BODY_MEDIUM)
                .font(theme::emphasis::medium()),
            container(
                scrollable(list)
                    .style(m3_scrollable_style)
                    .width(Length::Fill)
            )
            .max_height(APPS_RESULTS_HEIGHT),
        ]
        .spacing(4)
        .into()
    }

    /// Restore only brings back system packages, so say so before a removal
    /// takes any other one.
    pub(crate) fn apps_no_restore_note(&self, confirm: &AppsConfirm) -> Option<String> {
        let takes_user_app = matches!(confirm.action, PackageAction::Remove { .. })
            && self
                .apps
                .entries
                .iter()
                .any(|e| !e.system && confirm.packages.contains(&e.name));
        takes_user_app.then(|| self.t("apps_confirm_no_restore").to_string())
    }

    pub(crate) fn apps_confirm_popup<'a>(
        &'a self,
        confirm: &'a AppsConfirm,
    ) -> Element<'a, Message> {
        let action = match confirm.action {
            PackageAction::Remove { .. } => AppsAction::Remove,
            PackageAction::Disable => AppsAction::Disable,
            PackageAction::Restore => AppsAction::Restore,
        };
        let verb = self.t(action.label_key()).to_string();
        let header: Element<'_, Message> = text(format!("{verb} ({})", confirm.packages.len()))
            .size(theme::text_size::DIALOG_HEADLINE)
            .line_height(32.0 / 24.0)
            .into();

        let mut names = column![].spacing(4).width(Length::Fill);
        for package in &confirm.packages {
            names = names.push(
                text(self.apps.display_name(package))
                    .size(theme::text_size::BODY_SMALL)
                    .width(Length::Fill)
                    .wrapping(widget::text::Wrapping::WordOrGlyph),
            );
        }
        let mut body = column![].spacing(10).width(Length::Fill);
        if let PackageAction::Remove { keep_data } = confirm.action {
            body = body.push(apps_note(self.t("apps_confirm_remove_note").to_string()));
            let data = if keep_data {
                "apps_confirm_data_kept"
            } else {
                "apps_confirm_data_erased"
            };
            body = body.push(apps_note(self.t(data).to_string()));
        }
        if let Some(note) = self.apps_no_restore_note(confirm) {
            body = body.push(apps_note(note));
        }
        body = body.push(
            container(
                scrollable(names)
                    .style(m3_scrollable_style)
                    .width(Length::Fill),
            )
            .max_height(APPS_CONFIRM_LIST_HEIGHT),
        );

        let ready = self.apps_action_block_reason().is_none();
        let footer: Element<'_, Message> = row![
            Space::new().width(Length::Fill),
            m3_outlined_button(self.t("btn_cancel").to_string())
                .on_press(Message::Apps(AppsMsg::Dismiss)),
            m3_filled_button(verb).on_press_maybe(ready.then_some(Message::Apps(AppsMsg::Confirm))),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .into();
        m3_dialog(dialog_sections(
            header,
            body.into(),
            footer,
            theme::DIALOG_WIDTH_SM,
            true,
        ))
    }
}

fn apps_row<'a>(entry: &'a PackageEntry, selected: bool, label: &'a str) -> Element<'a, Message> {
    let toggle = || Message::Apps(AppsMsg::Toggle(entry.name.clone()));
    let checkbox = widget::checkbox(selected).style(m3_checkbox_style);
    let checkbox: Element<'a, Message> = if entry.protected {
        checkbox.into()
    } else {
        focus_button::actionable(checkbox.on_toggle(move |_| toggle()), Some(toggle()))
    };
    let mut name = column![].width(Length::Fill);
    if let Some(app) = entry.bloat {
        name = name.push(text(app).size(theme::text_size::BODY_SMALL));
    }
    name = name.push(
        text(&entry.name)
            .size(theme::text_size::BODY_SMALL)
            .wrapping(widget::text::Wrapping::Glyph),
    );
    let row = row![
        checkbox,
        name,
        text(label)
            .size(theme::text_size::LABEL_SMALL)
            .style(muted_style),
    ]
    .spacing(12)
    .padding([4, 10])
    .align_y(iced::Alignment::Center);
    container(row)
        .width(Length::Fill)
        .style(move |t: &Theme| {
            let p = pal_of(t);
            container::Style {
                background: selected.then_some(p.secondary_container.into()),
                text_color: selected.then_some(p.on_secondary_container),
                ..Default::default()
            }
        })
        .into()
}
