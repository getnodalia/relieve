// SPDX-License-Identifier: MIT OR Apache-2.0
//! What each step works out. The view has the same in its shader (`nodes.wgsl`), and a test there
//! compares the two: change both.

use super::program::{Spot, Step, FIXED, MAX_REGISTERS};
use glam::{IVec3, UVec3, Vec2, Vec3, Vec4};
use std::f32::consts::TAU;

/// The steps there are.
pub mod op {
    macro_rules! ops {
        ($($name:ident = $n:literal),* $(,)?) => {
            $(#[allow(missing_docs)] pub const $name: u32 = $n;)*
            /// All of them with their names.
            pub const ALL: &[(&str, u32)] = &[$((stringify!($name), $n)),*];
        };
    }
    ops! {
        PLACE = 0, MOVE = 1, FACING = 2, PICTURE = 3, NOISE = 4, CELLS = 5, CHECKER = 6,
        BRICKS = 7, WAVES = 8, GRADIENT = 9, MATH = 10, MIX = 11, RAMP = 12, RANGE = 13,
        ADJUST = 14, SPLIT = 15, JOIN = 16, GRAY = 17, AVERAGE = 18,
    }
}

const FAR: f32 = 1e6;
const LUMA: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);

pub(super) fn take(registers: &[Vec3; MAX_REGISTERS], consts: &[Vec4], a: u32) -> Vec3 {
    if a & FIXED == 0 {
        registers.get(a as usize).copied().unwrap_or_default()
    } else {
        let c = consts.get((a & !FIXED) as usize).copied();
        c.unwrap_or_default().truncate()
    }
}

pub(super) fn step(
    s: &Step,
    registers: &[Vec3; MAX_REGISTERS],
    consts: &[Vec4],
    spot: &Spot,
    picture: impl Fn(usize, Vec2) -> Vec4,
) -> Vec3 {
    let get = |i: usize| take(registers, consts, s.args[i]);
    let num = |i: usize| get(i).x;
    let v = match s.op {
        op::PLACE => match s.mode {
            0 => spot.uv.extend(0.0),
            1 => spot.object,
            2 => spot.whole,
            _ => spot.normal,
        },
        op::MOVE => turned(get(0) * get(3), get(2)) + get(1),
        op::FACING => {
            let away = 1.0 - spot.facing.abs().clamp(0.0, 1.0);
            Vec3::splat(power(away, num(0)))
        }
        op::PICTURE => {
            let c = picture((s.mode & 255) as usize, get(0).truncate());
            if s.mode >> 8 == 0 {
                c.truncate()
            } else {
                Vec3::splat(c.w)
            }
        }
        op::NOISE => {
            let mut p = get(0) * num(1);
            let (detail, rough, warp) = (num(2), num(3), num(4));
            if warp > 0.0 {
                p += (clouds3(p + 31.7, detail, rough) - 0.5) * 2.0 * warp;
            }
            if s.mode == 0 {
                Vec3::splat(clouds(p, detail, rough))
            } else {
                clouds3(p, detail, rough)
            }
        }
        op::CELLS => cells(get(0) * num(1), num(2), s.mode),
        op::CHECKER => {
            // A little off, so that a flat side in between two is not a mix of both.
            let p = (get(0) * num(1) + 1e-4).floor();
            let odd = p.x + p.y + p.z - 2.0 * ((p.x + p.y + p.z) * 0.5).floor();
            if s.mode == 1 {
                Vec3::splat(odd)
            } else if odd < 0.5 {
                get(2)
            } else {
                get(3)
            }
        }
        op::BRICKS => bricks(
            get(0) * num(1),
            [num(2), num(3), num(4)],
            [get(5), get(6), get(7)],
            s.mode,
        ),
        op::WAVES => {
            let p = get(0) * num(1);
            let along = if s.mode == 0 {
                p.x
            } else {
                p.truncate().length()
            };
            let warp = num(2);
            let mut phase = along;
            if warp > 0.0 {
                phase += (clouds(p, num(3), 0.5) - 0.5) * warp;
            }
            Vec3::splat(0.5 + 0.5 * (TAU * (phase - phase.floor())).sin())
        }
        op::GRADIENT => {
            let p = get(0);
            Vec3::splat(if s.mode == 0 {
                p.x.clamp(0.0, 1.0)
            } else {
                ((p - 0.5) * 2.0).length().clamp(0.0, 1.0)
            })
        }
        op::MATH => Vec3::splat(math(s.mode, num(0), num(1))),
        op::MIX => {
            let (t, a, b) = (num(0).clamp(0.0, 1.0), get(1), get(2));
            a + (blend(s.mode, a, b) - a) * t
        }
        op::RAMP => {
            let from = (s.args[1] & !FIXED) as usize;
            let stops = consts.get(from..).unwrap_or_default();
            let count = (s.mode & 255) as usize;
            ramp(
                stops.get(..count).unwrap_or(stops),
                num(0),
                s.mode >> 8 != 0,
            )
        }
        op::RANGE => {
            let (v, from, to, low, high) = (num(0), num(1), num(2), num(3), num(4));
            let t = if to == from {
                0.0
            } else {
                ((v - from) / (to - from)).clamp(0.0, 1.0)
            };
            Vec3::splat(low + (high - low) * t)
        }
        op::ADJUST => {
            let c = hued(get(0).max(Vec3::ZERO), num(1));
            let gray = Vec3::splat(c.dot(LUMA));
            let c = (gray + (c - gray) * num(2)) * num(3);
            // Around middle grey, which is 0.18 in linear light.
            ((c - 0.18) * num(4) + 0.18).max(Vec3::ZERO)
        }
        op::SPLIT => {
            let v = get(0);
            Vec3::splat(match s.mode {
                0 => v.x,
                1 => v.y,
                _ => v.z,
            })
        }
        op::JOIN => Vec3::new(num(0), num(1), num(2)),
        op::GRAY => Vec3::splat(get(0).dot(LUMA)),
        op::AVERAGE => {
            let v = get(0);
            Vec3::splat((v.x + v.y + v.z) / 3.0)
        }
        _ => Vec3::ZERO,
    };
    if v.is_nan() {
        Vec3::ZERO
    } else {
        v.clamp(Vec3::splat(-FAR), Vec3::splat(FAR))
    }
}

