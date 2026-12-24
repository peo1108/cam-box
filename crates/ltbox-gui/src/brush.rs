//! Hand-painted shapes for the controls.
//!
//! Each shape is an SVG generated for the exact size of its control, so the
//! bristles and the ink keep their weight on a narrow button and a wide one.
//!
//! An SVG holds a single colour, set when it is drawn. iced darkens the
//! see-through pixels of one with colours of its own.

use crate::paper;
use crate::theme::{self, mix_color};
use iced::advanced::renderer;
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
const HANDS: u64 = paper::SHEETS;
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
    /// A wide stroke across the page, thinning out behind the brush. `true`
    /// for one that moves to the left.
    Sweep(bool),
    /// Traces of single bristles, above and below the label.
    Streaks,
    /// The flat inside of an inked edge.
    Patch(u32),
    /// An inked edge.
    Ink(u32),
    /// Part of the paper of a popup.
    Paper(paper::Layer),
    /// Sun or, at night, a swirling star in the top right corner of a sheet.
    Sky(bool),
    /// Hills along the foot of a sheet.
    Hills,
}

impl Shape {
    /// Room on its canvas around the control.
    fn pad(self) -> f32 {
        match self {
            Shape::Paper(_) | Shape::Sky(_) | Shape::Hills => paper::MARGIN,
            _ => PAD,
        }
    }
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
    let mut draw = |shape, color| draw(renderer, bounds, clip, shape, seed, color);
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

/// The brush that paints a page in, `bounds` wide.
pub(crate) fn sweep(
    renderer: &mut Renderer,
    bounds: Rectangle,
    clip: Rectangle,
    left: bool,
    color: Color,
) {
    draw(renderer, bounds, clip, Shape::Sweep(left), 0, color);
}

/// The paper of a popup: torn, taped down over another sheet, with scenery on
/// it. `style` gives its colour, its line and its shadow.
pub(crate) fn sheet(
    renderer: &mut Renderer,
    bounds: Rectangle,
    clip: Rectangle,
    style: &Style,
    seed: u64,
    dark: bool,
) {
    use paper::Layer;
    let Some(Background::Color(face)) = style.background else {
        return;
    };
    let art = crate::painting::sheet(dark);
    let line = |a| theme::with_alpha(style.border.color, a);
    // iced blurs it on the graphics card. Blurring the torn outline itself took
    // most of the time a popup needs to appear, and looks the same.
    renderer::Renderer::fill_quad(
        renderer,
        renderer::Quad {
            bounds: bounds.shrink(2.0),
            border: iced::border::rounded(20),
            shadow: style.shadow,
            ..Default::default()
        },
        style.shadow.color,
    );
    let mut draw = |shape, color, bounds| draw(renderer, bounds, clip, shape, seed, color);
    draw(
        Shape::Paper(Layer::Under),
        mix_color(face, style.border.color, 0.28),
        bounds,
    );
    for (shape, color) in [
        (
            Shape::Paper(Layer::Fibre),
            mix_color(face, Color::WHITE, art.fibre),
        ),
        (Shape::Paper(Layer::Face), face),
        (Shape::Sky(dark), art.sky),
        (Shape::Hills, art.hills),
        (
            Shape::Paper(Layer::Fold),
            mix_color(face, Color::WHITE, art.fibre * 0.7),
        ),
        (Shape::Paper(Layer::Rim), line(0.55)),
        (Shape::Paper(Layer::Tape), art.tape),
    ] {
        draw(shape, color, bounds);
    }
}

fn draw(
    renderer: &mut Renderer,
    bounds: Rectangle,
    clip: Rectangle,
    shape: Shape,
    seed: u64,
    color: Color,
) {
    // Whole-pixel canvas: iced scales an SVG by its rounded-up size.
    let size = (bounds.width.ceil() as u32, bounds.height.ceil() as u32);
    if size.0 == 0 || size.1 == 0 {
        return;
    }
    let pad = shape.pad();
    let canvas = Rectangle {
        x: bounds.x - pad,
        y: bounds.y - pad,
        width: size.0 as f32 + 2.0 * pad,
        height: size.1 as f32 + 2.0 * pad,
    };
    let svg = Svg::new(cached(Key {
        shape,
        size,
        hand: seed % HANDS,
    }))
    .color(Color { a: 1.0, ..color })
    .opacity(color.a);
    svg::Renderer::draw_svg(renderer, svg, canvas, clip);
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
    let pad = key.shape.pad();
    let (cw, ch) = (w + 2.0 * pad, h + 2.0 * pad);
    let mut rng = Rng(key.hand + 1);
    let body = match key.shape {
        Shape::Stroke(left, right) => stroke(w, h, left as f32, right as f32, &mut rng),
        Shape::Glaze(left, right) => format!(
            r##"<defs><linearGradient id="g"><stop offset="0" stop-color="#fff" stop-opacity="0"/><stop offset="1" stop-color="#fff"/></linearGradient><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="{cw}" height="{ch}">{}</mask></defs><rect width="{cw}" height="{ch}" fill="url(#g)" mask="url(#m)"/>"##,
            stroke(w, h, left as f32, right as f32, &mut rng)
        ),
        Shape::Sweep(left) => {
            let (tail, head) = if left { (1, 0) } else { (0, 1) };
            format!(
                r##"<defs><linearGradient id="g" x1="{tail}" x2="{head}"><stop offset="0.1" stop-color="#fff" stop-opacity="0"/><stop offset="0.5" stop-color="#fff" stop-opacity=".75"/><stop offset="0.9" stop-color="#fff"/></linearGradient><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="{cw}" height="{ch}">{}</mask></defs><rect width="{cw}" height="{ch}" fill="url(#g)" mask="url(#m)"/>"##,
                sweep_marks(w, h, &mut rng)
            )
        }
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
        Shape::Paper(layer) => paper::render(layer, w, h, key.hand),
        Shape::Sky(dark) => paper::on_face(w, h, key.hand, &sky(w, h, dark)),
        Shape::Hills => paper::on_face(w, h, key.hand, &hills(w, h, &mut rng)),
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

/// Solid down the middle; the ends wander together, as hairs in a clump do.
fn sweep_marks(w: f32, h: f32, rng: &mut Rng) -> String {
    let mut out = String::new();
    let (p1, p2, p3, p4) = (rng.next(), rng.next(), rng.next(), rng.next());
    let count = (h / 7.0).ceil().max(1.0);
    for i in 0..count as u32 {
        let y = (i as f32 + 0.5) * h / count;
        let wave = |a: f32, b: f32| {
            0.6 * (TAU * (y / 210.0 + a)).sin() + 0.4 * (TAU * (y / 67.0 + b)).sin()
        };
        let x0 = PAD + w * (0.20 + 0.10 * wave(p1, p2) + rng.range(-0.05, 0.05));
        let x1 = PAD + w * (0.78 + 0.10 * wave(p3, p4) + rng.range(-0.05, 0.05));
        bristle(
            &mut out,
            (x0, x1),
            PAD + y,
            rng.range(-3.0, 3.0),
            rng.range(8.0, 12.0),
        );
        // A few hairs that stray from the clump.
        if rng.next() < 0.3 {
            let end = x1 + w * rng.range(0.02, 0.10);
            bristle(&mut out, (x1, end), PAD + y, 0.0, rng.range(1.0, 2.2));
        }
    }
    out
}

fn streaks(w: f32, h: f32, rng: &mut Rng) -> String {
    let mut out = String::new();
    for i in 0..(h / 10.0) as u32 {
        let x0 = PAD + 10.0 + w * rng.range(0.0, 0.4);
        let x1 = (x0 + w * rng.range(0.25, 0.6)).min(PAD + w - 12.0);
        // Never through the middle, where a streak would strike out the label.
        let from_edge = rng.range(0.10, 0.24) * h.min(40.0);
        let y = PAD + if i % 2 == 0 { from_edge } else { h - from_edge };
        if x1 > x0 {
            bristle(&mut out, (x0, x1), y, 0.0, rng.range(0.6, 1.2));
        }
    }
    out
}

fn sky(w: f32, h: f32, dark: bool) -> String {
    let r = (w.min(h) * 0.13).clamp(16.0, 40.0);
    let (cx, cy) = (paper::MARGIN + w - r * 1.7, paper::MARGIN + r * 1.5);
    let mut out = format!(
        r#"<circle cx="{cx:.1}" cy="{cy:.1}" r="{:.1}" fill="url(#r)"/>"#,
        r * 2.4
    );
    if !dark {
        let _ = write!(
            out,
            r##"<circle cx="{cx:.1}" cy="{cy:.1}" r="{r:.1}" fill="#fff" opacity=".8"/>"##
        );
        return out;
    }
    let _ = write!(
        out,
        r##"<circle cx="{cx:.1}" cy="{cy:.1}" r="{:.1}" fill="#fff"/>"##,
        r * 0.32
    );
    // Short strokes winding outwards, each a little off the one before.
    let mut rng = Rng(7);
    for i in 0..34 {
        let turn = i as f32 / 34.0;
        let near = r * (0.55 + 1.75 * turn) * rng.range(0.94, 1.06);
        let from = i as f32 * 2.4 + rng.range(-0.2, 0.2);
        let span = rng.range(0.55, 1.0) * (1.15 - 0.4 * turn);
        let mut d = String::new();
        for step in 0..=8 {
            let s = step as f32 / 8.0;
            let radius = near * (1.0 + 0.16 * s);
            // Flattened and tilted, as the light in the picture is.
            let (sin, cos) = (from + span * s).sin_cos();
            let (x, y) = (radius * cos, radius * 0.84 * sin);
            let _ = write!(
                d,
                "{}{:.1} {:.1}",
                if step == 0 { 'M' } else { 'L' },
                cx + 0.96 * x + 0.28 * y,
                cy - 0.28 * x + 0.96 * y,
            );
        }
        let _ = write!(
            out,
            r##"<path fill="none" stroke="#fff" stroke-linecap="round" stroke-linejoin="round" stroke-width="{:.1}" opacity="{:.2}" d="{d}"/>"##,
            r * rng.range(0.07, 0.14),
            0.9 - 0.72 * turn,
        );
    }
    out
}

fn hills(w: f32, h: f32, rng: &mut Rng) -> String {
    use paper::MARGIN;
    const REACH: f32 = 20.0;
    let rise = (h * 0.22).clamp(16.0, 64.0);
    let mut out = String::new();
    for ridge in 0..3 {
        let base = MARGIN + h - rise * (0.72 - 0.24 * ridge as f32);
        let (p1, p2, p3) = (rng.next(), rng.next(), rng.next());
        // Past the bounds, out to the torn edge.
        let (from, wide) = (MARGIN - REACH, w + 2.0 * REACH);
        let steps = (wide / 6.0).ceil().max(2.0);
        let line = (0..=steps as u32).map(|i| {
            let t = i as f32 / steps;
            // Waves per pixel, not per sheet: hills of one size on every popup.
            let x = t * wide / 420.0;
            let wave = 0.55 * (TAU * (x + p1)).sin()
                + 0.30 * (TAU * (2.3 * x + p2)).sin()
                + 0.15 * (TAU * (5.1 * x + p3)).sin();
            (from + t * wide, base - rise * 0.26 * wave)
        });
        let foot = [
            (from + wide, MARGIN + h + REACH),
            (from, MARGIN + h + REACH),
        ];
        let _ = write!(
            out,
            r##"<path fill="#fff" opacity=".6" d="{}"/>"##,
            polygon(line.chain(foot))
        );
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
    // A longer line wanders more, or a sheet would look ruled.
    let loose = (length / 900.0).clamp(1.0, 2.0);
    let (p1, p2, p3) = (rng.next(), rng.next(), rng.next());
    let steps = (length * turns / 2.0).ceil().max(8.0);
    (0..=steps as u32)
        .map(|i| {
            let t = i as f32 / steps * turns;
            let (x, y, nx, ny) = rounded(t.fract() * length, sx, sy, r, arc);
            // Drift keeps the end of the line from landing on its start.
            let drift = if turns > 1.0 { t * 0.8 } else { 0.4 };
            let wobble = loose
                * (0.5 * (TAU * (2.0 * t + p1)).sin() + 0.3 * (TAU * (5.0 * t + p2)).sin())
                + drift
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
                half: loose.sqrt() * taper * (0.8 + 0.3 * (TAU * (3.0 * t + p3)).sin()),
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

pub(crate) fn polygon(points: impl Iterator<Item = (f32, f32)>) -> String {
    let mut d = String::new();
    for (i, (x, y)) in points.enumerate() {
        let _ = write!(d, "{}{x:.2} {y:.2}", if i == 0 { 'M' } else { 'L' });
    }
    d.push('Z');
    d
}

/// Thumb of a switch and mark of a radio: a sun by day, a star by night. Off,
/// only its outline.
/// The caller sets its colour.
pub(crate) fn day_mark(on: bool) -> Handle {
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
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> f32 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    pub(crate) fn range(&mut self, from: f32, to: f32) -> f32 {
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
                Shape::Sweep(false),
                Shape::Sweep(true),
                Shape::Patch(12),
                Shape::Ink(0),
                Shape::Ink(20),
                Shape::Sky(false),
                Shape::Sky(true),
                Shape::Hills,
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
            for (w, h) in [(120.0, 40.0), (560.0, 480.0)] {
                for p in outline(w, h, 12.0, 1.03, &mut Rng(hand + 1)) {
                    assert!((PAD - 2.0..=PAD + w + 2.0).contains(&p.x), "{}", p.x);
                    assert!((PAD - 2.0..=PAD + h + 2.0).contains(&p.y), "{}", p.y);
                }
            }
        }
    }
}
