//! Torn paper: the sheet a popup is written on.
//!
//! The paper always covers the popup's bounds. Tears, tape and shadow lie
//! outside them, but for a folded corner, a rip and the end of a tape, which
//! stay within the padding of the content.

use crate::brush::{Rng, polygon};
use std::f32::consts::TAU;
use std::fmt::Write as _;

/// Room around the popup for what lies outside its bounds.
pub(crate) const MARGIN: f32 = 44.0;
/// Distinct sheets.
pub(crate) const SHEETS: u64 = 6;
const STEP: f32 = 2.5;

type P = (f32, f32);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Layer {
    /// Another sheet, lying a little crooked under this one.
    Under,
    Shadow,
    /// The fibres a tear lays bare, and scraps that came off.
    Fibre,
    Face,
    Rim,
    Fold,
    Tape,
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Cut,
    Torn,
    /// Torn out of a ring binder, through its holes.
    Punched,
}

#[derive(Clone, Copy, PartialEq)]
enum Corner {
    TopRight,
    BottomLeft,
}

struct Sheet {
    /// Top, right, bottom, left.
    edges: [Edge; 4],
    fold: Option<Corner>,
    /// A rip in the top edge, as a fraction of the width.
    rip: Option<f32>,
    /// Centre as a fraction of the width, and tilt in degrees. At 0 and 1 the
    /// tape holds a corner.
    tapes: &'static [(f32, f32)],
}

fn sheet(hand: u64) -> Sheet {
    use Edge::{Cut, Punched, Torn};
    let (edges, fold, rip, tapes): (_, _, _, &[_]) = match hand % SHEETS {
        0 => ([Cut, Cut, Torn, Cut], None, None, &[(0.5, -3.0)]),
        1 => (
            [Cut, Torn, Torn, Cut],
            Some(Corner::BottomLeft),
            None,
            &[(0.0, -40.0)],
        ),
        2 => ([Punched, Cut, Torn, Cut], None, None, &[]),
        3 => (
            [Torn, Cut, Cut, Torn],
            Some(Corner::BottomLeft),
            None,
            &[(1.0, 40.0)],
        ),
        4 => ([Torn; 4], None, None, &[(0.0, -42.0), (1.0, 38.0)]),
        _ => (
            [Cut, Cut, Torn, Torn],
            Some(Corner::TopRight),
            Some(0.68),
            &[(0.3, 4.0)],
        ),
    };
    Sheet {
        edges,
        fold,
        rip,
        tapes,
    }
}

/// How far each edge reaches past the bounds: the fibres, then the face.
fn reach(edge: Edge, at: f32, rng: &Noise) -> (f32, f32) {
    match edge {
        Edge::Cut => {
            let out = 3.0 + 1.1 * rng.at(at / 90.0, 0);
            (out, out)
        }
        Edge::Torn => {
            let bare = 1.4 + 3.6 * (0.5 + 0.5 * rng.at(at / 17.0, 3)).powi(2);
            let out = 8.2
                + 3.4 * rng.at(at / 46.0, 0)
                + 1.7 * rng.at(at / 13.0, 1)
                + 1.0 * rng.at(at / 3.6, 2);
            (out.max(bare), (out - bare).max(0.0))
        }
        Edge::Punched => {
            let near = (at.rem_euclid(24.0) - 12.0).abs();
            let hole = if near < 4.5 {
                4.0 + (4.5f32.powi(2) - near * near).sqrt()
            } else {
                0.0
            };
            let out = 11.5 + 0.8 * rng.at(at / 5.0, 2) - hole;
            (out, (out - 0.8).max(0.0))
        }
    }
}

/// The fibres' outline and the face's, corners not yet folded.
fn outlines(w: f32, h: f32, sheet: &Sheet, hand: u64) -> (Vec<P>, Vec<P>) {
    let noise = Noise(hand);
    let (mut fibre, mut face) = (Vec::new(), Vec::new());
    let edge = |side: usize, at: f32| reach(sheet.edges[side], at + 1000.0 * side as f32, &noise);
    // Clockwise from the top left. Each side runs from the reach of the one
    // before it to that of the next.
    for side in 0..4 {
        let length = if side % 2 == 0 { w } else { h };
        let before = edge(
            (side + 3) % 4,
            if side < 2 { 0.0 } else { side_end(side, w, h) },
        );
        let after = edge(
            (side + 1) % 4,
            if side == 0 || side == 3 {
                0.0
            } else {
                side_end(side + 1, w, h)
            },
        );
        let steps = (length / STEP).ceil().max(1.0);
        for i in 0..=steps as u32 {
            let t = i as f32 / steps;
            // Along the top and right the way round is the way the axis runs.
            let axis = if side < 2 {
                t * length
            } else {
                (1.0 - t) * length
            };
            let mut out = edge(side, axis);
            if side == 0
                && let Some(rip) = sheet.rip
            {
                // Slanted: paper never tears straight in.
                let from = axis - rip * w;
                let depth = if from < 0.0 {
                    1.0 + from / 2.5
                } else {
                    1.0 - from / 7.0
                };
                let depth = depth.max(0.0) * 11.0;
                out = (out.0 - depth, out.1 - depth * 1.15);
            }
            for (line, out, b, a) in [
                (&mut fibre, out.0, before.0, after.0),
                (&mut face, out.1, before.1, after.1),
            ] {
                let along = -b + t * (length + a + b);
                line.push(match side {
                    0 => (along, -out),
                    1 => (w + out, along),
                    2 => (w - along, h + out),
                    _ => (-out, h - along),
                });
            }
        }
    }
    for p in fibre.iter_mut().chain(&mut face) {
        *p = (p.0 + MARGIN, p.1 + MARGIN);
    }
    (fibre, face)
}

