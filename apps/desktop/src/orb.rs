//! The loading orb: the "shaping" state of Thinking Orbs, a dotted outline that holds a
//! circle, then a triangle, then a square, morphing from each into the next.
//!
//! Ported from `thinking-orbs` 0.3.2 (`frameMorph` and its 64 px preset), by Jakub
//! Antalik, MIT licensed: <https://github.com/Jakubantalik/Libraries.dev>. The notice is
//! in `assets/THINKING-ORBS-LICENSE`.
//!
//! The library repaints a canvas every frame. Rune has no per-frame painting hook, so here
//! each dot is its own element on a repeating keyframe track, the geometry sampled once at
//! display rate over one cycle. The renderer plays the tracks on its own clock, without
//! rebuilding the view, and holds the first pose (the circle) under Reduce Motion.

use std::sync::OnceLock;

use rune::{Beat, Color, El, Easing, LoopSpec, Sequence, el};

/// The 64 px preset: its own design, not a scale of another size.
pub const SIZE: f32 = 64.0;
/// The preset's speed: shape-seconds per real second.
const SPEED: f64 = 2.405;
/// The preset's density, on the 34 dots of the base outline.
const DENSITY: f64 = 0.702;
/// The preset's dot-radius scale, on the base `rDot` of 0.021.
const RADIUS: f64 = 0.395;
/// How far the outline reaches past the base shapes.
const SPREAD: f64 = 1.45;
const R_DOT: f64 = 0.021;
const R_MIN: f64 = 0.25;
/// Each shape holds, then morphs into the next, in shape-seconds.
const HOLD: f64 = 1.4;
const MORPH: f64 = 0.9;
const SEGMENT: f64 = HOLD + MORPH;
const SHAPES: usize = 3;
/// Points along the outline the dots are spaced over.
const SAMPLES: usize = 160;
/// Beats per real second along each dot's track.
const BEAT_RATE: f64 = 60.0;
/// Ink: near-white on a dark theme, near-black on a light one, as the library's `white`
/// of 0.1 is.
const INK: f64 = 0.1;

/// The loading orb, `SIZE` points square. `dark` is whether the window's theme is.
pub fn orb(dark: bool) -> El {
    let grey = if dark { 1.0 - INK } else { INK } as f32;
    // A neutral grey is the same in Display P3 as in sRGB, where the library draws it.
    let color = Color::p3(grey, grey, grey);
    let diameter = (2.0 * dot_radius()) as f32;
    let corner = SIZE / 2.0 - diameter / 2.0;
    el()
        .key("orb")
        .role("progressbar")
        .label("Loading")
        .size(SIZE, SIZE)
        .children(tracks().iter().enumerate().map(|(index, beats)| {
            el().key(format!("orb/{index}"))
                .size(diameter, diameter)
                .radius(diameter / 2.0)
                .fill(color)
                .absolute(corner, corner)
                .looping(LoopSpec::sequence(Sequence::new(beats).repeating()))
        }))
}

fn dot_count() -> usize {
    ((34.0 * DENSITY).round() as usize).max(6)
}

/// In points: the library's `max(0.35, re * size)`, then its floor of `rMin`.
fn dot_radius() -> f64 {
    (R_DOT * RADIUS * 1.35 * SPREAD * f64::from(SIZE)).max(0.35).max(R_MIN)
}

/// Each dot's track: its offset from the centre at every beat of one cycle.
fn tracks() -> &'static [Vec<Beat>] {
    static TRACKS: OnceLock<Vec<Vec<Beat>>> = OnceLock::new();
    TRACKS.get_or_init(|| {
        let period = SEGMENT * SHAPES as f64 / SPEED;
        let beats = (period * BEAT_RATE).ceil() as usize;
        let mut tracks = vec![Vec::with_capacity(beats + 1); dot_count()];
        for beat in 0..=beats {
            let at = period * beat as f64 / beats as f64;
            let dots = frame(at * SPEED);
            for (track, [x, y]) in tracks.iter_mut().zip(dots) {
                track.push(Beat::new(at).translate(x as f32, y as f32).easing(Easing::LINEAR));
            }
        }
        tracks
    })
}

/// Where each dot is, in points from the centre, at `t` shape-seconds: `frameMorph`.
fn frame(t: f64) -> Vec<[f64; 2]> {
    let cycle = t % (SEGMENT * SHAPES as f64);
    let shape = ((cycle / SEGMENT) as usize).min(SHAPES - 1);
    let local = cycle - shape as f64 * SEGMENT;
    let blend = if local > HOLD { smooth((local - HOLD) / MORPH) } else { 0.0 };
    let points: Vec<[f64; 2]> = (0..SAMPLES)
        .map(|i| {
            let f = i as f64 / SAMPLES as f64;
            let [ax, ay] = outline(shape, f);
            let [bx, by] = outline((shape + 1) % SHAPES, f);
            [(ax + (bx - ax) * blend) * SPREAD, (ay + (by - ay) * blend) * SPREAD]
        })
        .collect();
    let lengths: Vec<f64> = (0..SAMPLES).map(|i| distance(points[i], points[(i + 1) % SAMPLES])).collect();
    let total: f64 = lengths.iter().sum();
    let pulse = 1.0 + 0.02 * (local * 3.1).sin();
    let size = f64::from(SIZE);
    let count = dot_count();
    let (mut segment, mut walked) = (0, 0.0);
    (0..count)
        .map(|k| {
            let target = k as f64 / count as f64 * total;
            while walked + lengths[segment] < target && segment < SAMPLES - 1 {
                walked += lengths[segment];
                segment += 1;
            }
            let [ax, ay] = points[segment];
            let [bx, by] = points[(segment + 1) % SAMPLES];
            let f = if lengths[segment] > 0.0 { ((target - walked) / lengths[segment]).min(1.0) } else { 0.0 };
            [(ax + (bx - ax) * f) * pulse * size, (ay + (by - ay) * f) * pulse * size]
        })
        .collect()
}

