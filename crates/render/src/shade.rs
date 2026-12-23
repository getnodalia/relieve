// SPDX-License-Identifier: MIT OR Apache-2.0
//! How surfaces scatter light: a dull body under a clear coat, metal, and glass, with the
//! microfacet model of Walter and others (2007) and Heitz's sampling of visible facets (2018).

use crate::sample::{basis, disc};
use crate::stage::Surface;
use glam::{Vec2, Vec3};
use std::f32::consts::PI;
use std::sync::OnceLock;

/// Where a path goes on.
pub(crate) struct Bounce {
    pub dir: Vec3,
    /// What the light is multiplied by, chances included.
    pub weight: Vec3,
    /// How likely the direction was, or zero where lights were not aimed at, as through glass.
    pub pdf: f32,
}

/// The directions of a surface.
struct Frame {
    x: Vec3,
    y: Vec3,
    n: Vec3,
}

impl Frame {
    fn new(n: Vec3) -> Frame {
        let (x, y) = basis(n);
        Frame { x, y, n }
    }

    fn of(&self, v: Vec3) -> Vec3 {
        Vec3::new(v.dot(self.x), v.dot(self.y), v.dot(self.n))
    }

    fn world(&self, v: Vec3) -> Vec3 {
        self.x * v.x + self.y * v.y + self.n * v.z
    }
}

/// The varnish on a surface.
struct Coat {
    frame: Frame,
    eye: Vec3,
    much: f32,
    a: f32,
    /// How much of the light from below gets out to the eye.
    past: f32,
    /// The chance to reflect off it.
    chance: f32,
}

/// The fuzz of a cloth.
struct Sheen {
    color: Vec3,
    a: f32,
    /// How much of the light from below gets out to the eye.
    past: f32,
}

/// Reflection of varnish looking straight at it, which refracts by 1.5.
const COAT: f32 = 0.04;

/// A surface ready to scatter light that leaves along `eye`.
pub(crate) struct Shader {
    frame: Frame,
    flat: Vec3,
    /// The eye, seen from the surface.
    eye: Vec3,
    a: f32,
    /// Colour of what scatters inside.
    body: Vec3,
    /// Reflection looking straight at it.
    f0: Vec3,
    glass: f32,
    thin: bool,
    tint: Vec3,
    /// Refraction from the eye's side to the other.
    eta: f32,
    /// The chance to take the shiny way instead of the dull one.
    shiny: f32,
    coat: Option<Coat>,
    sheen: Option<Sheen>,
}

