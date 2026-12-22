// SPDX-License-Identifier: MIT OR Apache-2.0
//! Numbers for choosing light paths, spread more evenly than chance would: Sobol points with
//! Owen's scrambling by hashing (Burley, “Practical Hash-based Owen Scrambling”, 2020).

use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// The numbers of one path.
pub struct Sampler {
    index: u32,
    seed: u32,
}

fn mix(mut v: u32) -> u32 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb_352d);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846c_a68b);
    v ^ (v >> 16)
}

/// Scrambles the bits so that each only depends on those above it.
fn owen(v: u32, seed: u32) -> u32 {
    let mut v = v.reverse_bits();
    v ^= v.wrapping_mul(0x3d20_adea);
    v = v.wrapping_add(seed);
    v = v.wrapping_mul((seed >> 16) | 1);
    v ^= v.wrapping_mul(0x0552_6c56);
    v ^= v.wrapping_mul(0x53a2_2864);
    v.reverse_bits()
}

/// The second Sobol dimension; the first is the reversed index.
fn second(mut i: u32) -> u32 {
    let mut out = 0;
    let mut v = 1u32 << 31;
    while i != 0 {
        if i & 1 != 0 {
            out ^= v;
        }
        i >>= 1;
        v ^= v >> 1;
    }
    out
}

fn unit(v: u32) -> f32 {
    // The top 24 bits, so that the result is always below one.
    (v >> 8) as f32 * (1.0 / 16_777_216.0)
}

impl Sampler {
    pub fn new(pixel: u32, pass: u32) -> Sampler {
        Sampler {
            index: pass,
            seed: mix(pixel.wrapping_add(0x9e37_79b9)),
        }
    }

    /// Two numbers from 0 up to 1.
    pub fn two(&mut self) -> Vec2 {
        self.seed = mix(self.seed.wrapping_add(0x9e37_79b9));
        let s = self.seed;
        // Each pair takes the points in an order of its own.
        let i = owen(self.index, s);
        Vec2::new(
            unit(owen(i.reverse_bits(), mix(s ^ 0xa511_e9b3))),
            unit(owen(second(i), mix(s ^ 0x6380_0b4f))),
        )
    }

    /// One number from 0 up to 1.
    pub fn one(&mut self) -> f32 {
        self.two().x
    }
}

/// Two directions square to `n` and to each other (Duff and others, 2017).
pub fn basis(n: Vec3) -> (Vec3, Vec3) {
    let s = 1f32.copysign(n.z);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    (
        Vec3::new(1.0 + s * n.x * n.x * a, s * b, -s * n.x),
        Vec3::new(b, s + n.y * n.y * a, -n.y),
    )
}

/// A point in the unit disc, evenly.
pub fn disc(u: Vec2) -> Vec2 {
    let p = u * 2.0 - 1.0;
    if p == Vec2::ZERO {
        return p;
    }
    let (r, a) = if p.x.abs() > p.y.abs() {
        (p.x, PI / 4.0 * (p.y / p.x))
    } else {
        (p.y, PI / 2.0 - PI / 4.0 * (p.x / p.y))
    };
    Vec2::from_angle(a) * r
}

/// A direction around Z within the cone with that cosine, evenly.
pub fn cone(u: Vec2, cos: f32) -> Vec3 {
    // One less the cosine is kept apart: thin cones are lost in rounding otherwise.
    let h = u.x * (1.0 - cos);
    let z = 1.0 - h;
    let r = (h * (2.0 - h)).max(0.0).sqrt();
    let (s, c) = (u.y * TAU).sin_cos();
    Vec3::new(c * r, s * r, z)
}
