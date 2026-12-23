// SPDX-License-Identifier: MIT OR Apache-2.0
//! A picture as the light from all around. Its bright parts are looked at more often: a small sun
//! gives most of the light, and rays sent out evenly would hardly ever meet it.

use glam::{Vec2, Vec3};
use relieve_scene::{place_around, Around, World};
use std::f32::consts::{PI, TAU};

/// The finest table of where the light is. Smaller than that, the light of a cell is taken as even
/// for choosing, though not for what is seen.
const CELLS: (u32, u32) = (1024, 512);

pub(crate) struct Sky {
    around: Around,
    strength: f32,
    /// The sine and cosine of its turn.
    turn: Vec2,
    wide: usize,
    high: usize,
    /// Running sums of the light: of the rows, and within each.
    rows: Vec<f32>,
    cells: Vec<f32>,
    /// All of it: what falls on a square metre that could face everywhere at once.
    power: f32,
}

fn bright(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// Which step of the running sums `u` falls on, and how far along it.
fn pick(sums: &[f32], u: f32) -> (usize, f32) {
    let u = u * sums.last().copied().unwrap_or(0.0);
    let i = sums
        .partition_point(|s| *s <= u)
        .min(sums.len().saturating_sub(1));
    let from = if i == 0 { 0.0 } else { sums[i - 1] };
    let step = sums.get(i).map_or(0.0, |s| s - from);
    let on = if step > 0.0 { (u - from) / step } else { 0.5 };
    (i, on.clamp(0.0, 0.999_999))
}

impl Sky {
    pub fn new(around: Around, w: &World) -> Sky {
        let (wide, high) = (around.width.min(CELLS.0), around.height.min(CELLS.1));
        let small = around.at_size(wide, high);
        let (wide, high) = (wide as usize, high as usize);
        let mut rows = Vec::with_capacity(high);
        let mut cells = Vec::with_capacity(wide * high);
        let mut all = 0.0f64;
        for (y, row) in small.light.chunks(wide).enumerate() {
            let mut sum = 0.0f64;
            // What is seen goes smoothly from pixel to pixel, so a cell also shows its neighbours.
            let at = |y: usize, x: usize| small.light.get(y * wide + x).map_or(0.0, |l| bright(*l));
            let (above, below) = (y.saturating_sub(1), (y + 1).min(high - 1));
            let down = |x: usize| 0.75 * at(y, x) + 0.125 * (at(above, x) + at(below, x));
            for x in 0..row.len() {
                let sides = down((x + wide - 1) % wide) + down((x + 1) % wide);
                sum += f64::from(0.75 * down(x) + 0.125 * sides);
                cells.push(sum as f32);
            }
            all += sum * f64::from(cell_size(y, wide, high));
            rows.push(all as f32);
        }
        let strength = w.strength.max(0.0);
        Sky {
            power: all as f32 * strength,
            around,
            strength,
            turn: Vec2::from_angle(w.turn.to_radians()),
            wide,
            high,
            rows,
            cells,
        }
    }

    pub fn power(&self) -> f32 {
        self.power
    }

    /// A direction in the scene as one in the picture.
    fn inwards(&self, d: Vec3) -> Vec3 {
        let t = self.turn;
        Vec3::new(d.x * t.x + d.y * t.y, d.y * t.x - d.x * t.y, d.z)
    }

    pub fn light(&self, d: Vec3) -> Vec3 {
        self.around.at(self.inwards(d)) * self.strength
    }

    /// Chooses a direction, and says how likely it was, per steradian.
    pub fn aim(&self, u: Vec2) -> (Vec3, f32) {
        let (y, down) = pick(&self.rows, u.y);
        let row = self.row(y);
        let (x, across) = pick(row, u.x);
        // Evenly over the cell as it lies on the sphere.
        let (top, low) = ends(y, self.high);
        let z = top + (low - top) * down;
        let p = Vec2::new((x as f32 + across) / self.wide as f32, 0.0);
        let flat = (1.0 - z * z).max(0.0).sqrt();
        let (s, c) = ((p.x - 0.5) * TAU).sin_cos();
        let t = self.turn;
        let d = Vec3::new(s * flat, c * flat, z);
        let d = Vec3::new(d.x * t.x - d.y * t.y, d.y * t.x + d.x * t.y, d.z);
        (d, self.chance_of(x, y))
    }

    fn row(&self, y: usize) -> &[f32] {
        self.cells
            .get(y * self.wide..(y + 1) * self.wide)
            .unwrap_or_default()
    }

    fn chance_of(&self, x: usize, y: usize) -> f32 {
        let row = self.row(y);
        let Some(to) = row.get(x) else { return 0.0 };
        let from = if x == 0 { 0.0 } else { row[x - 1] };
        let all = self.rows.last().copied().unwrap_or(0.0);
        if all > 0.0 {
            (to - from) / all
        } else {
            0.0
        }
    }

    /// How likely [`Sky::aim`] is to choose a direction, per steradian.
    pub fn chance(&self, d: Vec3) -> f32 {
        let p = place_around(self.inwards(d));
        let at = |v: f32, n: usize| ((v * n as f32) as usize).min(n - 1);
        self.chance_of(at(p.x, self.wide), at(p.y, self.high))
    }
}

/// The heights at which a row of cells begins and ends.
fn ends(y: usize, high: usize) -> (f32, f32) {
    let z = |y: usize| (y as f32 / high as f32 * PI).cos();
    (z(y), z(y + 1))
}

/// The part of the sphere each cell of a row covers, in steradians.
fn cell_size(y: usize, wide: usize, high: usize) -> f32 {
    let (top, low) = ends(y, high);
    (top - low) * TAU / wide as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::Sampler;
    use relieve_scene::direction_around;

    fn picture() -> Around {
        let (width, height) = (32, 16);
        let light = (0..width * height)
            .map(|i| Vec3::splat(((i * 37 % 11) as f32 - 4.0).max(0.0)))
            .collect();
        Around {
            width,
            height,
            light,
        }
    }

    #[test]
    fn a_direction_and_its_place_are_the_same() {
        assert!((direction_around(Vec2::splat(0.5)) - Vec3::Y).length() < 1e-6);
        assert!((direction_around(Vec2::new(0.75, 0.5)) - Vec3::X).length() < 1e-6);
        for i in 1..200 {
            let p = Vec2::new((i as f32 * 0.31 + 0.005) % 1.0, i as f32 / 200.0);
            assert!(
                (place_around(direction_around(p)) - p).length() < 1e-5,
                "{p}"
            );
        }
        assert!(place_around(Vec3::ZERO).is_finite());
    }

    #[test]
    fn chances_add_up_and_agree() {
        for turn in [0.0, 70.0] {
            let w = World {
                strength: 2.0,
                turn,
                ..World::default()
            };
            let s = Sky::new(picture(), &w);
            // Over evenly spread directions the chances add up to one.
            let n = 200_000;
            let mut sum = 0.0f64;
            let mut light = 0.0f64;
            for i in 0..n {
                let mut r = Sampler::new(7, i);
                let d = crate::sample::cone(r.two(), -1.0);
                sum += f64::from(s.chance(d));
                light += f64::from(bright(s.light(d)));
            }
            let sphere = 2.0 * f64::from(TAU) / f64::from(n);
            assert!((sum * sphere - 1.0).abs() < 0.01, "{}", sum * sphere);
            // And looking where the light is gives the same light.
            let (mut covered, mut apart) = (0.0f64, 0);
            for i in 0..n {
                let mut r = Sampler::new(9, i);
                let (d, p) = s.aim(r.two());
                assert!((d.length() - 1.0).abs() < 1e-4 && p > 0.0);
                // On the very edge of a cell, rounding may say it is the next one.
                apart += u32::from((s.chance(d) - p).abs() > 1e-3 * p);
                covered += f64::from(1.0 / p) / f64::from(n);
            }
            assert!(apart < n / 1000, "{apart}");
            // No light is left where it never looks.
            let all = f64::from(2.0 * TAU);
            assert!((covered - all).abs() < 0.05 * all, "{covered} of {all}");
            assert!((light * sphere - f64::from(s.power())).abs() < 0.03 * light * sphere);
        }
    }

    #[test]
    fn darkness_is_no_trouble() {
        let mut dark = picture();
        dark.light.fill(Vec3::ZERO);
        let s = Sky::new(dark, &World::default());
        assert_eq!(s.power(), 0.0);
        assert!(s.aim(Vec2::splat(0.3)).0.is_finite());
        assert_eq!(s.chance(Vec3::Y), 0.0);
    }
}