fn power(a: f32, b: f32) -> f32 {
    if a <= 0.0 {
        0.0
    } else {
        a.powf(b)
    }
}

/// Turned by degrees around X, then Y, then Z.
fn turned(p: Vec3, by: Vec3) -> Vec3 {
    let a = by * (TAU / 360.0);
    let s = [a.x.sin(), a.y.sin(), a.z.sin()];
    let c = [a.x.cos(), a.y.cos(), a.z.cos()];
    let p = Vec3::new(p.x, p.y * c[0] - p.z * s[0], p.y * s[0] + p.z * c[0]);
    let p = Vec3::new(p.x * c[1] + p.z * s[1], p.y, p.z * c[1] - p.x * s[1]);
    Vec3::new(p.x * c[2] - p.y * s[2], p.x * s[2] + p.y * c[2], p.z)
}

fn math(how: u32, a: f32, b: f32) -> f32 {
    match how {
        0 => a + b,
        1 => a - b,
        2 => a * b,
        3 if b == 0.0 => 0.0,
        3 => a / b,
        4 => power(a, b),
        5 => a.min(b),
        6 => a.max(b),
        7 => f32::from(u8::from(a > b)),
        8 if b == 0.0 => 0.0,
        8 => a - b * (a / b).floor(),
        9 => a.abs(),
        10 => a.floor(),
        11 => a - a.floor(),
        12 => (TAU * (a - a.floor())).sin(),
        13 => a.max(0.0).sqrt(),
        _ => 1.0 - a,
    }
}

fn blend(how: u32, a: Vec3, b: Vec3) -> Vec3 {
    match how {
        0 => b,
        1 => a + b,
        2 => (a - b).max(Vec3::ZERO),
        3 => a * b,
        4 => 1.0 - (1.0 - a) * (1.0 - b),
        5 => {
            let one = |a: f32, b: f32| {
                if a < 0.5 {
                    2.0 * a * b
                } else {
                    1.0 - 2.0 * (1.0 - a) * (1.0 - b)
                }
            };
            Vec3::new(one(a.x, b.x), one(a.y, b.y), one(a.z, b.z))
        }
        6 => a.min(b),
        7 => a.max(b),
        _ => (a - b).abs(),
    }
}

fn ramp(stops: &[Vec4], at: f32, soft: bool) -> Vec3 {
    let mut c = stops.first().map_or(Vec3::ZERO, |s| s.truncate());
    for w in stops.windows(2) {
        let (a, b) = (w[0], w[1]);
        if at >= b.w {
            c = b.truncate();
        } else if at > a.w {
            let t = (at - a.w) / (b.w - a.w);
            let t = if soft { t * t * (3.0 - 2.0 * t) } else { t };
            c = a.truncate() + (b.truncate() - a.truncate()) * t;
        }
    }
    c
}

/// The hue turned by that part of a turn, keeping how light and how strong the colour is.
fn hued(c: Vec3, by: f32) -> Vec3 {
    let most = c.max_element();
    let span = most - c.min_element();
    if span <= 0.0 {
        return c;
    }
    let h = if most == c.x {
        (c.y - c.z) / span
    } else if most == c.y {
        (c.z - c.x) / span + 2.0
    } else {
        (c.x - c.y) / span + 4.0
    };
    let h = h / 6.0 + by;
    let one = |shift: f32| {
        let k = h + shift;
        let k = (k - k.floor()) * 6.0;
        most - span * (1.0 - ((k - 3.0).abs() - 1.0).clamp(0.0, 1.0))
    };
    Vec3::new(one(0.0), one(2.0 / 3.0), one(1.0 / 3.0))
}

