//! Searchable, keyboard-operated shortcuts. Device commands still use their normal UI.
use crate::*;
use iced::widget::{self, column, container, operation};

const INPUT: &str = "quick-input";
const LIST: &str = "quick-list";
const ROW: f32 = 44.0;

#[derive(Default)]
pub(crate) struct Palette {
    query: String,
    index: usize,
}

#[derive(Debug, Clone)]
pub(crate) enum Action {
    Toggle,
    Close,
    Query(String),
    Move(isize),
    Submit,
    Choose(Command),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Page(View),
    Slots,
    Backup,
    Pin,
}

fn fold(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(*c as u32, 0x300..=0x36f))
        .map(|c| {
            for (letter, forms) in [
                ('a', "àáạảãâầấậẩẫăằắặẳẵ"),
                ('e', "èéẹẻẽêềếệểễ"),
                ('i', "ìíịỉĩ"),
                ('o', "òóọỏõôồốộổỗơờớợởỡ"),
                ('u', "ùúụủũưừứựửữ"),
                ('y', "ỳýỵỷỹ"),
                ('d', "đ"),
            ] {
                if forms.contains(c) {
                    return letter;
                }
            }
            c
        })
        .collect()
}

impl Command {
    fn label(self, app: &App) -> String {
        app.t(match self {
            Self::Page(v) => v.label_key(),
            Self::Slots => "reboot_by_slot",
            Self::Backup => "settings_backup_folder",
            Self::Pin if app.sidebar_layout() == WindowSizeClass::Expanded => "sidebar_auto",
            Self::Pin => "sidebar_pin",
        })
        .to_string()
    }
    fn aliases(self) -> &'static str {
        match self {
            Self::Page(View::Flash) => "flash rom firmware backup",
            Self::Page(View::SystemUpdate) => "ota update",
            Self::Page(View::Root) => "root cam kernel su kernelsu magisk",
            Self::Page(View::Unroot) => "unroot",
            Self::Page(View::Dashboard) => "dashboard home log terminal",
            Self::Page(View::Apps) => "apps apk",
            Self::Page(View::Settings) => "settings theme",
            Self::Page(View::Mirror) => "mirror scrcpy",
            Self::Page(View::Reboot) => "reboot power recovery bootloader edl fastboot",
            Self::Page(View::Advanced) => "advanced tools",
            Self::Page(_) => "",
            Self::Backup => "backup folder",
            Self::Slots => "slot a b reboot",
            Self::Pin => "sidebar pin",
        }
    }
}

impl App {
    fn quick_results(&self, query: &str) -> Vec<Command> {
        let query = fold(query);
        let mut matches = Vec::new();
        let pages = NAV_SECTIONS
            .iter()
            .flat_map(|section| section.items.iter().copied())
            .chain([View::Reboot])
            .filter(|v| self.is_nav_enabled(*v))
            .map(Command::Page);
        for cmd in pages.chain([Command::Slots, Command::Backup, Command::Pin]) {
            if cmd == Command::Slots && !self.is_nav_enabled(View::Reboot) {
                continue;
            }
            let label = fold(&cmd.label(self));
            let aliases = cmd.aliases();
            let sidebar = match cmd {
                Command::Page(v) if v.sidebar_label_key() != v.label_key() => {
                    fold(self.t(v.sidebar_label_key()))
                }
                _ => String::new(),
            };
            if query
                .split_whitespace()
                .all(|q| label.contains(q) || sidebar.contains(q) || aliases.contains(q))
            {
                let rank = if label.starts_with(query.trim()) {
                    0
                } else if label.contains(query.trim()) {
                    1
                } else {
                    2
                };
                matches.push((rank, cmd));
            }
        }
        matches.sort_by_key(|m| m.0);
        matches.into_iter().map(|(_, cmd)| cmd).collect()
    }

