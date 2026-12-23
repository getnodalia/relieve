// SPDX-License-Identifier: MIT OR Apache-2.0
//! Following light back from the eye.

use crate::bvh::Ray;
use crate::film::Film;
use crate::lights::Glow;
use crate::sample::{basis, disc, Sampler};
use crate::shade::{phase, scattered, Shader};
use crate::stage::{Stage, Surface};
use glam::{Mat4, Vec2, Vec3};
use rayon::prelude::*;
use relieve_scene::{Camera, CameraKind, Inside, ObjectKind, Scene};
use std::f32::consts::FRAC_1_PI;
use std::sync::atomic::{AtomicBool, Ordering};

/// The most light one path may bring after its first bounce.
pub const INDIRECT_LIMIT: f32 = 10.0;

/// From where the picture is taken and how large it is.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// The camera's place in the world.
    pub place: Mat4,
    /// Its lens.
    pub camera: Camera,
}

impl View {
    /// The view of the scene's camera, at the size its settings ask for.
    pub fn of_camera(scene: &Scene) -> Result<View, String> {
        let id = scene
            .camera
            .ok_or("the scene has no camera; add one to render it")?;
        let camera = match scene.object(id).map(|o| &o.kind) {
            Some(ObjectKind::Camera(c)) => *c,
            _ => return Err("the scene's camera is gone; choose another".into()),
        };
        let mut s = scene.render;
        s.tidy();
        Ok(View {
            width: s.width,
            height: s.height,
            place: scene.matrices().get(&id).copied().unwrap_or_default(),
            camera,
        })
    }

    fn ray(&self, x: f32, y: f32, lens: Vec2) -> Ray {
        let half = self
            .camera
            .half_extent(self.width as f32, self.height as f32);
        let p = Vec2::new(
            x / self.width as f32 * 2.0 - 1.0,
            1.0 - y / self.height as f32 * 2.0,
        ) * half;
        let (mut from, mut dir) = match self.camera.kind {
            CameraKind::Orthographic { .. } => (p.extend(0.0), -Vec3::Z),
            CameraKind::Perspective { focal } => {
                let mut from = Vec3::ZERO;
                let mut dir = p.extend(-1.0);
                if self.camera.f_stop > 0.0 {
                    let r = focal * 0.001 / (2.0 * self.camera.f_stop);
                    let sharp = dir * self.camera.focus.max(1e-3);
                    from = (disc(lens) * r).extend(0.0);
                    dir = sharp - from;
                }
                (from, dir)
            }
        };
        // The scale of a camera does not change what it sees.
        let (_, turn, place) = self.place.to_scale_rotation_translation();
        from = turn * from + place;
        dir = (turn * dir).normalize_or(Vec3::NEG_Z);
        Ray {
            from: from + dir * self.camera.near.max(0.0),
            dir,
        }
    }
}

/// Adds one path to every pixel. False if `stop` ended it, and then the film is as it was.
pub fn trace(stage: &Stage, view: &View, film: &mut Film, bounces: u32, stop: &AtomicBool) -> bool {
    if film.width != view.width || film.height != view.height {
        *film = if film.guides.is_empty() {
            Film::new(view.width, view.height)
        } else {
            Film::to_clean(view.width, view.height)
        };
    }
    let pass = film.passes;
    let width = view.width as usize;
    let rows: Vec<Vec<Seen>> = (0..view.height as usize)
        .into_par_iter()
        .map(|y| {
            if stop.load(Ordering::Relaxed) {
                return Vec::new();
            }
            (0..width)
                .map(|x| {
                    let mut s = Sampler::new((y * width + x) as u32, pass);
                    // A tent two pixels wide softens the edges.
                    let tent = |u: f32| {
                        if u < 0.5 {
                            (2.0 * u).sqrt() - 1.0
                        } else {
                            1.0 - (2.0 - 2.0 * u).sqrt()
                        }
                    };
                    let u = s.two();
                    let ray = view.ray(
                        x as f32 + 0.5 + tent(u.x),
                        y as f32 + 0.5 + tent(u.y),
                        s.two(),
                    );
                    path(stage, ray, None, bounces, &mut s)
                })
                .collect()
        })
        .collect();
    if stop.load(Ordering::Relaxed) || rows.iter().any(|r| r.len() != width) {
        return false;
    }
    film.sum
        .par_chunks_mut(width)
        .zip(&rows)
        .for_each(|(sums, new)| {
            for (sum, s) in sums.iter_mut().zip(new) {
                for (sum, new) in sum
                    .iter_mut()
                    .zip([s.light.x, s.light.y, s.light.z, s.cover])
                {
                    *sum += new;
                }
            }
        });
    film.guides
        .par_chunks_mut(width)
        .zip(&rows)
        .for_each(|(guides, new)| {
            for (g, s) in guides.iter_mut().zip(new) {
                g.add(s.light, s.color, s.normal, pass % 2 == 1);
            }
        });
    film.passes += 1;
    true
}