/// Where along its axis the neighbouring side meets the start of `side`.
fn side_end(side: usize, w: f32, h: f32) -> f32 {
    if side.is_multiple_of(2) { h } else { w }
}

/// The two ends of a fold and where the corner lands.
fn fold(w: f32, h: f32, corner: Corner) -> [P; 3] {
    let (x0, y0) = (MARGIN - 3.0, MARGIN - 3.0);
    let (x1, y1) = (MARGIN + w + 3.0, MARGIN + h + 3.0);
    match corner {
        Corner::TopRight => [(x1 - 23.0, y0), (x1, y0 + 19.0), (x1 - 18.0, y0 + 20.5)],
        Corner::BottomLeft => [(x0 + 23.0, y1), (x0, y1 - 19.0), (x0 + 18.0, y1 - 20.5)],
    }
}

/// `points` without what lies beyond the fold.
fn folded(points: Vec<P>, w: f32, h: f32, corner: Option<Corner>) -> Vec<P> {
    let Some(corner) = corner else {
        return points;
    };
    let [a, b, inside] = fold(w, h, corner);
    let side = |p: P| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let keep = side(inside).signum();
    let mut out = Vec::with_capacity(points.len());
    for (i, &p) in points.iter().enumerate() {
        let q = points[(i + 1) % points.len()];
        let (dp, dq) = (keep * side(p), keep * side(q));
        if dp >= 0.0 {
            out.push(p);
        }
        if (dp >= 0.0) != (dq >= 0.0) {
            let t = dp / (dp - dq);
            out.push((p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1)));
        }
    }
    out
}

fn turned(points: &[P], centre: P, degrees: f32) -> impl Iterator<Item = P> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    points.iter().map(move |p| {
        let (x, y) = (p.0 - centre.0, p.1 - centre.1);
        (centre.0 + x * cos - y * sin, centre.1 + x * sin + y * cos)
    })
}

/// The body of an SVG with a [`MARGIN`] around a popup of `w` by `h`.
pub(crate) fn render(layer: Layer, w: f32, h: f32, hand: u64) -> String {
    let sheet = sheet(hand);
    let (fibre, face) = outlines(w, h, &sheet, hand);
    let fill = |points: &[P]| {
        format!(
            r##"<path fill="#fff" d="{}"/>"##,
            polygon(points.iter().copied())
        )
    };
    match layer {
        Layer::Under => {
            // The same few pixels askew at any size.
            let tilt = (8.0 / (w.max(h) / 2.0).max(1.0))
                .atan()
                .to_degrees()
                .min(4.0);
            let tilt = if hand.is_multiple_of(2) { tilt } else { -tilt };
            let centre = (MARGIN + w / 2.0, MARGIN + h / 2.0);
            let points: Vec<P> = turned(&fibre, centre, tilt).collect();
            fill(&points)
        }
        Layer::Shadow => format!(
            r#"<defs><filter id="b" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="9"/></filter></defs><g filter="url(#b)">{}</g>"#,
            fill(&folded(fibre, w, h, sheet.fold))
        ),
        Layer::Fibre => {
            let mut out = fill(&folded(fibre, w, h, sheet.fold));
            if sheet.edges[2] == Edge::Torn {
                scraps(&mut out, w, h, &mut Rng(hand + 40));
            }
            out
        }
        Layer::Face => fill(&folded(face, w, h, sheet.fold)),
        Layer::Rim => {
            let mut out = String::new();
            let edge = folded(fibre, w, h, sheet.fold);
            let _ = write!(
                out,
                r##"<path fill="none" stroke="#fff" stroke-width="1" stroke-linejoin="round" d="{}"/>"##,
                polygon(edge.into_iter())
            );
            if let Some(corner) = sheet.fold {
                let _ = write!(
                    out,
                    r##"<path fill="none" stroke="#fff" stroke-width="1" stroke-linejoin="round" d="{}"/>"##,
                    polygon(fold(w, h, corner).into_iter())
                );
            }
            out
        }
        Layer::Fold => sheet
            .fold
            .map(|corner| fill(&fold(w, h, corner)))
            .unwrap_or_default(),
        Layer::Tape => {
            let mut out = String::new();
            for (i, &(at, tilt)) in sheet.tapes.iter().enumerate() {
                let corner = at == 0.0 || at == 1.0;
                let (half, y) = if corner { (31.0, 3.0) } else { (42.0, -3.0) };
                let x = (at * w).clamp(8.0, (w - 8.0).max(8.0));
                let strip = tape(half, 9.5, &mut Rng(hand * 7 + i as u64));
                let centre = (MARGIN + x, MARGIN + y);
                let strip: Vec<P> = strip
                    .iter()
                    .map(|p| (p.0 + centre.0, p.1 + centre.1))
                    .collect();
                let strip: Vec<P> = turned(&strip, centre, tilt).collect();
                out += &fill(&strip);
            }
            out
        }
    }
}

