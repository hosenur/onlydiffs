//! Native port of Bencho's MIT-licensed ASCII Wake (https://bencho.dev/blocks/ascii-wake).

use rune::tok::Family;
use rune::{Color, El, TextStyle, el, text};
use std::sync::OnceLock;
use std::time::Duration;

use crate::State;

pub const WIDTH: f32 = 360.0;
const HEIGHT: f32 = 240.0;
const CELL_W: f32 = 6.2;
const CELL_H: f32 = 8.2;
const COLS: usize = 57;
const ROWS: usize = 29;
const RADIUS: f32 = 41.0;
const RING_S: f64 = 2.2;
const COLD: f32 = 0.04;
const GLYPHS: [&str; 10] = [" ", ".", ":", "-", "=", "+", "*", "#", "%", "@"];
const FONT: TextStyle = TextStyle::new(10.0, 500.0).family(Family::SystemMono);
const FRAME: Duration = Duration::from_millis(16);
type Point = [f32; 2];

struct Cell {
    point: Point,
    mask: f32,
}

fn density([x, y]: Point) -> f32 {
    let r = 112.0;
    let c = (std::f32::consts::PI / 6.0).cos() * r;
    let h = r / 2.0;
    let along = |[ox, oy]: Point, [px, py]: Point, [qx, qy]: Point| {
        let (ax, ay, bx, by) = (px - ox, py - oy, qx - ox, qy - oy);
        let (dx, dy) = (x - ox, y - oy);
        let det = ax * by - ay * bx;
        let (s, t) = ((dx * by - dy * bx) / det, (ax * dy - ay * dx) / det);
        ((0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t)).then_some((s, t))
    };
    let lit = |v| 0.35 + 0.65 * v;
    let seam = |v| v < 0.045;
    if let Some((s, t)) = along([0.0, -r], [c, -h], [-c, -h]) {
        if seam(1.0 - s) || seam(1.0 - t) {
            1.0
        } else {
            lit(0.96 - 0.1 * (s + t) / 2.0)
        }
    } else if let Some((s, t)) = along([-c, -h], [0.0, 0.0], [-c, h]) {
        if seam(s) { 1.0 } else { lit(0.56 - 0.12 * t) }
    } else if let Some((s, t)) = along([0.0, 0.0], [c, -h], [0.0, r]) {
        if seam(s) || seam(t) {
            1.0
        } else {
            lit(0.13 - 0.05 * s)
        }
    } else {
        0.0
    }
}

/// A small, static version for the project rail's home button.
pub fn mark(ink: Color) -> El {
    let dots = (0..9).flat_map(|row| {
        (0..9).filter_map(move |col| {
            let x = (col as f32 + 0.5 + (row % 2) as f32 * 0.5) * 2.0;
            let y = (row as f32 + 0.5) * 2.2;
            let mask = density([(x - 9.5) * 12.4, (y - 9.9) * 11.8]);
            if mask == 0.0 {
                return None;
            }
            let r = 0.88 * mask.sqrt();
            Some(
                el().size(r * 2.0, r * 2.0)
                    .radius(r)
                    .fill(ink)
                    .absolute(x - r, y - r),
            )
        })
    });
    el().size(19.0, 20.0).a11y_hidden().children(dots)
}

fn cells() -> &'static [Cell] {
    static CELLS: OnceLock<Vec<Cell>> = OnceLock::new();
    CELLS.get_or_init(|| {
        let ox = (WIDTH - COLS as f32 * CELL_W) / 2.0;
        let oy = (HEIGHT - ROWS as f32 * CELL_H) / 2.0;
        (0..ROWS)
            .flat_map(|j| {
                (0..COLS).map(move |i| {
                    let point = [
                        ox + (i as f32 + 0.5 + (j % 2) as f32 * 0.5) * CELL_W,
                        oy + (j as f32 + 0.5) * CELL_H,
                    ];
                    Cell {
                        mask: density([point[0] - WIDTH / 2.0, point[1] - HEIGHT / 2.0]),
                        point,
                    }
                })
            })
            .collect()
    })
}

#[derive(Default)]
pub struct Wake {
    heat: Vec<f32>,
    hand: Option<Point>,
    inside: bool,
    near: f32,
    rings: Vec<(Point, f64)>,
    time: Option<f64>,
    deal: u32,
    shuffle_at: f64,
}