/// The insides a path is in, the last one entered on top.
#[derive(Clone, Copy, Default)]
struct Within {
    list: [u32; 6],
    count: usize,
}

impl Within {
    /// Goes through the edge of one.
    fn cross(&mut self, inside: u32, entering: bool) {
        if entering {
            if let Some(slot) = self.list.get_mut(self.count) {
                *slot = inside;
                self.count += 1;
            }
            return;
        }
        let list = &mut self.list[..self.count];
        if let Some(i) = list.iter().rposition(|m| *m == inside) {
            list.copy_within(i + 1.., i);
            self.count -= 1;
        }
    }

    fn now(&self, stage: &Stage) -> Inside {
        let top = self.count.checked_sub(1).and_then(|i| self.list.get(i));
        top.and_then(|m| stage.insides.get(*m as usize).copied().flatten())
            .unwrap_or_default()
    }
}

fn fade(rate: Vec3, far: f32) -> Vec3 {
    (rate * -far).exp()
}

/// The most often a path may turn inside smoke. Chance ends nearly all of them long before.
const TURNS: u32 = 256;

/// What one path brings.
struct Seen {
    light: Vec3,
    /// 0 where the background is left out.
    cover: f32,
    /// The own colour of the first thing that is not a mirror or clear glass, and how it faces.
    color: Vec3,
    normal: Vec3,
}

/// The least roughness of what has a look of its own, instead of that of what is around it.
const MIRROR: f32 = 0.1;

