//! The paint, pointer boundary and item widths share one curve in rail-local pixels.
use crate::*;
use iced::{Point, Rectangle, Renderer, Theme, mouse, widget::canvas};

const RADIUS: f32 = 250.0;
const REACH: f32 = 136.0;
pub(crate) const WIDTH: f32 = SIDEBAR_RAIL_WIDTH + REACH + 16.0;
/// Room for the power, quick search and pin buttons at the crest of the wave.
pub(crate) const TOOLS_WIDTH: f32 = 204.0;
pub(crate) const TOOLS_Y: f32 = NAV_LIST_PADDING + POWER_BUTTON_SIZE * 0.5;

#[derive(Clone, Copy)]
pub(crate) struct Wave {
    pub center: f32,
    pub amount: f32,
}

impl Wave {
    // Smooth at both the crest and the join with the straight rail.
    fn profile(self, distance: f32) -> f32 {
        let t = (distance / RADIUS).min(1.0);
        self.amount.clamp(0.0, 1.0) * (1.0 - t * t).powi(3)
    }

    fn edge(self, y: f32) -> f32 {
        SIDEBAR_RAIL_WIDTH + REACH * self.profile((y - self.center).abs())
    }

    // Fit the whole button, including its farthest corner, inside the curve.
    pub fn span(self, y: f32, height: f32) -> f32 {
        SIDEBAR_RAIL_WIDTH + REACH * self.profile((y - self.center).abs() + height * 0.5)
    }

    pub fn lift(self, y: f32) -> f32 {
        let t = ((y - self.center) / 94.0).clamp(-1.0, 1.0);
        self.amount.clamp(0.0, 1.0) * (1.0 - t * t).powi(3)
    }

    pub fn pointer(self, pos: Point) -> Message {
        let end = nav_list_height(NAV_SECTIONS);
        if pos.x > self.edge(pos.y) || pos.y > end {
            return Message::SidebarHoverExit;
        }
        Message::SidebarHover(
            pos.y
                .clamp(TOOLS_Y, end - NAV_LIST_PADDING - NAV_BTN_HEIGHT * 0.5),
        )
    }

    fn covers(self, bounds: Rectangle, cursor: mouse::Cursor) -> bool {
        cursor
            .position_in(bounds)
            .is_some_and(|p| p.x <= self.edge(p.y))
    }
}

impl canvas::Program<Message> for Wave {
    type State = ();

    fn mouse_interaction(
        &self,
        _: &(),
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.covers(bounds, cursor) {
            mouse::Interaction::Idle
        } else {
            mouse::Interaction::None
        }
    }

    fn update(
        &self,
        _: &mut (),
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        // Stop clicks through the visible wave. Transparent corners belong to the page.
        if matches!(
            event,
            canvas::Event::Mouse(
                mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }
            )
        ) && self.covers(bounds, cursor)
        {
            return Some(canvas::Action::capture());
        }
        None
    }

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let p = pal_of(theme);
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let h = bounds.height;
        let crest = self.center;
        let trace = |path: &mut canvas::path::Builder| {
            path.move_to(Point::new(self.edge(0.0), 0.0));
            if self.amount > 0.0 {
                let mut y = (crest - RADIUS).max(0.0);
                while y < (crest + RADIUS).min(h) {
                    if y > 0.0 {
                        path.line_to(Point::new(self.edge(y), y));
                    }
                    y += 2.0;
                }
            }
            path.line_to(Point::new(self.edge(h), h));
        };
        let edge = canvas::Path::new(trace);
        let panel = canvas::Path::new(|path| {
            trace(path);
            path.line_to(Point::new(0.0, h));
            path.line_to(Point::new(0.0, 0.0));
            path.close();
        });
        let strength = self.amount.clamp(0.0, 1.0);
        if strength > 0.0 {
            let shadow = if theme::is_dark(theme) {
                iced::Color::BLACK
            } else {
                p.primary
            };
            for (width, alpha) in [(24.0, 0.010), (15.0, 0.014), (8.0, 0.018), (4.0, 0.020)] {
                frame.stroke(
                    &edge,
                    canvas::Stroke::default()
                        .with_width(width)
                        .with_color(with_alpha(shadow, strength * alpha)),
                );
            }
        }
        // A raised wave covers page text, so it thickens to near-opaque.
        let paper = painting::BAR + (0.97 - painting::BAR) * strength;
        frame.fill(&panel, painting::paper(p.surface_container_low, paper));
        // The resting rail keeps its full rule; the line softens as the wave rises.
        frame.stroke(
            &edge,
            canvas::Stroke::default()
                .with_width(1.0)
                .with_color(with_alpha(p.outline_variant, 1.0 - 0.6 * strength)),
        );
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_is_local_symmetric_and_has_safe_button_bounds() {
        let w = Wave {
            center: 250.0,
            amount: 1.0,
        };
        assert_eq!(w.edge(0.0), SIDEBAR_RAIL_WIDTH);
        assert_eq!(w.edge(250.0), SIDEBAR_RAIL_WIDTH + REACH);
        for i in 1..200 {
            let d = i as f32;
            assert_eq!(w.edge(250.0 - d), w.edge(250.0 + d));
            assert!(w.edge(250.0 + d) <= w.edge(249.0 + d));
            let width = w.span(250.0 - d, 40.0);
            assert!(width <= w.edge(230.0 - d) && width <= w.edge(270.0 - d));
        }
        assert!(matches!(
            w.pointer(Point::new(195., 250.)),
            Message::SidebarHover(_)
        ));
        assert!(matches!(
            w.pointer(Point::new(195., 80.)),
            Message::SidebarHoverExit
        ));
        assert!(matches!(
            w.pointer(Point::new(36., 780.)),
            Message::SidebarHoverExit
        ));
    }
}