    // A shortcut must not navigate behind a pending confirmation or target picker.
    pub(crate) fn quick_blocked(&self) -> bool {
        self.blocking_popup_open()
            || self.root.release_popup_open
            || self.software_fix.confirm_open
            || self.pending_qcom_driver_mode.is_some()
            || self.region_target_popup_open
            || self.confirm_edit_field.is_some()
            || self.flash.firmware_identity_dialog.is_some()
            || self.manual_rollback_editor.is_some()
            || self.device_info_popup.is_some()
            || self.unroot.backup_manifest_dialog.is_some()
            || self.ota_popup.is_some()
            || self.qfil_popup.is_some()
            || self.flash_serial_prompt.is_some()
            || self.rollback_popup_open
            || self.update_dialog_source.is_some()
            || self.about_licenses_open
            || self.dual_usb_help_open
            || self.device_choice.dialog.is_some()
            || self.help_dialog.is_some()
    }

    pub(crate) fn update_quick(&mut self, action: Action) -> Task<Message> {
        if self.quick_blocked() || matches!(action, Action::Close) {
            self.quick = None;
            return Task::none();
        }
        if matches!(action, Action::Toggle) {
            if self.quick.take().is_some() {
                return Task::none();
            }
            self.popup_reveal.start();
            self.quick = Some(Palette::default());
            return operation::focus(INPUT);
        }
        let Some(mut state) = self.quick.take() else {
            return Task::none();
        };
        let cmd = match action {
            Action::Query(input) => {
                state.query = input;
                state.index = 0;
                None
            }
            Action::Move(delta) => {
                let len = self.quick_results(&state.query).len().max(1);
                state.index = (state.index as isize + delta).rem_euclid(len as isize) as usize;
                None
            }
            Action::Choose(cmd) => self
                .quick_results(&state.query)
                .contains(&cmd)
                .then_some(cmd),
            Action::Submit => self.quick_results(&state.query).get(state.index).copied(),
            _ => return Task::none(),
        };
        let Some(command) = cmd else {
            let y = state.index.saturating_sub(3) as f32 * ROW;
            self.quick = Some(state);
            return operation::scroll_to(
                LIST,
                operation::AbsoluteOffset {
                    x: None,
                    y: Some(y),
                },
            );
        };
        self.sidebar_expanded = false;
        match command {
            Command::Page(v) if v == self.current_view => Task::none(),
            Command::Page(v) => self.update(Message::Navigate(v)),
            Command::Slots => {
                let open = self.update(Message::RebootMenu(true));
                self.reboot_slot_page_open = self.reboot_menu_open;
                open
            }
            Command::Backup => self.update(Message::Settings(SettingsMsg::OpenBackupFolder)),
            Command::Pin => {
                let task = self.update(Message::ToggleSidebarPin);
                self.sidebar_expanded = false;
                task
            }
        }
    }