/// `after`: how likely the direction was, for a path that begins with a bounce off a surface.
fn path(stage: &Stage, mut ray: Ray, after: Option<f32>, bounces: u32, s: &mut Sampler) -> Seen {
    let mut light = Vec3::ZERO;
    let mut carry = Vec3::ONE;
    let mut cover = 1.0;
    // How likely the last bounce was, to share the light out with aiming at it; `None` when
    // lights could not have been aimed at.
    let mut chance = after;
    let mut within = Within::default();
    let mut depth = u32::from(after.is_some());
    let mut passed = 0;
    let mut turns = 0;
    let mut color = Vec3::ONE;
    let mut normal = Vec3::ZERO;
    let mut known = false;
    while depth <= bounces {
        let deep = depth + turns > 1;
        let first = depth == 0 && turns == 0;
        let hit = stage.bvh.nearest(&ray, f32::MAX);
        let far = hit.map_or(f32::MAX, |h| h.t);
        let inside = within.now(stage);
        // An inside whose edge is never met was not closed, and has no end to fade towards.
        if hit.is_some() && inside.cloud > 0.0 {
            let t = -(1.0 - s.one()).ln() / inside.cloud;
            if t < far {
                let at = ray.from + ray.dir * t;
                carry *= fade(inside.absorb, t) * inside.color;
                turns += 1;
                let (pick, aim) = (s.one(), s.two());
                if let Some(a) = stage.lights.aim(stage.sky.as_ref(), at, pick, aim) {
                    let p = phase(a.dir.dot(ray.dir), inside.ahead);
                    let to = Ray {
                        from: at,
                        dir: a.dir,
                    };
                    let seen = clear(stage, &to, a.far * 0.9999, &within);
                    let l = glow(stage, a.light, a.dir);
                    add(
                        &mut light,
                        deep,
                        carry * l * seen * (p * balance(a.pdf, p) / a.pdf),
                    );
                }
                let (dir, p) = scattered(ray.dir, inside.ahead, s.two());
                chance = Some(p);
                ray = Ray { from: at, dir };
                if turns > 4 && !goes_on(&mut carry, s) || turns >= TURNS {
                    break;
                }
                continue;
            }
        }
        if hit.is_some() {
            carry *= fade(inside.absorb, far);
        }
        if !first {
            // The eye does not see lamps, only what they light.
            stage.lights.along(&ray, far, |l, pdf| {
                let share = chance.map_or(1.0, |c| balance(c, pdf));
                add(&mut light, deep, carry * l * share);
            });
        }
        let Some(hit) = hit else {
            if first && stage.transparent {
                cover = 0.0;
            } else {
                let (l, pdf) = stage.beyond(ray.dir);
                let share = chance.map_or(1.0, |c| balance(c, pdf));
                add(&mut light, deep, carry * l * share);
            }
            break;
        };
        let veil = stage.is_veil(hit.tri);
        if veil || (!stage.is_opaque(hit.tri) && s.one() >= stage.cover(&hit, ray.dir)) {
            // Straight on, as if nothing were there; a limit ends endless sheets.
            passed += 1;
            if passed > 64 {
                break;
            }
            if let Some(i) = stage.inside(hit.tri).filter(|_| veil) {
                // Smoke hides what is behind it by chance, so that would say more of chance than of
                // the picture.
                known = true;
                within.cross(i, stage.enters(&hit, ray.dir));
            }
            let on = ray.from + ray.dir * hit.t;
            ray.from = on + ray.dir * step(on);
            continue;
        }
        let surface = stage.surface(&ray, &hit);
        if surface.emission != Vec3::ZERO {
            let share = match (chance, surface.light) {
                (Some(c), Some(l)) => balance(c, stage.lights.pdf_of_face(l, ray.dir, hit.t)),
                _ => 1.0,
            };
            add(&mut light, deep, carry * surface.emission * share);
        }
        if depth == bounces {
            break;
        }
        if !known {
            color *= surface.look();
            if surface.roughness >= MIRROR || surface.metallic.max(surface.transmission) < 0.5 {
                normal = surface.normal;
                known = true;
            }
        }
        let shader = Shader::new(&surface, -ray.dir);
        let away = surface.flat * step(surface.at);
        let outside = surface.raised + away;
        let (pick, aim) = (s.one(), s.two());
        if let Some(a) = stage.lights.aim(stage.sky.as_ref(), outside, pick, aim) {
            let (f, pdf) = shader.look(a.dir);
            if f != Vec3::ZERO {
                let ray = Ray {
                    from: outside,
                    dir: a.dir,
                };
                let seen = clear(stage, &ray, a.far * 0.9999 - step(outside), &within);
                if seen != Vec3::ZERO {
                    let l = glow(stage, a.light, a.dir);
                    add(
                        &mut light,
                        deep,
                        carry * f * l * seen * (balance(a.pdf, pdf) / a.pdf),
                    );
                }
            }
        }
        let Some(b) = shader.bounce(s.two(), s.two()) else {
            break;
        };
        carry *= b.weight;
        chance = (b.pdf > 0.0).then_some(b.pdf);
        let inwards = b.dir.dot(surface.flat) < 0.0;
        if inwards {
            if let Some(i) = stage.inside(hit.tri) {
                within.cross(i, surface.front);
            }
        }
        ray = Ray {
            from: if inwards { surface.at - away } else { outside },
            dir: b.dir,
        };
        if depth >= 3 && !goes_on(&mut carry, s) {
            break;
        }
        depth += 1;
    }
    Seen {
        light,
        cover,
        color,
        normal,
    }
}

/// A place on a surface that light is gathered at.
#[derive(Clone, Copy)]
pub(crate) struct Spot {
    /// Just off the surface.
    at: Vec3,
    /// Of the flat triangle, and with its smooth shape and relief.
    flat: Vec3,
    pub normal: Vec3,
}

impl Spot {
    /// Seen with its relief or without.
    pub fn new(s: &Surface, relief: bool) -> Spot {
        Spot {
            at: s.raised + s.flat * step(s.at),
            flat: s.flat,
            normal: if relief { s.normal } else { s.coat_normal },
        }
    }