/// Three numbers from 0 to 1 that look random but are always the same for a place.
fn scattered(p: IVec3) -> Vec3 {
    let mut v = p.as_uvec3();
    let step = |v: &mut UVec3| {
        v.x = v.x.wrapping_add(v.y.wrapping_mul(v.z));
        v.y = v.y.wrapping_add(v.z.wrapping_mul(v.x));
        v.z = v.z.wrapping_add(v.x.wrapping_mul(v.y));
    };
    v = v
        .wrapping_mul(UVec3::splat(1_664_525))
        .wrapping_add(UVec3::splat(1_013_904_223));
    step(&mut v);
    v ^= v >> 16u32;
    step(&mut v);
    (v >> 8u32).as_vec3() / 16_777_216.0
}

/// Smooth noise, from -1 to 1 and 0 on average.
fn noise(p: Vec3) -> f32 {
    let base = p.floor();
    let (i, f) = (base.as_ivec3(), p - base);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let corner = |x: i32, y: i32, z: i32| {
        let o = IVec3::new(x, y, z);
        (scattered(i + o) * 2.0 - 1.0).dot(f - o.as_vec3())
    };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let low = mix(
        mix(corner(0, 0, 0), corner(1, 0, 0), u.x),
        mix(corner(0, 1, 0), corner(1, 1, 0), u.x),
        u.y,
    );
    let high = mix(
        mix(corner(0, 0, 1), corner(1, 0, 1), u.x),
        mix(corner(0, 1, 1), corner(1, 1, 1), u.x),
        u.y,
    );
    mix(low, high, u.z)
}

/// Noise over noise twice as fine, from 0 to 1.
fn clouds(p: Vec3, detail: f32, rough: f32) -> f32 {
    let (mut sum, mut all, mut share, mut p) = (0.0, 0.0, 1.0, p);
    let detail = detail.clamp(0.0, 8.0);
    for i in 0..9 {
        // The last one comes in little by little as the detail goes up.
        let part = (detail - i as f32 + 1.0).clamp(0.0, 1.0) * share;
        if part <= 0.0 {
            break;
        }
        sum += noise(p) * part;
        all += part;
        share *= rough;
        p = p * 2.0 + 11.3;
    }
    (0.5 + 0.8 * sum / all.max(1e-6)).clamp(0.0, 1.0)
}

fn clouds3(p: Vec3, detail: f32, rough: f32) -> Vec3 {
    Vec3::new(
        clouds(p, detail, rough),
        clouds(p + 57.1, detail, rough),
        clouds(p + 113.9, detail, rough),
    )
}

fn cells(p: Vec3, random: f32, mode: u32) -> Vec3 {
    let base = p.floor();
    let (i, f) = (base.as_ivec3(), p - base);
    let (mut first, mut second, mut whose) = (8.0f32, 8.0f32, IVec3::ZERO);
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                let o = IVec3::new(x, y, z);
                let at = o.as_vec3() + 0.5 + (scattered(i + o) - 0.5) * random;
                let d = (at - f).length_squared();
                if d < first {
                    second = first;
                    first = d;
                    whose = i + o;
                } else if d < second {
                    second = d;
                }
            }
        }
    }
    match mode {
        0 => Vec3::splat(first.sqrt()),
        1 => Vec3::splat(second.sqrt() - first.sqrt()),
        _ => scattered(whose + 71),
    }
}

fn bricks(p: Vec3, [width, height, gap]: [f32; 3], colors: [Vec3; 3], mode: u32) -> Vec3 {
    let (width, height) = (width.max(1e-3), height.max(1e-3));
    let row = (p.y / height).floor();
    let odd = row - 2.0 * (row * 0.5).floor();
    let x = p.x / width + 0.5 * odd;
    let col = x.floor();
    // How far the nearest side is.
    let (fx, fy) = ((x - col) * width, p.y - row * height);
    let side = fx.min(width - fx).min(fy).min(height - fy);
    let half = gap * 0.5;
    let joint = if half <= 0.0 {
        0.0
    } else {
        1.0 - ((side - half * 0.7) / (half * 0.3)).clamp(0.0, 1.0)
    };
    if mode == 1 {
        return Vec3::splat(joint);
    }
    let t = scattered(IVec3::new(col as i32, row as i32, 7)).x;
    let c = colors[0] + (colors[1] - colors[0]) * t;
    c + (colors[2] - c) * joint
}
