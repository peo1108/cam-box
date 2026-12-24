//! Setup page view and its confirm dialog.

use super::apps::{apps_note, tools_checkbox};
use super::settings::settings_segmented_control;
use crate::*;
use iced::widget::{self, Space, column, container, row, scrollable, text};
use iced::{Element, Length, Theme};

const SETUP_BLOAT_HEIGHT: f32 = 72.0;
const SETUP_DETAIL_INDENT: f32 = 30.0;

pub(crate) fn setup_outcome_text(outcome: &StepOutcome) -> String {
    match outcome {
        StepOutcome::Done(detail) if detail.trim().is_empty() => {
            without_colon(&tr_args!("setup_result_done", detail = "")).to_string()
        }
        StepOutcome::Done(detail) => tr_args!("setup_result_done", detail = detail),
        StepOutcome::Failed(why) => tr_args!("apps_result_failed", reason = why),
        StepOutcome::NotRun => ltbox_core::i18n::tr("apps_result_not_run"),
    }
}

/// A label that leads into a detail, when there is none.
fn without_colon(label: &str) -> &str {
    label.trim_end().trim_end_matches([':', '：']).trim_end()
}

fn setup_error<'a>(copy: String) -> Element<'a, Message> {
    text(copy)
        .size(theme::text_size::BODY_SMALL)
        .width(Length::Fill)
        .wrapping(widget::text::Wrapping::WordOrGlyph)
        .style(|t: &Theme| widget::text::Style {
            color: Some(pal_of(t).error),
        })
        .into()
}

impl App {
    pub(crate) fn view_setup(&self) -> Element<'_, Message> {
        let state = &self.setup;
        // The choices are fixed while anything runs; a change would be dropped.
        let idle = !self.operation.is_running();
        let block = self.setup_block_reason();
        let ready = block.is_none();

        let mut body = column![].spacing(14).padding([16, 28]).width(Length::Fill);
        for step in SETUP_STEPS {
            body = body.push(self.setup_step(step, idle, ready));
        }

        let mut footer = column![widget::rule::horizontal(1).style(shell_rule_style)]
            .spacing(8)
            .padding([0, 28]);
        if self.operation.view() == Some(View::Setup) {
            let line = self.setup_footer_line();
            footer = footer.push(
                text(self.t("status_working").to_string())
                    .size(theme::text_size::BODY_MEDIUM)
                    .font(theme::emphasis::medium()),
            );
            if let Some(line) = line {
                footer = footer.push(apps_note(line.to_string()));
            }
            if !state.probing {
                footer = footer.push(apps_note(self.t("busy_no_cancel").to_string()));
            }
        } else if let Some(reason) = block {
            footer = footer.push(apps_note(reason));
        }
        let run = m3_filled_button(self.t("setup_run_selected").to_string()).on_press_maybe(
            (ready && state.can_run(&state.ticked))
                .then_some(Message::Setup(SetupMsg::Request(None))),
        );
        footer = footer.push(row![Space::new().width(Length::Fill), run]);

