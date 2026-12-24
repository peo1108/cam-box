//! Selectable, read-only operation transcript shared by the dashboard and wizards.
use crate::focus_button::button;
use crate::*;
use iced::advanced::text::{Highlighter, highlighter::Format};
use iced::widget::{self, Space, column, container, row, text};
use iced::{Element, Length, Theme};

use crate::log_messages::{Tone, tone};

// Highlight a single range per line so selection across lines stays native.
pub(super) struct LogColors(usize);
impl Highlighter for LogColors {
    type Settings = ();
    type Highlight = Tone;
    type Iterator<'a> = std::option::IntoIter<(std::ops::Range<usize>, Tone)>;
    fn new(_: &()) -> Self {
        Self(0)
    }
    fn update(&mut self, _: &()) {
        self.0 = 0;
    }
    fn change_line(&mut self, line: usize) {
        self.0 = self.0.min(line);
    }
    fn current_line(&self) -> usize {
        self.0
    }
    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        self.0 += 1;
        tone(line).map(|level| (0..line.len(), level)).into_iter()
    }
}

pub(super) fn format_log(level: &Tone, t: &Theme) -> Format<iced::Font> {
    let p = pal_of(t);
    let color = match level {
        Tone::Error => p.error,
        Tone::Warning => {
            if theme::is_dark(t) {
                iced::color!(0xffc266)
            } else {
                iced::color!(0x925100)
            }
        }
        Tone::Success => p.success,
        Tone::Section => p.primary,
    };
    Format {
        color: Some(color),
        font: None,
    }
}

fn tool(
    glyph: widget::Text<'static, Theme, iced::Renderer>,
    label: String,
    msg: Message,
) -> Element<'static, Message> {
    widget::tooltip(
        button(
            container(lucide_icon(glyph, 16.0, |t| pal_of(t).on_surface_variant))
                .center_x(32)
                .center_y(32),
        )
        .padding(0)
        .style(m3_standard_icon_button_style)
        .on_press(msg),
        container(text(label).size(12))
            .padding([6, 10])
            .style(|t| theme::tooltip_style(t, theme::shape::SM)),
        widget::tooltip::Position::Top,
    )
    .gap(4)
    .into()
}

impl App {
    pub(super) fn terminal_editor(&self) -> Element<'_, Message> {
        widget::text_editor(&self.log_editor)
            .on_action(Message::LogEditorAction)
            .highlight_with::<LogColors>((), format_log)
            .font(theme::mono_font())
            .size(12)
            .line_height(1.5)
            .padding([10, 16])
            .height(Length::Fill)
            .style(m3_log_text_editor_style)
            .into()
    }

    pub(super) fn log_copy_button(&self) -> Element<'static, Message> {
        let selected = if self.image_info_exec_active() {
            self.image_info_log_editor.cursor().selection.is_some()
        } else {
            self.log_selected()
        };
        let key = if selected {
            "terminal_copy_selection"
        } else {
            "terminal_copy_all"
        };
        tool(
            icon::action_copy(),
            self.t(key).to_string(),
            Message::CopyLog,
        )
    }

    pub(super) fn terminal_card(&self, dashboard: bool) -> Element<'_, Message> {
        let folded = self.log_collapsed;
        let arrow = if folded {
            icon::row_edit()
        } else {
            icon::log_fold()
        };
        let title = button(
            row![
                lucide_icon(icon::reboot_bootloader(), 17.0, |t| pal_of(t).primary),
                text(self.t("dash_log").to_string())
                    .size(13)
                    .font(theme::emphasis::medium()),
                lucide_icon(arrow, 14.0, |t| pal_of(t).on_surface_variant),
                Space::new().width(Length::Fill)
            ]
            .align_y(iced::Alignment::Center)
            .spacing(8),
        )
        .padding([6, 8])
        .width(Length::Fill)
        .style(m3_standard_icon_button_style)
        .on_press(Message::ToggleTerminal);
        let mut header = row![title].spacing(2).align_y(iced::Alignment::Center);
        if self.log_selected() {
            header = header.push(tool(
                icon::log_latest(),
                self.t("terminal_latest").to_string(),
                Message::FollowLog,
            ));
        }
        header = header.push(self.log_copy_button()).push(tool(
            icon::fab_save_log(),
            self.t("btn_save").to_string(),
            Message::SaveLog,
        ));
        if dashboard {
            header = header.push(tool(
                icon::settings_clear(),
                self.t("btn_clear").to_string(),
                Message::ClearLog,
            ));
        }
        let mut body = column![container(header).padding([5, 8]).width(Length::Fill)];
        if !folded {
            body = body
                .push(widget::rule::horizontal(1).style(shell_rule_style))
                .push(self.terminal_editor());
        }
        container(body)
            .width(Length::Fill)
            .height(if folded { Length::Shrink } else { Length::Fill })
            .style(|t| theme::surface_card_style(t, theme::SurfaceLevel::Default, theme::shape::MD))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognizes_messages_without_treating_zero_errors_as_failure() {
        assert_eq!(tone("Lỗi: USB"), Some(Tone::Error));
        assert_eq!(tone("[Native] write FAILED"), Some(Tone::Error));
        assert_eq!(tone("[ADB] Cảnh báo: retry"), Some(Tone::Warning));
        assert_eq!(tone("Đã flash thành công"), Some(Tone::Success));
        assert_eq!(tone("0 errors"), None);
        assert_eq!(tone("error: 0"), None);
        assert_eq!(tone("[Fastboot] product TB323FU"), None);
    }
    #[test]
    fn live_selection_survives_updates_and_copy_falls_back_to_session() {
        use widget::text_editor::Action;
        let mut app = App::default();
        app.log_push("first");
        app.refresh_terminal();
        drop(app.update(Message::LogEditorAction(Action::SelectAll)));
        let selection = app.log_editor.text();
        app.log_push("second");
        app.refresh_terminal();
        assert_eq!(app.log_copy_text(), selection);
        assert!(app.log_dirty);
        drop(app.update(Message::FollowLog));
        assert!(!app.log_selected());
        assert!(app.log_copy_text().ends_with("second"));
        assert!(app.log_editor.text().ends_with("second"));
        drop(app.update(Message::ToggleTerminal));
        assert!(app.log_collapsed);
        drop(app.update(Message::ToggleTerminal));
        assert!(!app.log_collapsed);
    }
}