fn bright(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// Schlick's approximation of how reflection grows towards the edge.
fn edge(f0: Vec3, cos: f32) -> Vec3 {
    f0 + (Vec3::ONE - f0) * (1.0 - cos.clamp(0.0, 1.0)).powi(5)
}

/// Exact reflection at glass; `eta` is the index behind over the one in front.
fn fresnel(cos: f32, eta: f32) -> f32 {
    let sin2 = (1.0 - cos * cos) / (eta * eta);
    if sin2 >= 1.0 {
        return 1.0;
    }
    let inner = (1.0 - sin2).sqrt();
    let s = (cos - eta * inner) / (cos + eta * inner);
    let p = (eta * cos - inner) / (eta * cos + inner);
    (s * s + p * p) * 0.5
}

/// Smith's Lambda for GGX.
fn lambda(v: Vec3, a: f32) -> f32 {
    let z2 = v.z * v.z;
    if z2 <= 0.0 {
        return f32::MAX;
    }
    let t2 = (v.x * v.x + v.y * v.y) / z2;
    ((1.0 + a * a * t2).sqrt() - 1.0) * 0.5
}

/// GGX: how many facets face `h`.
fn facets(h: Vec3, a: f32) -> f32 {
    let a2 = a * a;
    // Written with the sine, which stays exact for very smooth surfaces.
    let sin2 = h.x * h.x + h.y * h.y;
    let d = sin2 + a2 * h.z * h.z;
    a2 / (PI * d * d)
}

/// How much light cloth fuzz turns from `l` to `v` (Estevez and Kulla, “Production Friendly
/// Microfacet Sheen BRDF”, 2017, with the simpler shadowing of Neubelt and Pettineo).
fn fuzz(l: Vec3, v: Vec3, a: f32) -> f32 {
    let h = (l + v).normalize_or(Vec3::Z);
    let sin = (h.x * h.x + h.y * h.y).sqrt();
    let d = (2.0 + 1.0 / a) * sin.powf(1.0 / a) / (2.0 * PI);
    d / (4.0 * (l.z + v.z - l.z * v.z)).max(1e-6)
}

/// How much of all the light fuzz turns towards the eye, by the eye's cosine and its spread.
fn fuzz_all(cos: f32, a: f32) -> f32 {
    const N: usize = 24;
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut out = Vec::with_capacity(N * N);
        for i in 0..N * N {
            let at = |k: usize| k as f32 / (N - 1) as f32;
            let (a, z) = (fuzz_spread(at(i / N)), at(i % N).max(0.01));
            let v = Vec3::new((1.0 - z * z).sqrt(), 0.0, z);
            let mut sum = 0.0;
            const M: usize = 40;
            for j in 0..M * M {
                let z = ((j / M) as f32 + 0.5) / M as f32;
                let t = ((j % M) as f32 + 0.5) / M as f32 * PI;
                let r = (1.0 - z * z).sqrt();
                sum += fuzz(Vec3::new(r * t.cos(), r * t.sin(), z), v, a) * z;
            }
            out.push(sum * 2.0 * PI / (M * M) as f32);
        }
        out
    });
    let x = cos.clamp(0.0, 1.0) * (N - 1) as f32;
    // The spread is the square of the roughness, and the table goes by the roughness.
    let y = a.sqrt().clamp(0.0, 1.0) * (N - 1) as f32;
    let (i, j) = ((x as usize).min(N - 2), (y as usize).min(N - 2));
    let get = |i: usize, j: usize| table.get(j * N + i).copied().unwrap_or(0.0);
    let (fx, fy) = (x - i as f32, y - j as f32);
    let low = get(i, j) + (get(i + 1, j) - get(i, j)) * fx;
    let high = get(i, j + 1) + (get(i + 1, j + 1) - get(i, j + 1)) * fx;
    low + (high - low) * fy
}

fn fuzz_spread(roughness: f32) -> f32 {
    (roughness * roughness).max(0.005)
}

/// Where light goes on inside smoke, and how likely that was: Henyey and Greenstein's phase.
pub(crate) fn scattered(dir: Vec3, ahead: f32, u: Vec2) -> (Vec3, f32) {
    let g = ahead;
    let cos = if g.abs() < 1e-3 {
        1.0 - 2.0 * u.x
    } else {
        let k = (1.0 - g * g) / (1.0 - g + 2.0 * g * u.x);
        (1.0 + g * g - k * k) / (2.0 * g)
    }
    .clamp(-1.0, 1.0);
    let r = (1.0 - cos * cos).max(0.0).sqrt();
    let turn = Vec2::from_angle(u.y * 2.0 * PI) * r;
    let to = Frame::new(dir).world(Vec3::new(turn.x, turn.y, cos));
    (to, phase(cos, g))
}

/// The share of the light smoke sends on by that cosine, per solid angle.
pub(crate) fn phase(cos: f32, g: f32) -> f32 {
    let d = (1.0 + g * g - 2.0 * g * cos).max(1e-6);
    (1.0 - g * g) / (4.0 * PI * d * d.sqrt())
}

/// A facet the eye can see.
fn visible(eye: Vec3, a: f32, u: Vec2) -> Vec3 {
    let v = Vec3::new(a * eye.x, a * eye.y, eye.z).normalize();
    let (x, y) = basis(v);
    let mut p = disc(u);
    let s = 0.5 * (1.0 + v.z);
    p.y = (1.0 - s) * (1.0 - p.x * p.x).max(0.0).sqrt() + s * p.y;
    // `basis` does not turn the way the projection wants, so the frame is made here.
    let (x, y) = if v.z < 0.9999 {
        let x = Vec3::Z.cross(v).normalize();
        (x, v.cross(x))
    } else {
        (x, y)
    };
    let h = x * p.x + y * p.y + v * (1.0 - p.length_squared()).max(0.0).sqrt();
    Vec3::new(a * h.x, a * h.y, h.z.max(1e-6)).normalize()
}

