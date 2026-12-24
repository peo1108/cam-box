//! Short UI transitions and a determinate progress track. No device timers here.
use crate::*;
use iced::{Point, Rectangle, Renderer, Size, mouse, widget::canvas, window};
use std::time::{Duration, Instant};

pub(crate) fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

#[derive(Default)]
pub(crate) struct Reveal(Option<Instant>);
impl Reveal {
    pub(crate) fn start(&mut self) {
        self.0 = (!theme_detect::reduced_motion()).then(Instant::now);
    }
    pub(crate) fn amount(&self) -> f32 {
        self.0
            .map_or(1.0, |start| ease(start.elapsed().as_secs_f32() / 0.18))
    }
}

struct Track {
    value: f32,
    busy: bool,
    error: bool,
}
#[derive(Default)]
struct TrackState {
    from: f32,
    to: f32,
    shown: f32,
    start: Option<Instant>,
}
impl canvas::Program<Message> for Track {
    type State = TrackState;
    fn update(
        &self,
        state: &mut TrackState,
        event: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let canvas::Event::Window(window::Event::RedrawRequested(now)) = event else {
            return None;
        };
        if self.error
            || theme_detect::reduced_motion()
            || state.start.is_none()
            || self.value < state.to
        {
            state.shown = self.value;
            state.from = self.value;
            state.to = self.value;
            state.start = Some(*now);
            return None;
        }
        if state.to != self.value {
            state.start = Some(*now);
            state.from = state.shown;
            state.to = self.value;
        }
        let f = now.saturating_duration_since(state.start?).as_secs_f32() / 0.22;
        state.shown = state.from + (state.to - state.from) * ease(f);
        (f < 1.0 && state.from != state.to)
            .then(|| canvas::Action::request_redraw_at(*now + Duration::from_millis(16)))
    }
    fn draw(
        &self,
        state: &TrackState,
        renderer: &Renderer,
        t: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let p = pal_of(t);
        let color = if self.error {
            p.error
        } else if self.busy {
            p.primary
        } else {
            p.success
        };
        for (amount, paint) in [(1.0, p.surface_container_highest), (state.shown, color)] {
            let w = bounds.width * amount;
            if w > 0.0 {
                frame.fill(
                    &canvas::Path::rounded_rectangle(
                        Point::ORIGIN,
                        Size::new(w, bounds.height),
                        (w.min(bounds.height) * 0.5).into(),
                    ),
                    paint,
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

pub(crate) fn progress(
    value: f32,
    busy: bool,
    error: bool,
    firmware: bool,
) -> Element<'static, Message> {
    canvas::Canvas::new(Track {
        value: value.clamp(0.0, 1.0),
        busy,
        error,
    })
    .width(Length::Fill)
    .height(if firmware { 10.0 } else { 6.0 })
    .into()
}

struct Success;
impl canvas::Program<Message> for Success {
    type State = Option<Instant>;
    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let canvas::Event::Window(window::Event::RedrawRequested(now)) = event else {
            return None;
        };
        if theme_detect::reduced_motion() {
            return None;
        }
        let start = state.get_or_insert(*now);
        (now.saturating_duration_since(*start).as_millis() < 280)
            .then(|| canvas::Action::request_redraw_at(*now + Duration::from_millis(16)))
    }
    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        t: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let p = pal_of(t);
        let phase = state.map_or(1.0, |start| ease(start.elapsed().as_secs_f32() / 0.28));
        frame.fill(
            &canvas::Path::circle(Point::new(bounds.width / 2.0, bounds.height / 2.0), 11.0),
            p.success,
        );
        let path = canvas::Path::new(|b| {
            b.move_to(Point::new(6.5, 12.0));
            let a = (phase * 3.0).min(1.0);
            b.line_to(Point::new(6.5 + 3.7 * a, 12.0 + 3.7 * a));
            if phase > 1.0 / 3.0 {
                let x = (phase * 1.5 - 0.5) * 7.4;
                b.line_to(Point::new(10.2 + x, 15.7 - x));
            }
        });
        frame.stroke(
            &path,
            canvas::Stroke::default()
                .with_color(p.on_success)
                .with_width(2.0),
        );
        vec![frame.into_geometry()]
    }
}
pub(crate) fn success_tick() -> Element<'static, Message> {
    canvas::Canvas::new(Success).width(24).height(24).into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn easing_stays_inside_track() {
        assert_eq!(super::ease(-0.1), 0.0);
        assert_eq!(super::ease(1.1), 1.0);
        assert!(super::ease(0.25) < super::ease(0.75));
    }
}
