// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lights of a scene: choosing a point on one, and how likely that choice was.

use crate::bvh::{Ray, Tri};
use crate::sample::{basis, cone};
use crate::sky::Sky;
use glam::{Mat4, Vec2, Vec3};
use relieve_scene::{Light, LightKind};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug)]
enum Shape {
    /// The direction to it, and the cosine of half its width.
    Sun { to: Vec3, cos: f32 },
    /// A glowing ball, with the way it points and the cosines where a cone ends and begins to
    /// fade.
    Ball {
        at: Vec3,
        radius: f32,
        cone: Option<(Vec3, f32, f32)>,
    },
    /// A rectangle: its middle, its two half sides and the way it shines.
    Sheet {
        at: Vec3,
        x: Vec3,
        y: Vec3,
        normal: Vec3,
        area: f32,
    },
    /// A triangle of the scene.
    Face {
        tri: Tri,
        index: u32,
        normal: Vec3,
        area: f32,
        both: bool,
    },
    /// All around.
    Sky,
}

#[derive(Clone, Copy, Debug)]
struct Lamp {
    shape: Shape,
    /// Its light along any ray.
    radiance: Vec3,
    /// The share of the samples it gets.
    share: f32,
}

/// Every light.
#[derive(Debug, Default)]
pub(crate) struct Lights {
    lamps: Vec<Lamp>,
    /// Running sums of the shares.
    sums: Vec<f32>,
    /// Those that are not faces, which rays must be tried against one by one.
    loose: Vec<u32>,
    /// The one all around.
    sky: Option<u32>,
}

/// A point chosen on a light, seen from somewhere.
pub(crate) struct Aim {
    pub dir: Vec3,
    pub far: f32,
    /// Its light, or for a face where on it to ask the scene.
    pub light: Glow,
    /// How likely the direction was, per steradian.
    pub pdf: f32,
}

pub(crate) enum Glow {
    Light(Vec3),
    Face { tri: u32, u: f32, v: f32 },
}

