// SPDX-License-Identifier: MIT OR Apache-2.0
//! Taking the noise out of a finished picture.
//!
//! Every pixel becomes a mean of the pixels around it that look the same, patch against patch
//! (non-local means), where what "the same" means follows from how noisy each one is known to be
//! and from what the eye saw first there: its own colour and the way it faces. After Rousselle,
//! Manzi and Zwicker, "Robust Denoising using Feature and Color Information" (2013).
//!
//! The light is kept in two halves. Each half is cleaned by the likeness found in the other, so
//! that a speck cannot vouch for itself, and one that nothing around bears out is dimmed first.

use crate::film::Film;
use glam::Vec3;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// How far around a pixel others are looked for.
const REACH: i32 = 7;
/// Half the side of the patches that are compared.
const PATCH: usize = 3;
/// Rows each task cleans.
const BAND: usize = 32;
/// How much more than its noise two patches may differ.
const LIGHT: f32 = 0.45;
/// The same for what was seen first, and the least difference that counts.
const SEEN: f32 = 0.6;
const LEAST: f32 = 1e-3;
/// Patches that differ more than this are worth nothing.
const FAR: f32 = 30.0;
/// Pictures with fewer paths than this say too little about their own noise.
const FEWEST: u32 = 4;

/// What helps to tell noise from detail in one pixel, as sums over its paths.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Guide {
    /// The light of every second path.
    half: Vec3,
    /// The light, squared.
    square: Vec3,
    /// The own colour of what is seen.
    color: Vec3,
    /// The way it faces.
    normal: Vec3,
    /// The squares of both.
    spread: [f32; 2],
}

impl Guide {
    pub(crate) fn add(&mut self, light: Vec3, color: Vec3, normal: Vec3, odd: bool) {
        if !odd {
            self.half += light;
        }
        self.square += light * light;
        self.color += color;
        self.normal += normal;
        self.spread[0] += color.length_squared();
        self.spread[1] += normal.length_squared();
    }
}

/// One pixel ready to be compared.
#[derive(Clone, Copy, Default)]
struct Pixel {
    /// Both halves, without the own colour of what is seen.
    light: [Vec3; 2],
    /// How noisy a half is.
    noise: Vec3,
    color: Vec3,
    normal: Vec3,
    unsure: [f32; 2],
}

/// The dark part of a colour, which light is not divided by.
const DARK: f32 = 0.01;

impl Film {
    /// The same picture without its noise. A copy if it did not gather what that takes, and `None`
    /// if `stop` ended it.
    pub fn clean(&self, stop: &AtomicBool) -> Option<Film> {
        let mut out = Film {
            guides: Vec::new(),
            ..self.clone()
        };
        if self.guides.len() != self.sum.len() || self.passes < FEWEST {
            return Some(out);
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let pixels = self.pixels_of(w);
        let sum = &self.sum;
        out.sum
            .par_chunks_mut(w * BAND)
            .enumerate()
            .try_for_each(|(i, rows)| {
                let first = i * BAND;
                let clean = band(&pixels, w, h, first, rows.len() / w, stop)?;
                for (x, (to, c)) in rows.iter_mut().zip(clean).enumerate() {
                    let at = first * w + x;
                    let (Some(p), Some(was)) = (pixels.get(at), sum.get(at)) else {
                        continue;
                    };
                    let c = c * (p.color + DARK) * self.passes as f32;
                    *to = [c.x, c.y, c.z, was[3]];
                }
                Some(())
            })?;
        Some(out)
    }

    fn pixels_of(&self, w: usize) -> Vec<Pixel> {
        let n = self.passes as f32;
        let halves = [self.passes.div_ceil(2) as f32, (self.passes / 2) as f32];
        let mut all: Vec<Pixel> = self
            .sum
            .par_iter()
            .zip(&self.guides)
            .map(|(sum, g)| {
                let light = Vec3::new(sum[0], sum[1], sum[2]);
                let (color, normal) = (g.color / n, g.normal / n);
                let own = color + DARK;
                let mean = light / n;
                // Of one path, and so of the mean of half of them.
                let noise = (g.square / n - mean * mean).max(Vec3::ZERO) * n / (n - 1.0);
                let unsure =
                    |sum: f32, mean: Vec3| (sum / n - mean.length_squared()).max(0.0) / (n - 1.0);
                Pixel {
                    light: [g.half / halves[0] / own, (light - g.half) / halves[1] / own],
                    noise: noise / halves[1] / (own * own),
                    color,
                    normal,
                    unsure: [unsure(g.spread[0], color), unsure(g.spread[1], normal)],
                }
            })
            .collect();
        // How noisy a pixel is is itself noisy: its neighbours know better.
        let raw: Vec<Vec3> = all.iter().map(|p| p.noise).collect();
        all.par_iter_mut().enumerate().for_each(|(i, p)| {
            let (x, y) = (i % w, i / w);
            let (mut sum, mut count) = (Vec3::ZERO, 0.0);
            for v in y.saturating_sub(1)..=y + 1 {
                for u in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    if let Some(n) = raw.get(v * w + u) {
                        sum += *n;
                        count += 1.0;
                    }
                }
            }
            p.noise = sum / count;
        });
        without_specks(&mut all, w);
        all
    }
}

