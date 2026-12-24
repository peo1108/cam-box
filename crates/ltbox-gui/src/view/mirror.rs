//! Mirror page view: the options, or the running session.

use super::settings::even_segmented_control;
use crate::focus_button;
use crate::*;
use iced::widget::{self, column, container, row, scrollable, text};
use iced::{Element, Length, Theme};

const MIRROR_LABEL_WIDTH: f32 = 112.0;
/// Holds the longest label in a quarter of it, in every language.
const MIRROR_CHOICES_WIDTH: f32 = 500.0;

fn mirror_choices<T: Copy + PartialEq>(
    label: String,
    values: &[T],
    selected: T,
    enabled: bool,
    name: impl Fn(T) -> String,
    message: fn(T) -> MirrorMsg,
) -> Element<'static, Message> {
    let options = values
        .iter()
        .map(|&value| {
            (
                name(value),
                value == selected,
                Message::Mirror(message(value)),
            )
        })
        .collect();
    row![
        text(label)
            .size(theme::text_size::BODY_MEDIUM)
            .width(MIRROR_LABEL_WIDTH),
        // The outer container fills the row; a row forces its full width on the
        // child itself, past any maximum.
        container(
            container(even_segmented_control(options, enabled)).max_width(MIRROR_CHOICES_WIDTH)
        )
        .width(Length::Fill),
    ]
    .spacing(12)
    .align_y(iced::Alignment::Center)
    .into()
}

fn mirror_copy<'a>(copy: String) -> widget::Text<'a> {
    text(copy)
        .size(theme::text_size::BODY_SMALL)
        .width(Length::Fill)
        .wrapping(widget::text::Wrapping::WordOrGlyph)
}

impl App {
    pub(crate) fn view_mirror(&self) -> Element<'_, Message> {
        // While a session runs the choices show what it was started with.
        let enabled = self.mirror_options_enabled();
        let running = self.mirror.stop.is_some();
        let options = &self.mirror.options;
        let original = self.t("mirror_size_original");
        let unlimited = self.t("mirror_fps_unlimited");

        let mut body = column![
            mirror_choices(
                self.t("mirror_size").to_string(),
                &MIRROR_SIZES,
                options.max_size,
                enabled,
                |size| size.map_or_else(|| original.to_string(), |px| px.to_string()),
                MirrorMsg::Size,
            ),
            mirror_choices(
                self.t("mirror_bitrate").to_string(),
                &MIRROR_BITRATES,
                options.bitrate_mbps,
                enabled,
                |mbps| format!("{mbps} Mbps"),
                MirrorMsg::Bitrate,
            ),
            mirror_choices(
                self.t("mirror_fps").to_string(),
                &MIRROR_FPS,
                options.max_fps,
                enabled,
                |fps| fps.map_or_else(|| unlimited.to_string(), |fps| fps.to_string()),
                MirrorMsg::Fps,
            ),
        ]
        .spacing(10)
        .padding([16, 28])
        .width(Length::Fill);

        let mut options_copy = options.clone();
        for toggle in MirrorToggle::ALL {
            let on = *toggle.value(&mut options_copy);
            let message = move |value| Message::Mirror(MirrorMsg::Toggle(toggle, value));
            let checkbox = widget::checkbox(on)
                .label(self.t(toggle.label_key()))
                .text_size(theme::text_size::BODY_SMALL)
                .style(m3_checkbox_style)
                .on_toggle_maybe(enabled.then_some(message));
            body = body.push(focus_button::actionable(
                checkbox,
                enabled.then(|| message(!on)),
            ));
        }
        body = body.push(widget::rule::horizontal(1).style(shell_rule_style));
        body = if running {
            self.mirror_session_section(body)
        } else {
            self.mirror_start_section(body)
        };

        column![
            large_top_app_bar(self.t("nav_mirror").to_string(), None),
            scrollable(body)
                .style(m3_scrollable_style)
                .height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn mirror_start_section<'a>(
        &'a self,
        mut body: widget::Column<'a, Message>,
    ) -> widget::Column<'a, Message> {
        let block = self.mirror_block_reason();
        let start = m3_filled_button(self.t("mirror_start").to_string())
            .on_press_maybe(block.is_none().then_some(Message::Mirror(MirrorMsg::Start)));
        body = body.push(mirror_copy(self.t("mirror_note").to_string()).style(muted_style));
        if let Some(reason) = block {
            body = body.push(mirror_copy(reason).style(muted_style));
        }
        body = body.push(start);
        if let Some(error) = &self.mirror.error {
            body = body.push(
                mirror_copy(error.clone()).style(|t: &Theme| widget::text::Style {
                    color: Some(pal_of(t).error),
                }),
            );
        }
        body
    }

    fn mirror_session_section<'a>(
        &'a self,
        body: widget::Column<'a, Message>,
    ) -> widget::Column<'a, Message> {
        let stopping = self
            .mirror
            .stop
            .as_ref()
            .is_some_and(|stop| stop.load(std::sync::atomic::Ordering::Relaxed));
        let state = if stopping {
            Some(MirrorState::Closing)
        } else {
            self.mirror.state
        };
        let mut status = column![
            text(self.t(mirror_state_key(state)).to_string())
                .size(theme::text_size::BODY_MEDIUM)
                .font(theme::emphasis::medium())
        ]
        .spacing(4);
        // The first use downloads scrcpy before there is a state.
        if state.is_none()
            && let Some(progress) = self.log_history.progress_line()
        {
            status = status.push(mirror_copy(progress.to_string()).style(muted_style));
        }
        let close = m3_filled_button(self.t("btn_close").to_string())
            .on_press_maybe((!stopping).then_some(Message::Mirror(MirrorMsg::Stop)));
        body.push(container(status).width(Length::Fill)).push(close)
    }
}