    /// One path's part of the light that chalk would send back from there.
    pub fn light(&self, stage: &Stage, bounces: u32, s: &mut Sampler) -> Vec3 {
        let mut light = Vec3::ZERO;
        let (pick, aim) = (s.one(), s.two());
        if let Some(a) = stage.lights.aim(stage.sky.as_ref(), self.at, pick, aim) {
            let pdf = a.dir.dot(self.normal) * FRAC_1_PI;
            if pdf > 0.0 && a.dir.dot(self.flat) > 0.0 {
                let ray = Ray {
                    from: self.at,
                    dir: a.dir,
                };
                let far = a.far * 0.9999 - step(self.at);
                let seen = clear(stage, &ray, far, &Within::default());
                let l = glow(stage, a.light, a.dir);
                add(
                    &mut light,
                    false,
                    l * seen * (pdf * balance(a.pdf, pdf) / a.pdf),
                );
            }
        }
        let dir = around(self.normal, s.two());
        let pdf = dir.dot(self.normal) * FRAC_1_PI;
        if pdf > 0.0 && dir.dot(self.flat) > 0.0 {
            let ray = Ray { from: self.at, dir };
            add(
                &mut light,
                false,
                path(stage, ray, Some(pdf), bounces.max(1), s).light,
            );
        }
        light
    }

    /// Whether the sky shows in a direction by chance: 1 if nothing is there, and less the nearer
    /// what is there, up to `far`.
    pub fn open(&self, stage: &Stage, far: f32, s: &mut Sampler) -> f32 {
        let mut dir = around(self.normal, s.two());
        let under = dir.dot(self.flat);
        if under < 0.0 {
            // Into the flat triangle, which the smooth shape it stands for is not in the way of.
            dir -= self.flat * (2.0 * under);
        }
        let ray = Ray { from: self.at, dir };
        let mut open = 1.0;
        stage.bvh.every(&ray, far, |h| {
            if !stage.is_veil(h.tri) {
                let near = 1.0 - (h.t / far) * (h.t / far);
                open *= 1.0 - near * stage.cover(&h, dir);
            }
            open > 0.0
        });
        open
    }
}

/// A direction around `n`, the likelier the nearer to it, as chalk sends light.
fn around(n: Vec3, u: Vec2) -> Vec3 {
    let p = disc(u);
    let (x, y) = basis(n);
    let up = (1.0 - p.length_squared()).max(0.0).sqrt();
    (x * p.x + y * p.y + n * up).normalize_or(n)
}

fn add(light: &mut Vec3, deep: bool, more: Vec3) {
    if !more.is_finite() {
        return;
    }
    let top = more.max_element();
    *light += if deep && top > INDIRECT_LIMIT {
        more * (INDIRECT_LIMIT / top)
    } else {
        more
    };
}

/// Dim paths end by chance, and those that go on make up for them.
fn goes_on(carry: &mut Vec3, s: &mut Sampler) -> bool {
    let keep = carry.max_element().clamp(0.02, 0.98);
    if s.one() >= keep {
        return false;
    }
    *carry /= keep;
    true
}

fn glow(stage: &Stage, l: Glow, dir: Vec3) -> Vec3 {
    match l {
        Glow::Light(l) => l,
        Glow::Face { tri, u, v } => stage.glow(tri, u, v, dir),
    }
}

/// The share of the light for a choice with chance `a` that could have been made with `b` too.
fn balance(a: f32, b: f32) -> f32 {
    let k = b / a;
    1.0 / (1.0 + k * k)
}

/// A distance too small to see, and large enough to leave the surface behind.
fn step(p: Vec3) -> f32 {
    (p.abs().max_element() * 2e-6).max(1e-6) * 4.0
}

/// How much light gets from one end of a ray to the other.
fn clear(stage: &Stage, ray: &Ray, far: f32, within: &Within) -> Vec3 {
    let mut left = 1.0;
    // What insides take. Every edge on the way adds or takes back what lies beyond it, so the
    // order they are found in does not matter. Light from without end starts outside of all.
    let endless = far > 1e9;
    let mut taken = Vec3::ZERO;
    if !endless {
        let i = within.now(stage);
        taken = (i.absorb + i.cloud) * far;
    }
    stage.bvh.every(ray, far, |h| {
        if stage.is_veil(h.tri) {
            if let Some(i) = stage.insides[stage.faces[h.tri as usize].material as usize] {
                let rest = if endless { -h.t } else { far - h.t };
                let side = if stage.enters(&h, ray.dir) { 1.0 } else { -1.0 };
                taken += (i.absorb + i.cloud) * (rest * side);
            }
        } else {
            left *= if stage.is_opaque(h.tri) {
                0.0
            } else {
                1.0 - stage.cover(&h, ray.dir)
            };
        }
        left > 0.0
    });
    if taken == Vec3::ZERO {
        Vec3::splat(left)
    } else {
        fade(taken.max(Vec3::ZERO), 1.0) * left
    }
}