fn bright(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

impl Lights {
    pub fn add(&mut self, l: &Light, at: Mat4, size: f32) {
        if !at.is_finite() || !l.power.is_finite() || l.power <= 0.0 || !l.color.is_finite() {
            return;
        }
        let place = at.w_axis.truncate();
        let ahead = at.transform_vector3(-Vec3::Z).normalize_or(-Vec3::Z);
        let color = l.color.max(Vec3::ZERO) * l.power;
        let ball = |radius: f32, cone| {
            let r = if radius.is_finite() {
                radius.max(1e-3)
            } else {
                1e-3
            };
            (
                Shape::Ball {
                    at: place,
                    radius: r,
                    cone,
                },
                color / (4.0 * PI * PI * r * r),
                l.power,
            )
        };
        let (shape, radiance, power) = match l.kind {
            LightKind::Sun { angle } => {
                let half = (angle.to_radians() * 0.5).clamp(1e-4, PI * 0.5);
                (
                    Shape::Sun {
                        to: -ahead,
                        cos: half.cos(),
                    },
                    color / (PI * half.sin().powi(2)),
                    l.power * PI * size * size,
                )
            }
            LightKind::Point { radius } => ball(radius, None),
            LightKind::Spot {
                radius,
                angle,
                blend,
            } => {
                let half = (angle.to_radians() * 0.5).clamp(1e-3, PI);
                let inner = half * (1.0 - blend.clamp(0.0, 1.0));
                ball(radius, Some((ahead, half.cos(), inner.cos())))
            }
            LightKind::Area { width, height } => {
                let x = at.transform_vector3(Vec3::X * width * 0.5);
                let y = at.transform_vector3(Vec3::Y * height * 0.5);
                let area = x.cross(y).length() * 4.0;
                if !area.is_finite() || area < 1e-12 {
                    return;
                }
                (
                    Shape::Sheet {
                        at: place,
                        x,
                        y,
                        normal: ahead,
                        area,
                    },
                    color / (PI * area),
                    l.power,
                )
            }
        };
        self.loose.push(self.lamps.len() as u32);
        self.lamps.push(Lamp {
            shape,
            radiance,
            share: power * bright(l.color.max(Vec3::ZERO)).max(1e-3),
        });
    }

    pub fn add_face(&mut self, tri: &Tri, index: u32, light: Vec3, both: bool) -> Option<u32> {
        let n = tri.ab.cross(tri.ac);
        let area = n.length() * 0.5;
        if !area.is_finite() || area < 1e-14 || bright(light) <= 0.0 {
            return None;
        }
        self.lamps.push(Lamp {
            shape: Shape::Face {
                tri: *tri,
                index,
                normal: n.normalize_or(Vec3::Z),
                area,
                both,
            },
            radiance: light,
            share: bright(light) * area * PI,
        });
        Some(self.lamps.len() as u32 - 1)
    }

    /// The light from all around, with as much power as `light` on every square metre.
    pub fn add_sky(&mut self, light: f32, size: f32) {
        if !light.is_finite() || light <= 0.0 {
            return;
        }
        self.sky = Some(self.lamps.len() as u32);
        self.lamps.push(Lamp {
            shape: Shape::Sky,
            radiance: Vec3::ZERO,
            share: light * PI * size * size,
        });
    }

    /// The share of the samples that go to the light from all around.
    pub fn share_of_sky(&self) -> f32 {
        let l = self.sky.and_then(|i| self.lamps.get(i as usize));
        l.map_or(0.0, |l| l.share)
    }

    pub fn finish(&mut self) {
        let total: f32 = self.lamps.iter().map(|l| l.share).sum();
        let even = 0.1 / self.lamps.len().max(1) as f32;
        let mut sum = 0.0;
        self.sums.clear();
        for l in &mut self.lamps {
            // A tenth goes round evenly, so that a dim lamp close by is not forgotten.
            l.share = 0.9 * l.share / total.max(1e-30) + even;
            sum += l.share;
            self.sums.push(sum);
        }
        for s in &mut self.sums {
            *s /= sum;
        }
        for l in &mut self.lamps {
            l.share /= sum;
        }
    }

    /// Chooses a light and a point on it to look at from `p`.
    pub fn aim(&self, sky: Option<&Sky>, p: Vec3, pick: f32, u: Vec2) -> Option<Aim> {
        let i = self.sums.partition_point(|s| *s <= pick);
        let l = self.lamps.get(i.min(self.lamps.len().checked_sub(1)?))?;
        let mut aim = match l.shape {
            Shape::Sky => {
                let sky = sky?;
                let (dir, pdf) = sky.aim(u);
                Aim {
                    dir,
                    far: f32::MAX,
                    light: Glow::Light(sky.light(dir)),
                    pdf,
                }
            }
            Shape::Sun { to, cos } => {
                let (x, y) = basis(to);
                let d = cone(u, cos);
                Aim {
                    dir: x * d.x + y * d.y + to * d.z,
                    far: f32::MAX,
                    light: Glow::Light(l.radiance),
                    pdf: 1.0 / (TAU * (1.0 - cos)),
                }
            }
            Shape::Ball {
                at,
                radius,
                cone: c,
            } => {
                let to = at - p;
                let d2 = to.length_squared();
                let sin2 = radius * radius / d2;
                if sin2 >= 1.0 {
                    return None;
                }
                let less = sin2 / (1.0 + (1.0 - sin2).sqrt());
                let d = cone(u, 1.0 - less);
                let w = to / d2.sqrt();
                let (x, y) = basis(w);
                let dir = x * d.x + y * d.y + w * d.z;
                // To the near side of the ball.
                let along = dir.dot(to);
                let off = (radius * radius - (d2 - along * along)).max(0.0).sqrt();
                Aim {
                    dir,
                    far: along - off,
                    light: Glow::Light(l.radiance * spread(c, -w)),
                    pdf: 1.0 / (TAU * less),
                }
            }
            Shape::Sheet {
                at,
                x,
                y,
                normal,
                area,
            } => {
                let q = at + x * (u.x * 2.0 - 1.0) + y * (u.y * 2.0 - 1.0);
                let to = q - p;
                let d2 = to.length_squared();
                let far = d2.sqrt();
                let dir = to / far;
                let cos = -dir.dot(normal);
                if cos <= 1e-6 {
                    return None;
                }
                Aim {
                    dir,
                    far,
                    light: Glow::Light(l.radiance),
                    pdf: d2 / (cos * area),
                }
            }
            Shape::Face {
                tri,
                index,
                normal,
                area,
                both,
            } => {
                let r = u.x.sqrt();
                let (b, c) = (r * (1.0 - u.y), r * u.y);
                let to = tri.a + tri.ab * b + tri.ac * c - p;
                let d2 = to.length_squared();
                let far = d2.sqrt();
                let dir = to / far;
                let cos = -dir.dot(normal);
                if (!both && cos <= 0.0) || cos.abs() <= 1e-6 {
                    return None;
                }
                Aim {
                    dir,
                    far,
                    light: Glow::Face {
                        tri: index,
                        u: b,
                        v: c,
                    },
                    pdf: d2 / (cos.abs() * area),
                }
            }
        };
        aim.pdf *= l.share;
        (aim.pdf.is_finite() && aim.pdf > 0.0 && aim.dir.is_finite()).then_some(aim)
    }

    /// How likely [`Lights::aim`] was to choose the point where a ray met a glowing face.
    pub fn pdf_of_face(&self, light: u32, dir: Vec3, far: f32) -> f32 {
        match self.lamps.get(light as usize) {
            Some(Lamp {
                shape: Shape::Face { normal, area, .. },
                share,
                ..
            }) => far * far / (dir.dot(*normal).abs().max(1e-6) * area) * share,
            _ => 0.0,
        }
    }

    /// The lights that are not faces along a ray up to `far`: the light of each and how likely
    /// [`Lights::aim`] was to look that way.
    pub fn along(&self, ray: &Ray, far: f32, mut each: impl FnMut(Vec3, f32)) {
        for i in &self.loose {
            let l = &self.lamps[*i as usize];
            match l.shape {
                Shape::Sun { to, cos } => {
                    if far == f32::MAX && ray.dir.dot(to) >= cos {
                        each(l.radiance, l.share / (TAU * (1.0 - cos)));
                    }
                }
                Shape::Ball { at, radius, cone } => {
                    let to = at - ray.from;
                    let along = to.dot(ray.dir);
                    let d2 = to.length_squared();
                    let miss = (to - ray.dir * along).length_squared();
                    let r2 = radius * radius;
                    if along <= 0.0 || d2 <= r2 || miss > r2 || along - (r2 - miss).sqrt() > far {
                        continue;
                    }
                    let sin2 = r2 / d2;
                    let less = sin2 / (1.0 + (1.0 - sin2).sqrt());
                    let w = to / d2.sqrt();
                    each(l.radiance * spread(cone, -w), l.share / (TAU * less));
                }
                Shape::Sheet {
                    at,
                    x,
                    y,
                    normal,
                    area,
                } => {
                    let cos = -ray.dir.dot(normal);
                    if cos <= 1e-6 {
                        continue;
                    }
                    let t = (ray.from - at).dot(normal) / cos;
                    let q = ray.from + ray.dir * t - at;
                    let inside = |s: Vec3| q.dot(s).abs() <= s.length_squared();
                    if t > 0.0 && t < far && inside(x) && inside(y) {
                        each(l.radiance, l.share * t * t / (cos * area));
                    }
                }
                Shape::Face { .. } | Shape::Sky => {}
            }
        }
    }
}

/// How much of a spot's light goes along `dir`.
fn spread(cone: Option<(Vec3, f32, f32)>, dir: Vec3) -> f32 {
    let Some((ahead, outer, inner)) = cone else {
        return 1.0;
    };
    let t = ((dir.dot(ahead) - outer) / (inner - outer).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
