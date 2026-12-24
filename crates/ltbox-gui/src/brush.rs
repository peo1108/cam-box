//! Hand-painted shapes for the controls of the painted theme.
//!
//! Each shape is an SVG generated for the exact size of its control, so the
//! bristles and the ink keep their weight on a narrow button and a wide one.
//!
//! An SVG holds a single colour, set when it is drawn. iced darkens the
//! see-through pixels of one with colours of its own.

use crate::theme::{self, mix_color};
use iced::advanced::svg::{self, Handle, Svg};
use iced::widget::button::Style;
use iced::{Background, Color, Rectangle, Renderer};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::fmt::Write as _;

/// Room around the control for bristles that run past its edge.
const PAD: f32 = 4.0;
/// Distinct hands: controls of one size do not all look stamped.
const HANDS: u64 = 6;
/// Resizing a window makes shapes of many sizes; start over past this many.
const CACHE_LIMIT: usize = 256;

thread_local! {
    static CACHE: RefCell<HashMap<Key, Handle>> = RefCell::new(HashMap::new());
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    shape: Shape,
    size: (u32, u32),
    hand: u64,
}

/// Radii are whole pixels.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Shape {
    /// One loaded stroke of paint, rounded at its left and right ends.
    Stroke(u32, u32),
    /// The same stroke, fading in from left to right: the second pigment.
    Glaze(u32, u32),
    /// Traces of single bristles, above and below the label.
    Streaks,
    /// The flat inside of an inked edge.
    Patch(u32),
    /// An inked edge.
    Ink(u32),
}

/// Paint what `style` describes: a fill with no border becomes a stroke of
/// paint, a border an inked line around a flat patch.
pub(crate) fn paint(
    renderer: &mut Renderer,
    bounds: Rectangle,
    clip: Rectangle,
    style: &Style,
    seed: u64,
) {
    let edged = style.border.width > 0.0;
    let corner = |radius: f32| radius.min(bounds.width.min(bounds.height) / 2.0) as u32;
    let left = corner(style.border.radius.top_left);
    let right = corner(style.border.radius.top_right);
    // Whole-pixel canvas: iced scales an SVG by its rounded-up size.
    let size = (bounds.width.ceil() as u32, bounds.height.ceil() as u32);
    if size.0 == 0 || size.1 == 0 {
        return;
    }
    let canvas = Rectangle {
        x: bounds.x - PAD,
        y: bounds.y - PAD,
        width: size.0 as f32 + 2.0 * PAD,
        height: size.1 as f32 + 2.0 * PAD,
    };
    let mut draw = |shape, color: Color| {
        let svg = Svg::new(cached(Key {
            shape,
            size,
            hand: seed % HANDS,
        }))
        .color(Color { a: 1.0, ..color })
        .opacity(color.a);
        svg::Renderer::draw_svg(renderer, svg, canvas, clip);
    };
    let fill = match style.background {
        Some(Background::Color(c)) => Some((c, c)),
        Some(Background::Gradient(iced::Gradient::Linear(linear))) => {
            let mut stops = linear.stops.iter().flatten();
            stops.next().map(|first| {
                let last = stops.next_back().unwrap_or(first);
                (first.color, last.color)
            })
        }
        None => None,
    };
    if let Some((a, b)) = fill
        && a.a > 0.0
    {
        if edged {
            draw(Shape::Patch(left), a);
        } else {
            draw(Shape::Stroke(left, right), a);
            if a != b {
                draw(Shape::Glaze(left, right), b);
            }
            // Away from the label colour, so streaks only add contrast.
            if a.a >= 1.0 {
                let toward = if is_dark(style.text_color) {
                    Color::WHITE
                } else {
                    Color::BLACK
                };
                draw(Shape::Streaks, mix_color(a, toward, 0.22));
            }
        }
    }
    if edged && style.border.color.a > 0.0 {
        draw(Shape::Ink(left), style.border.color);
    }
}

fn cached(key: Key) -> Handle {
    CACHE.with_borrow_mut(|cache| {
        if cache.len() >= CACHE_LIMIT {
            cache.clear();
        }
        cache
            .entry(key)
            .or_insert_with(|| Handle::from_memory(render(key).into_bytes()))
            .clone()
    })
}

fn render(key: Key) -> String {
    let (w, h) = (key.size.0 as f32, key.size.1 as f32);
    let (cw, ch) = (w + 2.0 * PAD, h + 2.0 * PAD);
    let mut rng = Rng(key.hand + 1);
    let body = match key.shape {
        Shape::Stroke(left, right) => stroke(w, h, left as f32, right as f32, &mut rng),
        Shape::Glaze(left, right) => format!(
            r##"<defs><linearGradient id="g"><stop offset="0" stop-color="#fff" stop-opacity="0"/><stop offset="1" stop-color="#fff"/></linearGradient><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="{cw}" height="{ch}">{}</mask></defs><rect width="{cw}" height="{ch}" fill="url(#g)" mask="url(#m)"/>"##,
            stroke(w, h, left as f32, right as f32, &mut rng)
        ),
        Shape::Streaks => streaks(w, h, &mut rng),
        Shape::Patch(radius) => {
            let points = outline(w, h, radius as f32, 1.0, &mut rng);
            filled(points.iter().map(|p| (p.x, p.y)))
        }
        Shape::Ink(radius) => {
            // Same hand as the patch under it, drawn a little past its start.
            let points = outline(w, h, radius as f32, 1.03, &mut rng);
            let side = |s: f32| {
                points
                    .iter()
                    .map(move |p| (p.x + s * p.nx * p.half, p.y + s * p.ny * p.half))
            };
            filled(side(1.0).chain(side(-1.0).rev()))
        }
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{cw}" height="{ch}" viewBox="0 0 {cw} {ch}">{body}</svg>"#
    )
}