        column![
            large_top_app_bar(self.t("nav_setup").to_string(), None),
            scrollable(body)
                .style(m3_scrollable_style)
                .height(Length::Fill),
            container(footer).padding(iced::Padding {
                bottom: 16.0,
                ..iced::Padding::ZERO
            }),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn setup_step(&self, step: SetupStep, idle: bool, ready: bool) -> Element<'_, Message> {
        let state = &self.setup;
        let runnable = ready && state.can_run(&[step].into());
        let header = row![
            tools_checkbox(
                self.t(setup_step_key(step)).to_string(),
                state.ticked.contains(&step),
                idle,
                move |_| Message::Setup(SetupMsg::Toggle(step)),
            ),
            Space::new().width(Length::Fill),
            m3_outlined_button(self.t("setup_run_one").to_string())
                .on_press_maybe(runnable.then_some(Message::Setup(SetupMsg::Request(Some(step)))),),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);

        let mut detail = column![].spacing(6).width(Length::Fill);
        match step {
            SetupStep::Debloat => detail = detail.push(self.setup_bloat_list()),
            SetupStep::Refresh => {
                let rates: &[u16] = if state.rates.is_empty() {
                    &SETUP_RATES
                } else {
                    &state.rates
                };
                let options = rates
                    .iter()
                    .map(|&hz| {
                        (
                            format!("{hz} Hz"),
                            hz == state.effective_rate(),
                            Message::Setup(SetupMsg::Rate(hz)),
                        )
                    })
                    .collect();
                detail =
                    detail
                        .push(settings_segmented_control(options, idle))
                        .push(tools_checkbox(
                            self.t("setup_lock_rate").to_string(),
                            state.lock_refresh,
                            idle,
                            |on| Message::Setup(SetupMsg::Lock(on)),
                        ));
            }
            SetupStep::Language => detail = self.setup_language(detail, idle),
            SetupStep::Time | SetupStep::Play | SetupStep::Laban => {}
        }
        if let Some(outcome) = state.outcomes.get(&step) {
            let copy = setup_outcome_text(outcome);
            detail = detail.push(if matches!(outcome, StepOutcome::Failed(_)) {
                setup_error(copy)
            } else {
                apps_note(copy)
            });
        }
        if step == SetupStep::Play && state.play_reminder() {
            detail = detail.push(
                text(self.t("setup_play_enable_services").to_string())
                    .size(theme::text_size::BODY_SMALL)
                    .font(theme::emphasis::medium())
                    .width(Length::Fill),
            );
        }

        column![
            header,
            container(detail).padding(iced::Padding {
                left: SETUP_DETAIL_INDENT,
                ..iced::Padding::ZERO
            }),
        ]
        .spacing(6)
        .into()
    }

    /// The log line under "Working" while the page's operation runs.
    pub(crate) fn setup_footer_line(&self) -> Option<&str> {
        // A probe logs nothing; the last line is from earlier work.
        if self.setup.probing {
            return None;
        }
        // What to press on the tablet stays until the next line of the run
        // itself, whatever else is logged meanwhile.
        let press = ltbox_core::i18n::tr("setup_laban_press_install");
        self.log_lines
            .iter()
            .rev()
            .find(|line| line.starts_with("[Setup] "))
            .filter(|line| line.ends_with(&press))
            .map(String::as_str)
            .or_else(|| self.log_history.progress_line())
            .or_else(|| self.log_lines.last().map(String::as_str))
    }

    /// What stands in the junk-app area instead of a list.
    pub(crate) fn setup_bloat_note(&self) -> Option<String> {
        let key = match &self.setup.bloat {
            None | Some(Err(_)) if self.setup.probing => "setup_bloat_reading",
            None => "setup_bloat_unread",
            Some(_) => return None,
        };
        Some(self.t(key).to_string())
    }

    pub(crate) fn setup_locale_reason(&self) -> Option<String> {
        (self.setup.locale == SetupLocale::Custom && self.setup.locale_error())
            .then(|| self.t("setup_locale_rule").to_string())
    }

    pub(crate) fn setup_confirm_note(&self, confirm: &SetupConfirm) -> Option<String> {
        confirm
            .steps
            .contains(&SetupStep::Language)
            .then(|| self.t("setup_restart_note").to_string())
    }

    /// Whether the junk step takes an app that cannot be restored.
    pub(crate) fn setup_no_restore_note(&self, confirm: &SetupConfirm) -> Option<String> {
        (confirm.steps.contains(&SetupStep::Debloat) && self.setup.user_bloat)
            .then(|| self.t("apps_confirm_no_restore").to_string())
    }

