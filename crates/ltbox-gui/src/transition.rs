//! Entrances of pages, popups and the toast.
//!
//! An entrance runs inside its widget, on the frames of the window. The app
//! gets no message and builds no view for it, and nothing is laid out again:
//! the content is drawn in its place, a little more of it each frame. Sizes
//! stay fixed too, since a painted shape is redrawn for each new size.

use crate::motion::ease;
use crate::theme::{mix_color, with_alpha};
use crate::{Message, pal_of, paper, theme_detect};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::time::Instant;
use iced::{
    Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Transformation, Vector, window,
};

/// Width of the brush that paints a page in.
const BRUSH: f32 = 150.0;
/// Thickness of the roll a popup comes off.
const ROLL: f32 = 20.0;

/// A slower frame holds the entrance up rather than cutting it short.
const LONGEST_FRAME: f32 = 1.0 / 30.0;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Painted in by a wide brush, from the left, or from the right when going
    /// back.
    Page { back: bool },
    /// Painted in from the left.
    Stroke,
    /// A sheet rolled open from the top.
    Unroll,
    /// The dimming under a popup, up to this opacity.
    Dim(f32),
}

impl Kind {
    fn seconds(self) -> f32 {
        match self {
            Kind::Page { .. } => 0.32,
            Kind::Stroke => 0.24,
            Kind::Unroll => 0.18,
            Kind::Dim(_) => 0.12,
        }
    }
}

/// A page and how far into it the user is.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Place {
    /// The page, and the wizard open on it.
    pub(crate) flow: (u8, u8),
    pub(crate) step: usize,
}

impl Place {
    fn is_back_from(self, old: Self) -> bool {
        self.flow.0 == old.flow.0 && (self.flow.1, self.step) < (old.flow.1, old.step)
    }
}

/// `content` painted in anew whenever `place` changes.
pub(crate) fn page<'a>(
    content: impl Into<Element<'a, Message>>,
    place: Place,
) -> Element<'a, Message> {
    entrance(content.into(), Kind::Page { back: false }, place)
}

pub(crate) fn stroke<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    entrance(content.into(), Kind::Stroke, Place::default())
}

/// `sheet` is a [`crate::focus_button::sheet`]: its torn edge lies outside its
/// bounds.
pub(crate) fn unroll<'a>(sheet: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    entrance(sheet.into(), Kind::Unroll, Place::default())
}

pub(crate) fn dim<'a>(opacity: f32) -> Element<'a, Message> {
    let fill = iced::widget::Space::new()
        .width(Length::Fill)
        .height(Length::Fill);
    entrance(fill.into(), Kind::Dim(opacity), Place::default())
}

fn entrance(content: Element<'_, Message>, kind: Kind, place: Place) -> Element<'_, Message> {
    Element::new(Entrance {
        content,
        kind,
        place,
    })
}

struct Entrance<'a> {
    content: Element<'a, Message>,
    kind: Kind,
    place: Place,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// Waiting for the first frame. It draws the new shapes and may take long,
    /// so the clock starts at the one after it.
    Fresh,
    Drawn,
    /// Since when the last frame shows, and how many seconds it is in.
    Running(Instant, f32),
    Done,
}

struct State {
    phase: Phase,
    /// From 0 to 1, eased.
    shown: f32,
    place: Place,
    back: bool,
}

impl State {
    fn new(place: Place, back: bool) -> Self {
        let still = theme_detect::reduced_motion();
        Self {
            phase: if still { Phase::Done } else { Phase::Fresh },
            shown: if still { 1.0 } else { 0.0 },
            place,
            back,
        }
    }

    /// Move to the frame at `now`. Returns whether another has to follow.
    fn advance(&mut self, now: Instant, seconds: f32) -> bool {
        self.phase = match self.phase {
            Phase::Fresh => Phase::Drawn,
            Phase::Drawn => Phase::Running(now, 0.0),
            Phase::Running(last, seconds) => {
                let frame = now.saturating_duration_since(last).as_secs_f32();
                Phase::Running(now, seconds + frame.min(LONGEST_FRAME))
            }
            Phase::Done => Phase::Done,
        };
        if let Phase::Running(_, elapsed) = self.phase {
            let t = elapsed / seconds;
            self.shown = ease(t);
            if t >= 1.0 {
                self.phase = Phase::Done;
            }
        }
        self.phase != Phase::Done
    }
}