fn filled(points: impl Iterator<Item = (f32, f32)>) -> String {
    format!(r##"<path fill="#fff" d="{}"/>"##, polygon(points))
}

fn bristle(out: &mut String, (x0, x1): (f32, f32), y: f32, sag: f32, width: f32) {
    let _ = write!(
        out,
        r##"<path fill="none" stroke="#fff" stroke-linecap="round" stroke-width="{width:.2}" d="M{x0:.1} {y:.1}Q{:.1} {:.1} {x1:.1} {y:.1}"/>"##,
        (x0 + x1) / 2.0,
        y + sag,
    );
}

/// Overlapping bristles, solid in the middle and ragged at both ends.
fn stroke(w: f32, h: f32, left: f32, right: f32, rng: &mut Rng) -> String {
    let count = (h / 4.0).round().max(5.0) as u32;
    let pitch = h / count as f32;
    let thick = pitch * 1.7;
    let sag = rng.range(-1.2, 1.2);
    let mut out = String::new();
    for i in 0..count {
        let u = (i as f32 + 0.5) / count as f32;
        // Bristles at the top and bottom of the brush touch down later.
        let round = 1.0 - (1.0 - (2.0 * u - 1.0).powi(2)).sqrt();
        let x0 = PAD + thick / 2.0 + round * left.max(7.0) + rng.range(-1.0, 2.5);
        let x1 = PAD + w - thick / 2.0 - round * right.max(7.0) - rng.range(-2.0, 4.0);
        let sag = sag + rng.range(-0.4, 0.4);
        bristle(&mut out, (x0, x1), PAD + h * u, sag, thick);
    }
    // The dry tail of the stroke.
    for _ in 0..count / 2 {
        let end = PAD + w + rng.range(-1.0, 3.0);
        let y = PAD + h * rng.range(0.25, 0.75);
        bristle(&mut out, (end - 16.0, end), y, 0.0, rng.range(0.7, 1.4));
    }
    out
}

fn streaks(w: f32, h: f32, rng: &mut Rng) -> String {
    let mut out = String::new();
    for i in 0..(h / 10.0) as u32 {
        let x0 = PAD + 10.0 + w * rng.range(0.0, 0.4);
        let x1 = (x0 + w * rng.range(0.25, 0.6)).min(PAD + w - 12.0);
        // Never through the middle, where a streak would strike out the label.
        let from_edge = rng.range(0.10, 0.24);
        let y = PAD
            + h * if i % 2 == 0 {
                from_edge
            } else {
                1.0 - from_edge
            };
        if x1 > x0 {
            bristle(&mut out, (x0, x1), y, 0.0, rng.range(0.6, 1.2));
        }
    }
    out
}

struct Point {
    x: f32,
    y: f32,
    nx: f32,
    ny: f32,
    half: f32,
}

/// A rounded rectangle as a hand draws it, up to `turns` times around.
fn outline(w: f32, h: f32, radius: f32, turns: f32, rng: &mut Rng) -> Vec<Point> {
    const INSET: f32 = 1.4;
    let (w, h) = (w - 2.0 * INSET, h - 2.0 * INSET);
    let r = (radius - INSET).max(3.0).min(w.min(h) / 2.0).max(0.0);
    let (sx, sy, arc) = (w - 2.0 * r, h - 2.0 * r, PI * r / 2.0);
    let length = 2.0 * (sx + sy) + 4.0 * arc;
    let (p1, p2, p3) = (rng.next(), rng.next(), rng.next());
    let steps = (length * turns / 2.0).ceil().max(8.0);
    (0..=steps as u32)
        .map(|i| {
            let t = i as f32 / steps * turns;
            let (x, y, nx, ny) = rounded(t.fract() * length, sx, sy, r, arc);
            // Drift keeps the end of the line from landing on its start.
            let drift = if turns > 1.0 { t * 0.8 } else { 0.4 };
            let wobble =
                0.5 * (TAU * (2.0 * t + p1)).sin() + 0.3 * (TAU * (5.0 * t + p2)).sin() + drift
                    - 0.4;
            let taper = if turns > 1.0 {
                (t / 0.03).min((turns - t) / 0.03).clamp(0.25, 1.0)
            } else {
                1.0
            };
            Point {
                x: PAD + INSET + x - nx * wobble,
                y: PAD + INSET + y - ny * wobble,
                nx,
                ny,
                half: taper * (0.8 + 0.3 * (TAU * (3.0 * t + p3)).sin()),
            }
        })
        .collect()
}

/// Point and outward normal at distance `s` along a rounded rectangle.
fn rounded(mut s: f32, sx: f32, sy: f32, r: f32, arc: f32) -> (f32, f32, f32, f32) {
    let corner = |cx: f32, cy: f32, from: f32, s: f32| {
        let angle = from + if arc > 0.0 { s / arc } else { 0.0 } * PI / 2.0;
        let (sin, cos) = angle.sin_cos();
        (cx + r * cos, cy + r * sin, cos, sin)
    };
    if s < sx {
        return (r + s, 0.0, 0.0, -1.0);
    }
    s -= sx;
    if s < arc {
        return corner(r + sx, r, -PI / 2.0, s);
    }
    s -= arc;
    if s < sy {
        return (2.0 * r + sx, r + s, 1.0, 0.0);
    }
    s -= sy;
    if s < arc {
        return corner(r + sx, r + sy, 0.0, s);
    }
    s -= arc;
    if s < sx {
        return (r + sx - s, 2.0 * r + sy, 0.0, 1.0);
    }
    s -= sx;
    if s < arc {
        return corner(r, r + sy, PI / 2.0, s);
    }
    s -= arc;
    if s < sy {
        return (0.0, r + sy - s, -1.0, 0.0);
    }
    corner(r, r, PI, s - sy)
}

fn polygon(points: impl Iterator<Item = (f32, f32)>) -> String {
    let mut d = String::new();
    for (i, (x, y)) in points.enumerate() {
        let _ = write!(d, "{}{x:.2} {y:.2}", if i == 0 { 'M' } else { 'L' });
    }
    d.push('Z');
    d
}

/// Thumb of a switch: a sun by day, a star by night. Off, only its outline.
/// The caller sets its colour.
pub(crate) fn switch_thumb(on: bool) -> Handle {
    let dark = theme::runtime_dark();
    let key = (on, dark);
    thread_local! {
        static THUMBS: RefCell<HashMap<(bool, bool), Handle>> = RefCell::new(HashMap::new());
    }
    THUMBS.with_borrow_mut(|thumbs| {
        thumbs
            .entry(key)
            .or_insert_with(|| Handle::from_memory(thumb(on, dark).into_bytes()))
            .clone()
    })
}

fn thumb(on: bool, dark: bool) -> String {
    let mut body = String::new();
    let (fill, line) = if on { ("#fff", 0.8) } else { ("none", 1.7) };
    if dark {
        let star = (0..10).map(|i| {
            let r = if i % 2 == 0 { 10.0 } else { 4.6 };
            // Tilted a little: a star nobody drew with a ruler.
            let (sin, cos) = (i as f32 * PI / 5.0 - PI / 2.0 + 0.12).sin_cos();
            (12.0 + r * cos, 12.4 + r * sin)
        });
        let _ = write!(
            body,
            r##"<path fill="{fill}" stroke="#fff" stroke-width="{line}" stroke-linejoin="round" d="{}"/>"##,
            polygon(star)
        );
    } else {
        let _ = write!(
            body,
            r##"<circle cx="12" cy="12" r="5.4" fill="{fill}" stroke="#fff" stroke-width="{line}"/>"##
        );
        for i in 0..8 {
            let (sin, cos) = (i as f32 * PI / 4.0 + 0.1).sin_cos();
            let end = if i % 2 == 0 { 11.0 } else { 9.9 };
            let _ = write!(
                body,
                r##"<path stroke="#fff" stroke-width="1.9" stroke-linecap="round" d="M{:.2} {:.2}L{:.2} {:.2}"/>"##,
                12.0 + 8.2 * cos,
                12.0 + 8.2 * sin,
                12.0 + end * cos,
                12.0 + end * sin,
            );
        }
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{body}</svg>"#
    )
}

fn is_dark(c: Color) -> bool {
    0.299 * c.r + 0.587 * c.g + 0.114 * c.b < 0.5
}

/// Small repeatable generator: a control must look the same on every frame.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * self.next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(shape: Shape, size: (u32, u32), hand: u64) -> Key {
        Key { shape, size, hand }
    }

    #[test]
    fn shapes_are_finite_and_repeatable_at_any_size() {
        for size in [(1, 1), (12, 40), (40, 40), (52, 32), (640, 40)] {
            for shape in [
                Shape::Stroke(0, 20),
                Shape::Glaze(0, 20),
                Shape::Streaks,
                Shape::Patch(12),
                Shape::Ink(0),
                Shape::Ink(20),
            ] {
                for hand in 0..HANDS {
                    let svg = render(key(shape, size, hand));
                    assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
                    assert_eq!(svg, render(key(shape, size, hand)));
                }
            }
        }
    }

    #[test]
    fn the_ink_stays_inside_its_canvas() {
        for hand in 0..HANDS {
            for p in outline(120.0, 40.0, 12.0, 1.03, &mut Rng(hand + 1)) {
                assert!((PAD - 2.0..=PAD + 122.0).contains(&p.x), "{}", p.x);
                assert!((PAD - 2.0..=PAD + 42.0).contains(&p.y), "{}", p.y);
            }
        }
    }
}