impl Shader {
    pub fn new(s: &Surface, eye: Vec3) -> Shader {
        let seen = |f: &Frame| {
            let e = f.of(eye);
            Vec3::new(e.x, e.y, e.z.max(1e-4)).normalize()
        };
        let frame = Frame::new(s.normal);
        let local = seen(&frame);
        let r0 = ((s.ior - 1.0) / (s.ior + 1.0)).powi(2);
        let f0 = Vec3::splat(r0).lerp(s.color, s.metallic);
        let glass = s.transmission * (1.0 - s.metallic);
        let body = s.color * (1.0 - s.metallic);
        let f = bright(edge(f0, local.z));
        let dull = bright(body) * (1.0 - f);
        let sheen = (s.sheen != Vec3::ZERO).then(|| {
            let a = fuzz_spread(s.sheen_roughness);
            let lost = s.sheen.max_element() * fuzz_all(local.z, a);
            Sheen {
                color: s.sheen,
                a,
                past: 1.0 - lost.min(1.0),
            }
        });
        let coat = (s.coat > 0.0).then(|| {
            let frame = Frame::new(s.coat_normal);
            let eye = seen(&frame);
            let back = s.coat * edge(Vec3::splat(COAT), eye.z).x;
            let below = (f + dull).max(0.05) * (1.0 - back);
            Coat {
                frame,
                eye,
                much: s.coat,
                a: (s.coat_roughness * s.coat_roughness).clamp(1e-3, 1.0),
                past: 1.0 - back,
                chance: (back / (back + below)).clamp(0.05, 0.9),
            }
        });
        let mut shiny = (f / (f + dull).max(1e-6)).clamp(0.1, 1.0);
        if sheen.is_some() {
            // Fuzz is looked for the way of the dull part.
            shiny = shiny.min(0.5);
        }
        Shader {
            frame,
            flat: s.flat,
            eye: local,
            a: (s.roughness * s.roughness).clamp(1e-3, 1.0),
            body,
            f0,
            glass,
            thin: s.thin,
            tint: s.color,
            eta: if s.front || s.thin {
                s.ior
            } else {
                1.0 / s.ior
            },
            shiny,
            coat,
            sheen,
        }
    }

    /// The light scattered from `dir` to the eye times the cosine, and how likely
    /// [`Shader::bounce`] was to go there. Glass is not in it.
    pub fn look(&self, dir: Vec3) -> (Vec3, f32) {
        if dir.dot(self.flat) <= 0.0 {
            return (Vec3::ZERO, 0.0);
        }
        let l = self.frame.of(dir);
        let (mut f, mut pdf) = if l.z > 0.0 && self.glass < 1.0 {
            self.scatter(l)
        } else {
            (Vec3::ZERO, 0.0)
        };
        if let Some(c) = &self.coat {
            f *= c.past;
            pdf *= 1.0 - c.chance;
            let l = c.frame.of(dir);
            if l.z > 0.0 {
                let h = (l + c.eye).normalize_or(Vec3::Z);
                let d = facets(h, c.a);
                let (lv, ll) = (lambda(c.eye, c.a), lambda(l, c.a));
                let e = c.much * edge(Vec3::splat(COAT), c.eye.dot(h)).x;
                f += Vec3::splat(e * d / (4.0 * c.eye.z * (1.0 + lv + ll)));
                pdf += c.chance * d / (4.0 * c.eye.z * (1.0 + lv));
            }
        }
        (f, pdf)
    }

