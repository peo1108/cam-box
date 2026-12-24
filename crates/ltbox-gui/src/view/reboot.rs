//! Power menu, reboot confirmation and EDL progress.

use crate::focus_button::button;
use crate::*;
use iced::widget::{self, Space, column, container, row, text};
use iced::{Element, Length, Theme};
use ltbox_core::tr_args;
use theme::with_alpha;

const REBOOT_CONFIRM_LABEL_WIDTH: f32 = 104.0;
const REBOOT_CHECKLIST_MARKER_SIZE: f32 = 20.0;
const REBOOT_CHECKLIST_ROW_HEIGHT: f32 = 38.0;

fn reboot_disabled_icon(target: RebootTarget, size: f32) -> Element<'static, Message> {
    let glyph = match target {
        RebootTarget::System => icon::reboot_system(),
        RebootTarget::Slot(_) => icon::root_gki(),
        RebootTarget::Recovery => icon::reboot_recovery(),
        RebootTarget::Bootloader => icon::reboot_bootloader(),
        RebootTarget::Fastbootd => icon::reboot_fastbootd(),
        RebootTarget::Edl => icon::reboot_edl(),
    };
    lucide_list_disabled(glyph, size)
}

fn reboot_status_pill(copy: String) -> Element<'static, Message> {
    container(
        text(copy)
            .size(theme::text_size::LABEL_SMALL)
            .style(muted_style)
            .wrapping(iced::widget::text::Wrapping::None),
    )
    .height(Length::Fixed(22.0))
    .padding([0, 9])
    .align_y(iced::alignment::Vertical::Center)
    .style(|t: &Theme| container::Style {
        background: Some(pal_of(t).surface_container_high.into()),
        border: iced::Border {
            radius: theme::shape::FULL.into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
}

fn reboot_definition_row(label: String, value: String) -> Element<'static, Message> {
    row![
        container(
            text(label)
                .size(theme::text_size::BODY_SMALL)
                .style(muted_style)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        )
        .width(Length::Fixed(REBOOT_CONFIRM_LABEL_WIDTH)),
        text(value)
            .size(theme::text_size::BODY_SMALL)
            .font(theme::emphasis::medium())
            .width(Length::Fill)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
    ]
    .spacing(16)
    .align_y(iced::Alignment::Start)
    .width(Length::Fill)
    .padding([9, 0])
    .into()
}

fn reboot_wait_marker(completed: bool) -> Element<'static, Message> {
    let copy = if completed { "\u{2713}" } else { "2" };
    container(
        text(copy)
            .size(theme::text_size::LABEL_SMALL)
            .font(theme::emphasis::medium())
            .style(move |t: &Theme| iced::widget::text::Style {
                color: Some(if completed {
                    pal_of(t).on_primary
                } else {
                    pal_of(t).primary
                }),
            }),
    )
    .width(Length::Fixed(REBOOT_CHECKLIST_MARKER_SIZE))
    .height(Length::Fixed(REBOOT_CHECKLIST_MARKER_SIZE))
    .align_x(iced::alignment::Horizontal::Center)
    .align_y(iced::alignment::Vertical::Center)
    .style(move |t: &Theme| {
        let p = pal_of(t);
        container::Style {
            background: completed.then_some(p.primary.into()),
            border: iced::Border {
                color: p.primary,
                width: 1.5,
                radius: theme::shape::FULL.into(),
            },
            ..Default::default()
        }
    })
    .into()
}