impl Widget<Message, Theme, Renderer> for Entrance<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::new(self.place, false))
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<State>();
        if state.place != self.place {
            *state = State::new(self.place, self.place.is_back_from(state.place));
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<State>();
            if state.phase != Phase::Done && state.advance(*now, self.kind.seconds()) {
                shell.request_redraw();
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let shown = state.shown;
        if let Kind::Dim(opacity) = self.kind {
            let color = with_alpha(pal_of(theme).scrim, opacity * shown);
            renderer.fill_quad(plain(bounds), color);
            return;
        }
        let draw = |renderer: &mut Renderer, viewport: &Rectangle| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        };
        if state.phase == Phase::Done {
            draw(renderer, viewport);
            return;
        }
        // Content in a layer of its own is clipped by the viewport it is
        // given, not by the layer around it.
        let Some(part) = part(self.kind, state.back, bounds, shown).intersection(viewport) else {
            return;
        };
        let slide = match self.kind {
            Kind::Page { .. } => 12.0 * (1.0 - shown),
            _ => 0.0,
        };
        renderer.with_layer(part, |renderer| {
            renderer.with_transformation(Transformation::translate(0.0, slide), |renderer| {
                draw(renderer, &(part - Vector::new(0.0, slide)));
            });
        });
        match self.kind {
            Kind::Page { .. } => {
                let edge = if state.back {
                    part.x
                } else {
                    part.x + part.width
                };
                let brush = Rectangle {
                    x: edge - BRUSH / 2.0,
                    width: BRUSH,
                    ..bounds
                };
                let paint = with_alpha(
                    pal_of(theme).primary_container,
                    0.9 * ((1.0 - shown) / 0.25).min(1.0),
                );
                let Some(clip) = bounds.intersection(viewport) else {
                    return;
                };
                renderer.with_layer(clip, |renderer| {
                    crate::brush::sweep(renderer, brush, clip, state.back, paint);
                });
            }
            Kind::Unroll => renderer.with_layer(*viewport, |renderer| {
                roll(renderer, theme, bounds, part.y + part.height, shown);
            }),
            _ => {}
        }
    }
}

/// What an entrance shows so far of content in `bounds`.
fn part(kind: Kind, back: bool, bounds: Rectangle, shown: f32) -> Rectangle {
    match kind {
        Kind::Page { .. } => {
            // Until the whole brush is past the far side.
            let width = ((bounds.width + BRUSH / 2.0) * shown).min(bounds.width);
            Rectangle {
                x: if back {
                    bounds.x + bounds.width - width
                } else {
                    bounds.x
                },
                width,
                ..bounds
            }
        }
        Kind::Unroll => Rectangle {
            x: bounds.x - paper::MARGIN,
            y: bounds.y - paper::MARGIN,
            width: bounds.width + 2.0 * paper::MARGIN,
            // A third is open from the start: the popup answers at once, and
            // the first frame draws its paper.
            height: paper::MARGIN
                + bounds.height / 3.0
                + (bounds.height * 2.0 / 3.0 + paper::MARGIN) * shown,
        },
        Kind::Stroke | Kind::Dim(_) => {
            let bounds = bounds.expand(8.0);
            Rectangle {
                width: bounds.width * shown,
                ..bounds
            }
        }
    }
}

fn plain(bounds: Rectangle) -> renderer::Quad {
    renderer::Quad {
        bounds,
        ..Default::default()
    }
}

/// The part of a sheet still rolled up, thinner the less is left.
fn roll(renderer: &mut Renderer, theme: &Theme, bounds: Rectangle, line: f32, shown: f32) {
    use iced::advanced::Renderer as _;
    let thick = 5.0 + (ROLL - 5.0) * (1.0 - shown);
    let fade = ((1.0 - shown) / 0.08).min(1.0);
    let paper = pal_of(theme).surface_container_high;
    let shade = |to: Color, by: f32| with_alpha(mix_color(paper, to, by), fade);
    let round = iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
        .add_stop(0.0, shade(Color::BLACK, 0.12))
        .add_stop(0.35, shade(Color::WHITE, 0.30))
        .add_stop(1.0, shade(Color::BLACK, 0.38));
    renderer.fill_quad(
        renderer::Quad {
            bounds: Rectangle {
                x: bounds.x - 9.0,
                y: line - thick / 2.0,
                width: bounds.width + 18.0,
                height: thick,
            },
            border: iced::Border {
                radius: (thick / 2.0).into(),
                ..Default::default()
            },
            shadow: iced::Shadow {
                color: Color::BLACK.scale_alpha(0.35 * fade),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 10.0,
            },
            ..Default::default()
        },
        iced::Background::from(round),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn fresh() -> State {
        State {
            phase: Phase::Fresh,
            shown: 0.0,
            place: Place::default(),
            back: false,
        }
    }

    #[test]
    fn a_slow_first_frame_does_not_eat_the_entrance() {
        let mut state = fresh();
        let start = Instant::now();
        assert!(state.advance(start, 0.3));
        let late = start + Duration::from_secs(2);
        assert!(state.advance(late, 0.3));
        assert_eq!(state.shown, 0.0);
        // Nor does a slow one on the way.
        let stalled = late + Duration::from_secs(1);
        assert!(state.advance(stalled, 0.3));
        assert!(state.shown > 0.0 && state.shown < 0.5);
        let frames = (1..100)
            .take_while(|i| state.advance(stalled + Duration::from_millis(10 * i), 0.3))
            .count();
        assert!((25..=28).contains(&frames), "{frames}");
        assert_eq!((state.shown, state.phase), (1.0, Phase::Done));
    }

    #[test]
    fn only_an_earlier_step_of_the_same_flow_is_back() {
        let at = |flow, step| Place {
            flow: (flow, 0),
            step,
        };
        assert!(at(1, 0).is_back_from(at(1, 1)));
        assert!(!at(1, 2).is_back_from(at(1, 1)));
        assert!(!at(2, 0).is_back_from(at(1, 1)));
    }

    #[test]
    fn an_entrance_ends_with_all_of_its_content() {
        let bounds = Rectangle {
            x: 100.0,
            y: 50.0,
            width: 560.0,
            height: 400.0,
        };
        for kind in [Kind::Page { back: false }, Kind::Stroke, Kind::Unroll] {
            for back in [false, true] {
                let part = part(kind, back, bounds, 1.0);
                assert_eq!(part.intersection(&bounds), Some(bounds));
            }
        }
    }
}