/// `body`, drawn on the face of the sheet alone.
pub(crate) fn on_face(w: f32, h: f32, hand: u64, body: &str) -> String {
    let sheet = sheet(hand);
    let face = folded(outlines(w, h, &sheet, hand).1, w, h, sheet.fold);
    format!(
        r##"<defs><clipPath id="c"><path d="{}"/></clipPath><radialGradient id="r"><stop offset="0.3" stop-color="#fff" stop-opacity=".45"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient></defs><g clip-path="url(#c)">{body}</g>"##,
        polygon(face.into_iter())
    )
}

/// A strip around the origin with ends cut by the teeth of a dispenser.
fn tape(half: f32, tall: f32, rng: &mut Rng) -> Vec<P> {
    const TEETH: u32 = 5;
    let mut out = Vec::new();
    for end in [1.0, -1.0] {
        for i in 0..=2 * TEETH {
            let t = i as f32 / (2 * TEETH) as f32;
            let tooth = if i % 2 == 0 { 0.0 } else { 2.6 };
            let x = half - tooth + rng.range(-0.4, 0.4);
            out.push((end * x, end * tall * (2.0 * t - 1.0)));
        }
    }
    out
}

/// Bits of paper that fell off under a torn foot.
fn scraps(out: &mut String, w: f32, h: f32, rng: &mut Rng) {
    for i in 0..4 {
        let x = MARGIN + w * rng.range(0.08 + 0.22 * i as f32, 0.22 + 0.22 * i as f32);
        let y = MARGIN + h + rng.range(20.0, 32.0);
        let size = rng.range(1.8, 4.6);
        let turn = rng.next();
        let bit = (0..5).map(|k| {
            let (sin, cos) = (TAU * (turn + k as f32 / 5.0)).sin_cos();
            let r = size * rng.range(0.55, 1.2);
            (x + 1.3 * r * cos, y + 0.8 * r * sin)
        });
        let _ = write!(out, r##"<path fill="#fff" d="{}"/>"##, polygon(bit));
    }
}

/// Smooth noise in -1..1 along a line.
struct Noise(u64);

impl Noise {
    fn at(&self, x: f32, octave: u64) -> f32 {
        let cell = x.floor();
        let value = |c: f32| {
            let seed = (c as i64 as u64)
                .wrapping_mul(0x9E37_79B9)
                .wrapping_add(self.0 * 0x1_0001 + octave * 0x101);
            Rng(seed).range(-1.0, 1.0)
        };
        let t = x - cell;
        let t = t * t * (3.0 - 2.0 * t);
        value(cell) * (1.0 - t) + value(cell + 1.0) * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYERS: [Layer; 7] = [
        Layer::Under,
        Layer::Shadow,
        Layer::Fibre,
        Layer::Face,
        Layer::Rim,
        Layer::Fold,
        Layer::Tape,
    ];

    #[test]
    fn sheets_are_finite_and_repeatable_at_any_size() {
        for (w, h) in [(1.0, 1.0), (60.0, 30.0), (560.0, 480.0)] {
            for hand in 0..SHEETS {
                for layer in LAYERS {
                    let svg = render(layer, w, h, hand);
                    assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
                    assert_eq!(svg, render(layer, w, h, hand));
                }
            }
        }
    }

    #[test]
    fn the_paper_covers_the_popup_and_stays_on_its_canvas() {
        // A rip may reach this far in, less than any popup's padding.
        const RIP: f32 = 12.0;
        let (w, h) = (560.0, 480.0);
        for hand in 0..SHEETS {
            let sheet = sheet(hand);
            let (fibre, face) = outlines(w, h, &sheet, hand);
            for (x, y) in fibre.into_iter().chain(face) {
                let (x, y) = (x - MARGIN, y - MARGIN);
                assert!(x > -MARGIN && x < w + MARGIN && y > -MARGIN && y < h + MARGIN);
                let inside = x > 0.01 && x < w - 0.01 && y > 0.01 && y < h - 0.01;
                assert!(
                    !inside || (sheet.rip.is_some() && y < RIP),
                    "{hand}: {x} {y}"
                );
            }
        }
    }
}