fn reboot_wait_checklist_row(
    label: String,
    status: String,
    completed: bool,
) -> Element<'static, Message> {
    let mut label = text(label)
        .size(theme::text_size::BODY_SMALL)
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
    if !completed {
        label = label.font(theme::emphasis::medium());
    }
    row![
        reboot_wait_marker(completed),
        label,
        text(status)
            .size(theme::text_size::BODY_SMALL)
            .style(muted_style)
            .wrapping(iced::widget::text::Wrapping::None),
    ]
    .spacing(12)
    .height(Length::Fixed(REBOOT_CHECKLIST_ROW_HEIGHT))
    .align_y(iced::Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn format_reboot_wait_elapsed(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs();
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

impl App {
    /// Why no reboot card can be pressed right now, whatever the connection.
    fn reboot_busy_reason(&self) -> Option<String> {
        self.operation
            .is_running()
            .then(|| self.t("tools_reason_busy").to_string())
    }

    /// A result page's footer button: what it sends and, when a running
    /// operation would make the gate drop that, why it is disabled.
    pub(crate) fn result_action(&self, message: Message) -> (Option<Message>, Option<String>) {
        let reason = self.reboot_busy_reason().filter(|_| {
            !matches!(message, Message::Navigate(_)) && crate::update::blocks_while_busy(&message)
        });
        (reason.is_none().then_some(message), reason)
    }

    pub(crate) fn power_button(&self, close: bool) -> Element<'_, Message> {
        let glyph = if close {
            icon::win_close()
        } else {
            icon::nav_reboot()
        };
        let mut power = button(
            container(lucide_icon(glyph, 20.0, |t| pal_of(t).on_surface))
                .center_x(POWER_BUTTON_SIZE)
                .center_y(POWER_BUTTON_SIZE),
        )
        .padding(0)
        .brush_style(|t: &Theme, status| {
            let p = pal_of(t);
            let bg = match status {
                widget::button::Status::Hovered | widget::button::Status::Pressed => {
                    p.primary_container
                }
                _ => p.surface_container_lowest,
            };
            widget::button::Style {
                background: Some(bg.into()),
                border: iced::Border {
                    color: p.outline_variant,
                    width: 1.0,
                    radius: theme::shape::FULL.into(),
                },
                shadow: theme::elevation(1, theme::is_dark(t)),
                ..Default::default()
            }
        });
        if close || self.is_nav_enabled(View::Reboot) {
            power = power.on_press(Message::RebootMenu(!close));
        }
        if close {
            return power.into();
        }
        widget::tooltip(
            power,
            container(text(self.t("reboot_title").to_string()).size(12))
                .padding([6, 10])
                .style(|t| theme::tooltip_style(t, theme::shape::SM)),
            widget::tooltip::Position::Right,
        )
        .gap(8)
        .into()
    }

    fn reboot_slot_page(&self) -> Element<'_, Message> {
        use ltbox_device::fastboot::BootSlot;
        let back = button(
            row![
                lucide_icon(icon::fab_back(), 19.0, |t| pal_of(t).on_surface),
                text(self.t("reboot_by_slot").to_string())
                    .size(16)
                    .font(theme::emphasis::medium()),
            ]
            .spacing(12)
            .align_y(iced::Alignment::Center),
        )
        .padding([10, 12])
        .width(Length::Fill)
        .style(|t, status| expressive_choice_style(t, status, false, false))
        .on_press(Message::ToggleRebootSlots);
        let busy = self.reboot_busy_reason();
        let mut page = column![
            back,
            container(widget::rule::horizontal(1).style(shell_rule_style)).padding([4, 12])
        ]
        .spacing(4);
        for (slot, letter) in [(BootSlot::A, "A"), (BootSlot::B, "B")] {
            let target = RebootTarget::Slot(slot);
            let enabled = target.available_from(self.device.connection) && busy.is_none();
            let current = target.available_from(self.device.connection)
                && self
                    .device
                    .slot
                    .trim_start_matches('_')
                    .eq_ignore_ascii_case(letter);
            let badge = container(text(letter).size(14).font(theme::emphasis::medium()))
                .center_x(32)
                .center_y(32)
                .style(move |t: &Theme| {
                    let p = pal_of(t);
                    container::Style {
                        background: Some(
                            if current {
                                p.primary_container
                            } else {
                                p.surface_container_high
                            }
                            .into(),
                        ),
                        text_color: Some(if current {
                            p.on_primary_container
                        } else {
                            p.on_surface_variant
                        }),
                        border: iced::Border {
                            radius: theme::shape::FULL.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                });
            let mut line = row![
                badge,
                text(self.t(target.short_name_key()).to_string())
                    .size(theme::text_size::BODY_MEDIUM)
                    .width(Length::Fill)
                    .style(move |t: &Theme| widget::text::Style {
                        color: Some(if enabled {
                            pal_of(t).on_surface
                        } else {
                            pal_of(t).on_surface_variant
                        })
                    })
            ]
            .spacing(12)
            .align_y(iced::Alignment::Center);
            if current {
                line = line.push(reboot_status_pill(
                    self.t("reboot_reason_current_state").to_string(),
                ));
            }
            if enabled {
                line = line.push(lucide_icon(icon::row_edit(), 16.0, |t| {
                    pal_of(t).on_surface_variant
                }));
                page = page.push(
                    button(line)
                        .padding([10, 12])
                        .width(Length::Fill)
                        .style(|t, status| expressive_choice_style(t, status, false, false))
                        .on_press(Message::Reboot(RebootMsg::RebootRequest(target))),
                );
            } else {
                page = page.push(container(line).padding([10, 12]).width(Length::Fill));
            }
        }
        if let Some(note) = busy.or_else(|| {
            (!RebootTarget::Slot(BootSlot::A).available_from(self.device.connection))
                .then(|| self.t("adv_rpmb_region_needs_adb_or_fastboot").to_string())
        }) {
            page = page.push(
                container(
                    row![
                        lucide_icon(icon::reboot_edl(), 15.0, |t| pal_of(t).on_surface_variant),
                        text(note)
                            .size(theme::text_size::BODY_SMALL)
                            .style(muted_style)
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                )
                .padding([8, 12]),
            );
        }
        page.into()
    }

    fn reboot_main_page(&self) -> Element<'_, Message> {
        let conn = self.device.connection;
        let icon_size = self.wizard_list_icon(WIZARD_LIST_GLYPH_ICON_SIZE);
        let (label_size, _) =
            self.wizard_list_text(theme::text_size::BODY_MEDIUM, theme::text_size::BODY_SMALL);
        let row_height = self.wizard_list_row_height();
        let current_transport = self.t(self.connection_label_key()).to_string();
        // With nothing attached every row would repeat the same reason; the
        // context line above states it once.
        // While something runs, one line says why for all of them.
        let busy = self.reboot_busy_reason();
        let show_reasons = conn != ConnectionStatus::None && busy.is_none();
        let context = row![
            text(self.t("reboot_current_connection").to_string())
                .size(theme::text_size::BODY_SMALL)
                .style(muted_style),
            reboot_status_pill(current_transport.clone()),
        ]
        .spacing(8.0)
        .align_y(iced::Alignment::Center);

        let mut cards = column![].spacing(2.0).width(Length::Fill);
        for &target in RebootTarget::direct_targets() {
            let available = target.available_from(conn);
            let current = target.is_current_from(conn, self.device.fastboot_userspace);
            let enabled = available && !current && busy.is_none();
            let label = self.t(target.label_key()).to_string();
            let label_style = if enabled {
                on_surface_style
            } else {
                |t: &Theme| iced::widget::text::Style {
                    color: Some(with_alpha(pal_of(t).on_surface, 0.38)),
                }
            };
            let icon = if enabled {
                target.icon(icon_size)
            } else {
                reboot_disabled_icon(target, icon_size)
            };
            let label_text = text(label)
                .size(label_size)
                .style(label_style)
                .width(Length::Fill);
            let mut copy = column![label_text].width(Length::Fill).spacing(2);
            if !enabled && show_reasons {
                let reason = if current {
                    self.t("reboot_reason_current_state").to_string()
                } else {
                    tr_args!(
                        "reboot_reason_unavailable_in",
                        transport = current_transport.as_str()
                    )
                };
                copy = copy.push(
                    text(reason)
                        .size(theme::text_size::LABEL_SMALL)
                        .style(muted_style),
                );
            }
            let card_inner = container(
                row![container(icon).center_y(row_height - 16.0), copy]
                    .spacing(12)
                    .align_y(iced::Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill);
            let btn: Element<'_, Message> = if enabled {
                button(card_inner)
                    .on_press(Message::Reboot(RebootMsg::RebootRequest(target)))
                    .padding(0)
                    .width(Length::Fill)
                    .style(|t: &Theme, status| expressive_choice_style(t, status, false, false))
                    .into()
            } else {
                card_inner.into()
            };
            cards = cards.push(btn);
            if target == RebootTarget::System {
                cards = cards.push(
                    button(
                        row![
                            container(lucide_list_primary(icon::root_gki(), icon_size))
                                .center_y(row_height - 16.0),
                            text(self.t("reboot_by_slot").to_string())
                                .size(label_size)
                                .width(Length::Fill),
                            lucide_icon(icon::row_edit(), 16.0, |t| pal_of(t).on_surface_variant)
                        ]
                        .spacing(12)
                        .align_y(iced::Alignment::Center),
                    )
                    .padding([8, 12])
                    .width(Length::Fill)
                    .style(|t, status| expressive_choice_style(t, status, false, false))
                    .on_press(Message::ToggleRebootSlots),
                );
                cards = cards.push(container(widget::rule::horizontal(1)).padding([4, 12]));
            }
        }
        let busy_note = busy.map(|reason| {
            text(reason)
                .size(theme::text_size::BODY_SMALL)
                .style(muted_style)
        });
        column![container(context).padding([0, 12])]
            .push(busy_note)
            .push(cards)
            .spacing(10)
            .into()
    }

    pub(crate) fn reboot_menu(&self, left: f32, top: f32) -> Element<'_, Message> {
        let (page, top_padding) = if self.reboot_slot_page_open {
            (self.reboot_slot_page(), 12)
        } else {
            (self.reboot_main_page(), 18)
        };
        let card = container(page)
            .width(372)
            .padding(iced::Padding::new(12.0).top(top_padding))
            .style(|t: &Theme| {
                let p = pal_of(t);
                container::Style {
                    background: Some(p.surface_container_low.into()),
                    border: iced::Border {
                        width: 1.0,
                        color: p.outline_variant,
                        radius: theme::shape::XL.into(),
                    },
                    shadow: theme::elevation(3, theme::is_dark(t)),
                    ..Default::default()
                }
            });
        let reveal = self.popup_reveal.amount();
        let backdrop = widget::mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |t: &Theme| container::Style {
                    background: Some(with_alpha(pal_of(t).scrim, 0.18 * reveal).into()),
                    ..Default::default()
                }),
        )
        .on_press(Message::RebootMenu(false));
        let anchor = (SIDEBAR_RAIL_WIDTH - POWER_BUTTON_SIZE) / 2.0;
        let menu = column![self.power_button(true), widget::opaque(card)]
            .spacing(10.0 * reveal)
            .padding(
                iced::Padding::default()
                    .left(left + anchor)
                    .top(top + NAV_LIST_PADDING),
            );
        widget::opaque(widget::stack![backdrop, menu])
    }

    /// M3 confirm dialog for the Reboot panel.
    pub(crate) fn reboot_confirm_popup(&self, target: RebootTarget) -> Element<'_, Message> {
        let short = self.t(target.short_name_key()).to_string();
        let title = if target == RebootTarget::Edl {
            self.t("reboot_confirm_edl_title").to_string()
        } else {
            tr_args!("reboot_confirm_title", target = short.as_str())
        };
        let header: Element<'_, Message> = text(title)
            .size(theme::text_size::DIALOG_HEADLINE)
            .line_height(32.0 / 24.0)
            .into();
        let source = self.t(self.connection_label_key());
        let source = if matches!(target, RebootTarget::Slot(_)) && !self.device.slot.is_empty() {
            format!(
                "{} ({})",
                source,
                self.device
                    .slot
                    .trim_start_matches('_')
                    .to_ascii_uppercase()
            )
        } else {
            source.to_string()
        };
        let source = if matches!(target, RebootTarget::Slot(_))
            && self.device.connection == ConnectionStatus::Adb
        {
            format!("{source} \u{2192} {}", self.t("conn_fastboot"))
        } else {
            source
        };
        let transition = format!("{source} \u{2192} {short}");
        let dash = "\u{2014}";
        let device_name = if self.device.market_name.is_empty() {
            dash
        } else {
            self.device.market_name.as_str()
        };
        let device_model = if self.device.model.is_empty() {
            dash
        } else {
            self.device.model.as_str()
        };
        let definition = column![
            reboot_definition_row(self.t("reboot_confirm_transition").to_string(), transition,),
            iced::widget::rule::horizontal(1).style(shell_rule_style),
            reboot_definition_row(
                self.t("dash_device").to_string(),
                format!("{device_name} \u{b7} {device_model}"),
            ),
        ]
        .spacing(0)
        .width(Length::Fill);
        let body: Element<'_, Message> =
            if matches!(target, RebootTarget::Edl | RebootTarget::Slot(_)) {
                let (warning_title, warning_body) = if target == RebootTarget::Edl {
                    (
                        self.t("reboot_confirm_warning_title"),
                        self.t("reboot_confirm_warning_body"),
                    )
                } else {
                    (
                        self.t("banner_warning_title"),
                        self.t("reboot_slot_warning"),
                    )
                };
                let warning = self.message_banner(
                    BannerSeverity::Warning,
                    icon::banner_warning(),
                    warning_title.to_string(),
                    text(warning_body.to_string())
                        .size(theme::text_size::BODY_MEDIUM)
                        .line_height(iced::widget::text::LineHeight::Absolute(20.0.into()))
                        .style(warning_container_text_style)
                        .width(Length::Fill)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                );
                column![definition, warning]
                    .spacing(14.0)
                    .width(Length::Fill)
                    .into()
            } else {
                definition.into()
            };
        let footer: Element<'_, Message> = row![
            Space::new().width(Length::Fill),
            m3_outlined_button(self.t("btn_cancel").to_string())
                .on_press(Message::Reboot(RebootMsg::RebootDismiss)),
            {
                // Mid-popup disconnect → drop the on_press so the confirm
                // button cannot fire a worker on a vanished transport.
                let mut b = m3_filled_button(self.t("btn_reboot_confirm").to_string());
                if target.available_from(self.device.connection)
                    && !target
                        .is_current_from(self.device.connection, self.device.fastboot_userspace)
                {
                    b = b.on_press(Message::Reboot(RebootMsg::RebootConfirm));
                }
                b
            },
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .into();
        m3_dialog(dialog_sections(
            header,
            body,
            footer,
            theme::DIALOG_WIDTH_SM,
            false,
        ))
    }

    /// Modeless ADB/Fastboot-to-EDL wait dialog. Closing it only hides this
    /// surface; the tracked blocking operation continues until port detection
    /// completes or times out.
    pub(crate) fn reboot_wait_popup(&self) -> Element<'_, Message> {
        let header: Element<'_, Message> = column![
            text(self.t("reboot_wait_title").to_string())
                .size(theme::text_size::DIALOG_HEADLINE)
                .line_height(32.0 / 24.0),
            text(self.t("reboot_wait_body").to_string())
                .size(theme::text_size::BODY_SMALL)
                .style(muted_style)
                .width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        ]
        .spacing(3)
        .width(Length::Fill)
        .into();
        let elapsed = format_reboot_wait_elapsed(self.operation.elapsed());
        let body: Element<'_, Message> = column![
            reboot_wait_checklist_row(
                self.t("reboot_wait_command_sent").to_string(),
                self.t("reboot_wait_complete").to_string(),
                true,
            ),
            reboot_wait_checklist_row(
                self.t("reboot_wait_detect_port").to_string(),
                tr_args!("reboot_wait_status", elapsed = elapsed),
                false,
            ),
        ]
        .spacing(0)
        .width(Length::Fill)
        .into();
        let footer: Element<'_, Message> = row![
            text(self.t("reboot_wait_hint").to_string())
                .size(theme::text_size::BODY_SMALL)
                .style(muted_style)
                .width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            m3_outlined_button(self.t("btn_close").to_string())
                .on_press(Message::RebootWaitDismiss),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .width(Length::Fill)
        .into();

        m3_dialog_modeless(dialog_sections(
            header,
            body,
            footer,
            theme::DIALOG_WIDTH_SM,
            false,
        ))
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[test]
    fn power_menu_keeps_the_page_and_hands_off_to_confirmation() {
        let mut app = App {
            current_view: View::Settings,
            ..App::default()
        };
        app.device.connection = ConnectionStatus::Adb;
        drop(app.update(Message::RebootMenu(true)));
        assert!(app.reboot_menu_open && app.blocking_popup_open());
        drop(app.update(Message::RebootMenu(false)));
        assert!(!app.reboot_menu_open);
        drop(app.update(Message::Navigate(View::Reboot)));
        assert!(app.reboot_menu_open);
        drop(app.update(Message::Reboot(RebootMsg::RebootRequest(
            RebootTarget::Recovery,
        ))));
        assert!(!app.reboot_menu_open);
        assert_eq!(app.reboot_confirm_target, Some(RebootTarget::Recovery));
        assert!(!app.operation.is_running());
        drop(app.update(Message::Reboot(RebootMsg::RebootDismiss)));
        assert_eq!(app.current_view, View::Settings);
        assert!(!app.blocking_popup_open());
    }

    #[test]
    fn result_page_actions_are_disabled_with_the_busy_reason_during_mirroring() {
        let mut app = App::default();
        let actions = [
            Message::StartOver,
            Message::Adv(AdvMsg::AdvWizOpenOutputFolder),
            Message::Adv(AdvMsg::AdvWizOpen(AdvAction::ImageInfo)),
            Message::Adv(AdvMsg::AdvAblExportCsv),
        ];
        for action in &actions {
            let (press, hint) = app.result_action(action.clone());
            assert!(press.is_some() && hint.is_none(), "{action:?}");
        }
        app.begin_silent_op(View::Mirror);
        for action in actions {
            let (press, hint) = app.result_action(action);
            assert!(press.is_none());
            assert_eq!(hint, Some(app.t("tools_reason_busy").to_string()));
        }
        // Navigation is let through, so it stays enabled.
        let (press, _) = app.result_action(Message::Navigate(View::Dashboard));
        assert!(press.is_some());
    }

    #[test]
    fn a_running_operation_disables_the_reboot_cards_with_the_busy_reason() {
        let mut app = App::default();
        assert_eq!(app.reboot_busy_reason(), None);
        app.begin_silent_op(View::Mirror);
        assert_eq!(
            app.reboot_busy_reason(),
            Some(app.t("tools_reason_busy").to_string())
        );
    }
}