    fn setup_bloat_list(&self) -> Element<'_, Message> {
        if let Some(note) = self.setup_bloat_note() {
            return apps_note(note);
        }
        match &self.setup.bloat {
            None => Space::new().into(),
            Some(Err(error)) => setup_error(error.clone()),
            Some(Ok(names)) if names.is_empty() => {
                apps_note(self.t("setup_bloat_none").to_string())
            }
            Some(Ok(names)) => column![
                apps_note(tr_args!("setup_bloat_count", count = names.len())),
                container(
                    scrollable(apps_note(
                        names
                            .iter()
                            .map(|app| app.shown.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
                    .style(m3_scrollable_style)
                    .width(Length::Fill),
                )
                .max_height(SETUP_BLOAT_HEIGHT),
            ]
            .spacing(2)
            .into(),
        }
    }

    fn setup_language<'a>(
        &'a self,
        detail: widget::Column<'a, Message>,
        idle: bool,
    ) -> widget::Column<'a, Message> {
        let state = &self.setup;
        let options = SETUP_LOCALES
            .iter()
            .map(|&(tag, key)| (key, SetupLocale::Preset(tag)))
            .chain([("setup_locale_custom", SetupLocale::Custom)])
            .map(|(key, locale)| {
                (
                    self.t(key).to_string(),
                    state.locale == locale,
                    Message::Setup(SetupMsg::Locale(locale)),
                )
            })
            .collect();
        let mut detail = detail.push(settings_segmented_control(options, idle));
        if state.locale == SetupLocale::Custom {
            let input = widget::text_input("vi-VN,en-US", &state.custom_locale)
                .on_input_maybe(idle.then_some(|tag| Message::Setup(SetupMsg::CustomLocale(tag))))
                .on_submit(Message::Noop)
                .padding([8, 12])
                .size(theme::text_size::BODY_MEDIUM)
                .style(m3_text_input_style);
            detail = detail.push(input);
            if let Some(reason) = self.setup_locale_reason() {
                detail = detail.push(setup_error(reason));
            }
        }
        detail.push(tools_checkbox(
            self.t("setup_persist_locale").to_string(),
            state.persist_locale,
            idle,
            |on| Message::Setup(SetupMsg::PersistLocale(on)),
        ))
    }

    pub(crate) fn setup_confirm_popup<'a>(
        &'a self,
        confirm: &'a SetupConfirm,
    ) -> Element<'a, Message> {
        let header: Element<'_, Message> = text(self.t("setup_confirm_title").to_string())
            .size(theme::text_size::DIALOG_HEADLINE)
            .line_height(32.0 / 24.0)
            .into();
        let mut body = column![].spacing(6).width(Length::Fill);
        for (index, &step) in confirm.steps.iter().enumerate() {
            let mut line = format!("{}. {}", index + 1, self.t(setup_step_key(step)));
            match step {
                SetupStep::Refresh => {
                    line = format!("{line}: {} Hz", self.setup.effective_rate());
                }
                SetupStep::Language => line = format!("{line}: {}", self.setup.locale_tag()),
                _ => {}
            }
            body = body.push(
                text(line)
                    .size(theme::text_size::BODY_MEDIUM)
                    .width(Length::Fill),
            );
        }
        if let Some(note) = self.setup_confirm_note(confirm) {
            body = body.push(apps_note(note));
        }
        if let Some(note) = self.setup_no_restore_note(confirm) {
            body = body.push(apps_note(note));
        }
        let ready = self.setup_block_reason().is_none();
        let footer: Element<'_, Message> = row![
            Space::new().width(Length::Fill),
            m3_outlined_button(self.t("btn_cancel").to_string())
                .on_press(Message::Setup(SetupMsg::Dismiss)),
            m3_filled_button(self.t("btn_start").to_string())
                .on_press_maybe(ready.then_some(Message::Setup(SetupMsg::Confirm))),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_done_step_with_nothing_to_add_ends_without_a_colon() {
        for &language in LANGUAGES {
            let label = Translations::load(language)
                .t("setup_result_done")
                .replace("{detail}", "");
            let text = without_colon(&label);
            assert!(!text.is_empty());
            assert!(!text.ends_with([':', '：']), "{text:?}");
            assert_eq!(text, text.trim_end());
        }
    }
}