    pub(crate) fn quick_button(&self) -> Element<'_, Message> {
        let key = if cfg!(target_os = "macos") {
            "Cmd K"
        } else {
            "Ctrl K"
        };
        widget::tooltip(
            button(
                row![
                    lucide_icon(icon::quick_search(), 16.0, |t| pal_of(t).on_surface_variant),
                    text(key).size(11).style(muted_style)
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            )
            .padding([6, 9])
            .height(32)
            .on_press(Message::Quick(Action::Toggle))
            .style(|t, status| {
                let p = pal_of(t);
                button::Style {
                    background: Some(
                        theme::mix_color(
                            p.surface_container_high,
                            p.on_surface,
                            theme::state_alpha(status),
                        )
                        .into(),
                    ),
                    border: iced::Border {
                        radius: 16.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            }),
            container(text(self.t("quick_search").to_string()).size(12))
                .padding([6, 10])
                .style(|t| theme::tooltip_style(t, 6.0)),
            widget::tooltip::Position::Bottom,
        )
        .into()
    }

    pub(crate) fn quick_view(&self, state: &Palette) -> Element<'_, Message> {
        let search = widget::text_input(self.t("quick_search"), &state.query)
            .id(INPUT)
            .on_input(|s| Message::Quick(Action::Query(s)))
            .on_submit(Message::Quick(Action::Submit))
            .padding([10, 14])
            .size(16)
            .style(m3_text_input_style);
        let results = self.quick_results(&state.query);
        let visible = results.len().clamp(1, 7);
        let mut rows = column![]
            .width(Length::Fill)
            .padding(iced::Padding::default().right(10));
        if results.is_empty() {
            rows = rows.push(
                container(text(self.t("quick_empty").to_string()).style(muted_style)).padding(16),
            );
        }
        for (i, cmd) in results.into_iter().enumerate() {
            let selected = i == state.index;
            let glyph = match cmd {
                Command::Page(v) => v.nav_icon(),
                Command::Backup => icon::fab_open_folder(),
                Command::Slots => icon::root_gki(),
                Command::Pin => icon::pin_sidebar(),
            };
            let mut line = row![
                lucide_icon(glyph, 18.0, |t| pal_of(t).on_surface_variant),
                text(cmd.label(self)).width(Length::Fill).size(14)
            ]
            .spacing(12)
            .align_y(iced::Alignment::Center);
            if selected {
                line = line.push(text("Enter").size(11).style(muted_style));
            }
            rows = rows.push(
                button(container(line).center_y(ROW))
                    .padding([0, 14])
                    .width(Length::Fill)
                    .on_press(Message::Quick(Action::Choose(cmd)))
                    .style(move |t, status| expressive_choice_style(t, status, selected, false)),
            );
        }
        let list = widget::scrollable(rows)
            .id(LIST)
            .direction(widget::scrollable::Direction::Vertical(
                widget::scrollable::Scrollbar::new()
                    .width(4)
                    .scroller_width(4),
            ))
            .height(ROW * visible as f32)
            .style(m3_scrollable_style);
        let card = container(
            column![
                row![
                    search,
                    button(text("Esc").size(12))
                        .padding([8, 12])
                        .style(md_text_btn_style)
                        .on_press(Message::Quick(Action::Close))
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
                widget::rule::horizontal(1).style(shell_rule_style),
                list
            ]
            .spacing(12),
        )
        .width(530)
        .padding(16)
        .style(|t| container::Style {
            shadow: theme::elevation(3, theme::is_dark(t)),
            // Opaque: it covers the page, so no painting may show through.
            background: Some(pal_of(t).surface_container.into()),
            ..theme::surface_card_style(t, theme::SurfaceLevel::Default, theme::shape::LG)
        });
        let reveal = self.popup_reveal.amount();
        let backdrop = widget::mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |t| container::Style {
                    background: Some(with_alpha(pal_of(t).scrim, 0.28 * reveal).into()),
                    ..Default::default()
                }),
        )
        .on_press(Message::Quick(Action::Close));
        widget::opaque(widget::stack![
            backdrop,
            container(widget::opaque(card))
                .center_x(Length::Fill)
                .padding(iced::Padding::default().top(80.0 + 16.0 * reveal))
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_and_selection_do_not_issue_commands_to_devices() {
        let mut app = App::default();
        assert_eq!(fold("Khởi Động"), "khoi dong");
        assert_eq!(
            app.quick_results("cam kernel")[0],
            Command::Page(View::Root)
        );
        drop(app.update_quick(Action::Toggle));
        drop(app.update_quick(Action::Query("slot b".into())));
        drop(app.update_quick(Action::Submit));
        assert!(app.reboot_slot_page_open && app.reboot_menu_open);
        assert!(!app.operation.is_running() && app.reboot_confirm_target.is_none());
        drop(app.update_quick(Action::Toggle));
        assert!(app.quick.is_none());
    }
    #[test]
    fn shortcuts_respect_platform_and_empty_results() {
        let mut app = App::default();
        app.device.platform_supported = Some(false);
        assert!(app.quick_results("slot").is_empty());
        drop(app.update_quick(Action::Toggle));
        drop(app.update_quick(Action::Query("not-an-action".into())));
        drop(app.update_quick(Action::Move(-1)));
        drop(app.update_quick(Action::Submit));
        assert!(app.quick.is_some());
        assert_eq!(app.current_view, View::Dashboard);
    }
}