    fn scatter(&self, l: Vec3) -> (Vec3, f32) {
        let v = self.eye;
        let h = (l + v).normalize_or(Vec3::Z);
        let d = facets(h, self.a);
        let (lv, ll) = (lambda(v, self.a), lambda(l, self.a));
        let f = edge(self.f0, v.dot(h));
        let shine = f * (d / (4.0 * v.z * (1.0 + lv + ll)));
        // What the surface reflects does not reach the body, on the way in or out.
        let through = (Vec3::ONE - edge(self.f0, l.z)).max(Vec3::ZERO);
        let dull = self.body * through * (l.z / PI);
        let pdf_shine = d / (4.0 * v.z * (1.0 + lv));
        let pdf = self.shiny * pdf_shine + (1.0 - self.shiny) * l.z / PI;
        let keep = 1.0 - self.glass;
        let mut all = shine + dull;
        if let Some(s) = &self.sheen {
            all = all * s.past + s.color * (fuzz(l, v, s.a) * l.z);
        }
        (all * keep, pdf * keep)
    }

    /// Chooses where the path goes on. `pick` chooses the way, `u` the direction.
    pub fn bounce(&self, mut pick: Vec2, u: Vec2) -> Option<Bounce> {
        let mut past = 1.0;
        let mirror = |f: &Frame, eye: Vec3, a: f32| {
            let h = visible(eye, a, u);
            f.world(h * (2.0 * eye.dot(h)) - eye)
        };
        let mut dir = None;
        if let Some(c) = &self.coat {
            if pick.x < c.chance {
                dir = Some(mirror(&c.frame, c.eye, c.a));
            } else {
                pick.x = (pick.x - c.chance) / (1.0 - c.chance);
                past = c.past / (1.0 - c.chance);
            }
        }
        if dir.is_none() && pick.x < self.glass {
            let mut b = self.through(pick.y, u)?;
            b.weight *= past;
            return Some(b);
        }
        let dir = dir.unwrap_or_else(|| {
            if pick.y < self.shiny {
                mirror(&self.frame, self.eye, self.a)
            } else {
                let p = disc(u);
                let z = (1.0 - p.length_squared()).max(0.0).sqrt();
                self.frame.world(Vec3::new(p.x, p.y, z))
            }
        });
        let (f, pdf) = self.look(dir);
        (pdf > 0.0).then(|| Bounce {
            dir,
            weight: f / pdf,
            pdf,
        })
    }

    /// Glass: reflects off a facet or bends through it, as often as the facet would.
    fn through(&self, pick: f32, u: Vec2) -> Option<Bounce> {
        let v = self.eye;
        let h = visible(v, self.a, u);
        let c = v.dot(h);
        let mut f = fresnel(c.min(1.0), self.eta);
        let back = h * (2.0 * c) - v;
        let (l, tint) = if self.thin {
            // Light goes back and forth between both sides, and leaves the way it came in.
            f = 2.0 * f / (1.0 + f);
            if pick < f {
                (back, Vec3::ONE)
            } else {
                (Vec3::new(back.x, back.y, -back.z), self.tint)
            }
        } else if pick < f {
            (back, Vec3::ONE)
        } else {
            let k = 1.0 / self.eta;
            let cos2 = 1.0 - k * k * (1.0 - c * c);
            if cos2 <= 0.0 {
                return None;
            }
            // Half of the colour going in and half coming out.
            (
                h * (k * c - cos2.sqrt()) - v * k,
                self.tint.max(Vec3::ZERO).powf(0.5),
            )
        };
        let dir = self.frame.world(l);
        let side = dir.dot(self.flat);
        if (pick < f) != (l.z > 0.0) || (l.z > 0.0) != (side > 0.0) {
            return None;
        }
        // Visible facets cancel all but the part hidden on the way out.
        let lv = lambda(v, self.a);
        let ll = lambda(Vec3::new(l.x, l.y, l.z.abs()), self.a);
        let hidden = (1.0 + lv) / (1.0 + lv + ll);
        Some(Bounce {
            dir,
            weight: tint * hidden,
            pdf: 0.0,
        })
    }
}
