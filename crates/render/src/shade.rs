// SPDX-License-Identifier: MIT OR Apache-2.0
//! How surfaces scatter light: a dull body under a clear coat, metal, and glass, with the
//! microfacet model of Walter and others (2007) and Heitz's sampling of visible facets (2018).

use crate::sample::{basis, disc};
use crate::stage::Surface;
use glam::{Vec2, Vec3};
use std::f32::consts::PI;

/// Where a path goes on.
pub(crate) struct Bounce {
    pub dir: Vec3,
    /// What the light is multiplied by, chances included.
    pub weight: Vec3,
    /// How likely the direction was, or zero where lights were not aimed at, as through glass.
    pub pdf: f32,
}

/// A surface ready to scatter light that leaves along `eye`.
pub(crate) struct Shader {
    x: Vec3,
    y: Vec3,
    n: Vec3,
    flat: Vec3,
    /// The eye, seen from the surface.
    eye: Vec3,
    a: f32,
    /// Colour of what scatters inside.
    body: Vec3,
    /// Reflection looking straight at it.
    f0: Vec3,
    glass: f32,
    tint: Vec3,
    /// Refraction from the eye's side to the other.
    eta: f32,
    /// The chance to take the shiny way instead of the dull one.
    shiny: f32,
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
        let (x, y) = basis(s.normal);
        let local = Vec3::new(eye.dot(x), eye.dot(y), eye.dot(s.normal).max(1e-4)).normalize();
        let r0 = ((s.ior - 1.0) / (s.ior + 1.0)).powi(2);
        let f0 = Vec3::splat(r0).lerp(s.color, s.metallic);
        let glass = s.transmission * (1.0 - s.metallic);
        let body = s.color * (1.0 - s.metallic);
        let f = bright(edge(f0, local.z));
        let dull = bright(body) * (1.0 - f);
        Shader {
            x,
            y,
            n: s.normal,
            flat: s.flat,
            eye: local,
            a: (s.roughness * s.roughness).clamp(1e-3, 1.0),
            body,
            f0,
            glass,
            tint: s.color,
            eta: if s.front { s.ior } else { 1.0 / s.ior },
            shiny: (f / (f + dull).max(1e-6)).clamp(0.1, 1.0),
        }
    }

    fn world(&self, v: Vec3) -> Vec3 {
        self.x * v.x + self.y * v.y + self.n * v.z
    }

    /// The light scattered from `dir` to the eye times the cosine, and how likely
    /// [`Shader::bounce`] was to go there. Glass is not in it.
    pub fn look(&self, dir: Vec3) -> (Vec3, f32) {
        let l = Vec3::new(dir.dot(self.x), dir.dot(self.y), dir.dot(self.n));
        if l.z <= 0.0 || dir.dot(self.flat) <= 0.0 || self.glass >= 1.0 {
            return (Vec3::ZERO, 0.0);
        }
        self.scatter(l)
    }

    fn scatter(&self, l: Vec3) -> (Vec3, f32) {
        let v = self.eye;
        let h = (l + v).normalize_or(Vec3::Z);
        let d = facets(h, self.a);
        let (lv, ll) = (lambda(v, self.a), lambda(l, self.a));
        let f = edge(self.f0, v.dot(h));
        let shine = f * (d / (4.0 * v.z * (1.0 + lv + ll)));
        // What the coat reflects does not reach the body, on the way in or out.
        let through = (Vec3::ONE - edge(self.f0, l.z)).max(Vec3::ZERO);
        let dull = self.body * through * (l.z / PI);
        let pdf_shine = d / (4.0 * v.z * (1.0 + lv));
        let pdf = self.shiny * pdf_shine + (1.0 - self.shiny) * l.z / PI;
        let keep = 1.0 - self.glass;
        ((shine + dull) * keep, pdf * keep)
    }

    /// Chooses where the path goes on. `pick` chooses the way, `u` the direction.
    pub fn bounce(&self, pick: Vec2, u: Vec2) -> Option<Bounce> {
        if pick.x < self.glass {
            return self.through(pick.y, u);
        }
        let l = if pick.y < self.shiny {
            let h = visible(self.eye, self.a, u);
            h * (2.0 * self.eye.dot(h)) - self.eye
        } else {
            let p = disc(u);
            Vec3::new(p.x, p.y, (1.0 - p.length_squared()).max(0.0).sqrt())
        };
        let dir = self.world(l);
        if l.z <= 0.0 || dir.dot(self.flat) <= 0.0 {
            return None;
        }
        let (f, pdf) = self.scatter(l);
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
        let f = fresnel(c.min(1.0), self.eta);
        let (l, tint) = if pick < f {
            (h * (2.0 * c) - v, Vec3::ONE)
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
        let dir = self.world(l);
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