/// A point `f` of the way round shape `shape`, starting at the top, in units of the size.
fn outline(shape: usize, f: f64) -> [f64; 2] {
    const TRIANGLE: &[[f64; 2]] = &[[0.0, -0.26], [0.24, 0.16], [-0.24, 0.16]];
    const SQUARE: &[[f64; 2]] = &[[0.0, -0.2], [0.2, -0.2], [0.2, 0.2], [-0.2, 0.2], [-0.2, -0.2]];
    match shape {
        0 => {
            let a = -std::f64::consts::FRAC_PI_2 + f * std::f64::consts::TAU;
            [a.cos() * 0.24, a.sin() * 0.24]
        }
        1 => along(TRIANGLE, f),
        _ => along(SQUARE, f),
    }
}

/// A point `f` of the way round the closed polygon `corners`, by length.
fn along(corners: &[[f64; 2]], f: f64) -> [f64; 2] {
    let n = corners.len();
    let lengths: Vec<f64> = (0..n).map(|i| distance(corners[i], corners[(i + 1) % n])).collect();
    let mut target = f * lengths.iter().sum::<f64>();
    let mut i = 0;
    while target > lengths[i] && i < n - 1 {
        target -= lengths[i];
        i += 1;
    }
    let [ax, ay] = corners[i];
    let [bx, by] = corners[(i + 1) % n];
    let f = if lengths[i] > 0.0 { (target / lengths[i]).min(1.0) } else { 0.0 };
    [ax + (bx - ax) * f, ay + (by - ay) * f]
}

fn distance([ax, ay]: [f64; 2], [bx, by]: [f64; 2]) -> f64 {
    (bx - ax).hypot(by - ay)
}

fn smooth(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preset_draws_24_dots_about_a_point_across() {
        assert_eq!(dot_count(), 24);
        assert!((dot_radius() - 1.039).abs() < 0.001, "{}", dot_radius());
    }

    /// Each shape is held as itself: the circle's dots all sit at one radius, the triangle's
    /// first dot is at its apex, and the square's all lie on its edges.
    #[test]
    fn it_holds_a_circle_then_a_triangle_then_a_square() {
        let radius = 0.24 * SPREAD * f64::from(SIZE);
        for [x, y] in frame(0.0) {
            assert!((x.hypot(y) - radius).abs() < 0.2, "a circle: {x},{y}");
        }
        let triangle = frame(SEGMENT + 0.0);
        assert!((triangle[0][1] + 0.26 * SPREAD * f64::from(SIZE)).abs() < 0.01, "from its apex: {:?}", triangle[0]);
        let half = 0.2 * SPREAD * f64::from(SIZE);
        for [x, y] in frame(2.0 * SEGMENT) {
            let on_edge = (x.abs() - half).abs() < 0.01 || (y.abs() - half).abs() < 0.01;
            assert!(on_edge && x.abs() <= half + 0.01 && y.abs() <= half + 0.01, "on the square: {x},{y}");
        }
    }

    /// Halfway through a morph each dot is between where it was and where it goes.
    #[test]
    fn a_morph_moves_each_dot_from_one_outline_to_the_next() {
        let before = frame(HOLD);
        let middle = frame(HOLD + MORPH / 2.0);
        let after = frame(SEGMENT - 1e-9);
        let pulse = |t: f64| 1.0 + 0.02 * (t * 3.1).sin();
        for k in [0, 6, 12, 18] {
            let [bx, by] = before[k].map(|v| v / pulse(HOLD));
            let [ax, ay] = after[k].map(|v| v / pulse(SEGMENT));
            let [mx, my] = middle[k].map(|v| v / pulse(HOLD + MORPH / 2.0));
            assert!(mx >= bx.min(ax) - 0.5 && mx <= bx.max(ax) + 0.5, "dot {k}: {bx} {mx} {ax}");
            assert!(my >= by.min(ay) - 0.5 && my <= by.max(ay) + 0.5, "dot {k}: {by} {my} {ay}");
        }
    }

    #[test]
    fn every_track_is_one_cycle_that_rune_accepts() {
        let tracks = tracks();
        assert_eq!(tracks.len(), 24);
        let period = SEGMENT * SHAPES as f64 / SPEED;
        for track in tracks {
            assert_eq!(track[0].at, 0.0);
            assert!((track.last().unwrap().at - period).abs() < 1e-9);
            let _ = Sequence::new(track).repeating();
        }
    }
}