fn distance_sq(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

fn heat_at(distance_sq: f32) -> f32 {
    (1.0 - distance_sq / RADIUS.powi(2)).max(0.0).powi(2)
}

impl Wake {
    fn move_to(&mut self, point: Point, now: f64) {
        let from = self.hand.filter(|_| self.inside).unwrap_or(point);
        self.inside = true;
        self.hand = Some(point);
        self.time.get_or_insert(now);
        self.heat.resize(cells().len(), 0.0);
        let steps = (distance_sq(from, point).sqrt() / (RADIUS / 3.0))
            .ceil()
            .max(1.0) as u32;
        for k in 1..=steps {
            let f = k as f32 / steps as f32;
            let at = [
                from[0] + (point[0] - from[0]) * f,
                from[1] + (point[1] - from[1]) * f,
            ];
            for (cell, heat) in cells().iter().zip(&mut self.heat) {
                if cell.mask > 0.0 {
                    *heat = (*heat + 0.5 * heat_at(distance_sq(at, cell.point))).min(1.0);
                }
            }
        }
    }

    pub fn tick(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        let Some(previous) = self.time else {
            return false;
        };
        if now <= previous {
            tx.wake_after(FRAME);
            return false;
        }
        let dt = (now - previous).min(0.05) as f32;
        let keep = (-dt * 3.0 / 1.2).exp();
        let mut warm = false;
        for heat in &mut self.heat {
            *heat *= keep;
            if *heat < 0.003 {
                *heat = 0.0
            } else {
                warm = true;
            }
        }
        self.rings.retain(|&(_, start)| now - start < RING_S);
        let target = if self.inside { 1.0 } else { 0.0 };
        self.near += (target - self.near) * (1.0 - 0.004_f32.powf(dt));
        if now >= self.shuffle_at {
            self.deal = self.deal.wrapping_add(1);
            self.shuffle_at = now + 0.07;
        }
        if warm || !self.rings.is_empty() || (target - self.near).abs() >= 0.004 {
            self.time = Some(now);
            tx.wake_after(FRAME);
        } else {
            self.near = target;
            self.time = None;
        }
        true
    }

    fn elements(&self, reduced: bool) -> impl Iterator<Item = El> + '_ {
        let rings: Vec<_> = self
            .rings
            .iter()
            .map(|&(point, start)| {
                let p = ((self.time.unwrap_or(start) - start) / RING_S).clamp(0.0, 1.0) as f32;
                (
                    point,
                    8.0 + (1.0 - (1.0 - p).powi(3)) * 260.0,
                    0.6 * (1.0 - p).powi(2) * (p * 6.0).min(1.0),
                )
            })
            .collect();
        cells()
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.mask > 0.0)
            .map(move |(i, cell)| {
                let mut pos = cell.point;
                let mut heat = 0.0;
                if !reduced {
                    heat = self.heat.get(i).copied().unwrap_or(0.0);
                    if let Some(hand) = self.hand {
                        let d2 = distance_sq(hand, pos);
                        heat = heat.max(0.95 * self.near * heat_at(d2));
                        let falloff = (1.0 - d2 / (RADIUS * 2.0).powi(2)).max(0.0);
                        let d = d2.sqrt();
                        if d > 0.0 {
                            let pull = (d * 0.6).min(14.0 * 0.4 * self.near * falloff.powi(2)) / d;
                            for axis in 0..2 {
                                pos[axis] += (hand[axis] - pos[axis]) * pull;
                            }
                        }
                    }
                    for &(at, radius, amp) in &rings {
                        let d = (distance_sq(cell.point, at).sqrt() - radius) / 24.0;
                        if d.abs() < 2.5 {
                            heat += amp * (-d * d).exp();
                        }
                    }
                    heat *= 0.55 + 0.45 * cell.mask;
                }
                let mut step = heat.min(1.0) * 9.0 + 0.5;
                if heat > COLD {
                    let h = (i as u32)
                        .wrapping_mul(374_761_393)
                        .wrapping_add(self.deal.wrapping_mul(668_265_263));
                    let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
                    let noise = (h ^ (h >> 16)) as f32 / u32::MAX as f32;
                    step += (noise - 0.5) * 1.6 * (heat * 2.0).min(1.0);
                }
                let glyph = (step as usize).clamp(1, 9);
                if heat <= COLD || glyph == 1 {
                    let r = (CELL_W.min(CELL_H) * 0.44 * cell.mask.sqrt()).max(0.45);
                    el().size(r * 2.0, r * 2.0)
                        .radius(r)
                        .fill(Color::WHITE)
                        .absolute(pos[0] - r, pos[1] - r)
                } else {
                    el().size(14.0, 14.0)
                        .center()
                        .absolute(pos[0] - 7.0, pos[1] - 7.0)
                        .child(text(GLYPHS[glyph]).font(FONT).color(Color::WHITE))
                }
            })
    }
}

pub fn view(state: &State, reduced: bool) -> El {
    let cube = el()
        .key("ascii-wake")
        .size(WIDTH, HEIGHT)
        .role("img")
        .label("Cube drawn in ASCII dots")
        .children(state.wake.elements(reduced));
    if reduced {
        return cube;
    }
    cube.press_on_down()
        .on_pointer_move_local(|state: &mut State, point, tx| {
            state.wake.move_to([point.x, point.y], tx.clock());
            tx.wake_after(FRAME);
        })
        .on_hover_change(|state: &mut State, inside, tx| {
            if !inside && state.wake.inside {
                state.wake.inside = false;
                state.wake.time.get_or_insert(tx.clock());
                tx.wake_after(FRAME);
            }
        })
        .on_press_tx(|state: &mut State, tx| {
            if let Some(point) = tx.press_point() {
                let now = tx.clock();
                state.wake.rings.push(([point.x, point.y], now));
                state.wake.time.get_or_insert(now);
                tx.wake_after(FRAME);
            }
        })
}