/// Tames light that a single path brought and that nothing around bears out: a light seen in a
/// mirror by chance, say. Its fair share among so many pixels would show as a square.
fn without_specks(pixels: &mut [Pixel], w: usize) {
    const NEAR: usize = 1;
    const AROUND: usize = 5;
    let h = pixels.len() / w.max(1);
    let was: Vec<[f32; 2]> = pixels
        .iter()
        .map(|p| p.light.map(|l| l.element_sum()))
        .collect();
    let window = |i: usize, reach: usize| {
        let (x, y) = (i % w, i / w);
        let rows = y.saturating_sub(reach)..=(y + reach).min(h - 1);
        rows.flat_map(move |v| {
            (x.saturating_sub(reach)..=(x + reach).min(w - 1)).map(move |u| v * w + u)
        })
    };
    pixels.par_iter_mut().enumerate().for_each(|(i, p)| {
        for half in 0..2 {
            let own = was[i][half];
            // The other half saw it too.
            let most = window(i, NEAR).map(|j| was[j][1 - half]);
            let most = most.fold(0.0, f32::max) * 2.0;
            if own <= most {
                continue;
            }
            let others = window(i, AROUND).filter(|j| *j != i);
            let (sum, n) =
                others.fold((0.0, 0.0), |(s, n), j| (s + was[j][0] + was[j][1], n + 2.0));
            let top = (sum / f32::max(n, 1.0) * 10.0).max(most);
            if own > top {
                p.light[half] *= top / own;
            }
        }
    });
}

/// How much two values differ beyond what their noise explains, and not at all if it does.
fn apart(a: Vec3, b: Vec3, na: Vec3, nb: Vec3) -> f32 {
    let d = a - b;
    let over = d * d - (na + nb.min(na));
    (over / (1e-8 + LIGHT * LIGHT * (na + nb))).element_sum() / 3.0
}

fn unlike(a: Vec3, b: Vec3, na: f32, nb: f32) -> f32 {
    let over = (a - b).length_squared() - (na + nb.min(na));
    over / (SEEN * SEEN * (na + nb).max(LEAST))
}

/// `count` rows from `first` on.
fn band(
    pixels: &[Pixel],
    w: usize,
    h: usize,
    first: usize,
    count: usize,
    stop: &AtomicBool,
) -> Option<Vec<Vec3>> {
    let tall = count + 2 * PATCH;
    let clamp = |v: i64, n: usize| v.clamp(0, n as i64 - 1) as usize;
    let row = |y: usize| pixels.get(y * w..(y + 1) * w);
    let mut sums = vec![[Vec3::ZERO; 2]; w * count];
    let mut weights = vec![[0f32; 2]; w * count];
    // How far apart pixels are, those of the patches around the band too, and then summed along
    // the rows.
    let mut gaps = vec![[0f32; 2]; w * tall];
    let mut along = vec![[0f32; 2]; w * tall];
    for dy in -REACH..=REACH {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        for dx in -REACH..=REACH {
            for (k, gaps) in gaps.chunks_exact_mut(w).enumerate() {
                let y = clamp((first + k) as i64 - PATCH as i64, h);
                let there = row(clamp(y as i64 + i64::from(dy), h))?;
                for (x, (p, g)) in row(y)?.iter().zip(gaps).enumerate() {
                    let q = there.get(clamp(x as i64 + i64::from(dx), w))?;
                    // Limited, so that one speck does not decide over the whole patch.
                    *g = [0, 1]
                        .map(|i| apart(p.light[i], q.light[i], p.noise, q.noise).clamp(-FAR, 1e3));
                }
            }
            for (gaps, along) in gaps.chunks_exact(w).zip(along.chunks_exact_mut(w)) {
                for (x, a) in along.iter_mut().enumerate() {
                    let mut s = [0.0; 2];
                    for u in 0..=2 * PATCH {
                        let g = gaps[clamp((x + u) as i64 - PATCH as i64, w)];
                        s = [s[0] + g[0], s[1] + g[1]];
                    }
                    *a = s;
                }
            }
            for k in 0..count {
                let y = first + k;
                let v = y as i64 + i64::from(dy);
                if v < 0 || v >= h as i64 {
                    continue;
                }
                let (here, there) = (row(y)?, row(v as usize)?);
                let from = (-dx).max(0) as usize;
                let to = (w as i64 - i64::from(dx.max(0))).max(0) as usize;
                for x in from..to {
                    let (p, q) = (
                        here.get(x)?,
                        there.get((x as i64 + i64::from(dx)) as usize)?,
                    );
                    let mut s = [0.0; 2];
                    for u in 0..=2 * PATCH {
                        let a = along[(k + u) * w + x];
                        s = [s[0] + a[0], s[1] + a[1]];
                    }
                    let seen = unlike(p.color, q.color, p.unsure[0], q.unsure[0]).max(unlike(
                        p.normal,
                        q.normal,
                        p.unsure[1],
                        q.unsure[1],
                    ));
                    let side = (2 * PATCH + 1) as f32;
                    for i in 0..2 {
                        let d = (s[i] / (side * side)).max(seen).max(0.0);
                        if d < FAR {
                            let much = (-d).exp();
                            // What one half finds alike is used on the other.
                            sums[k * w + x][1 - i] += q.light[1 - i] * much;
                            weights[k * w + x][1 - i] += much;
                        }
                    }
                }
            }
        }
    }
    let clean = sums.iter().zip(&weights).map(|(s, w)| {
        // A pixel is always like itself, so neither weight is nothing.
        (s[0] / w[0].max(1e-9) + s[1] / w[1].max(1e-9)) * 0.5
    });
    Some(clean.collect())
}
