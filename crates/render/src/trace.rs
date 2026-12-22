// SPDX-License-Identifier: MIT OR Apache-2.0
//! Following light back from the eye.

use crate::bvh::Ray;
use crate::film::Film;
use crate::lights::Glow;
use crate::sample::{disc, Sampler};
use crate::shade::Shader;
use crate::stage::Stage;
use glam::{Mat4, Vec2, Vec3};
use rayon::prelude::*;
use relieve_scene::{Camera, CameraKind, ObjectKind, Scene};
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
        *film = Film::new(view.width, view.height);
    }
    let pass = film.passes;
    let width = view.width as usize;
    let rows: Vec<Vec<[f32; 4]>> = (0..view.height as usize)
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
                    path(stage, ray, bounces, &mut s)
                })
                .collect()
        })
        .collect();
    if stop.load(Ordering::Relaxed) || rows.iter().any(|r| r.len() != width) {
        return false;
    }
    for (sum, new) in film.sum.iter_mut().zip(rows.iter().flatten()) {
        for k in 0..4 {
            sum[k] += new[k];
        }
    }
    film.passes += 1;
    true
}

fn path(stage: &Stage, mut ray: Ray, bounces: u32, s: &mut Sampler) -> [f32; 4] {
    let mut light = Vec3::ZERO;
    let mut carry = Vec3::ONE;
    let mut cover = 1.0;
    // How likely the last bounce was, to share the light out with aiming at it; `None` when
    // lights could not have been aimed at.
    let mut chance: Option<f32> = None;
    let mut depth = 0;
    let mut passed = 0;
    while depth <= bounces {
        let add = |light: &mut Vec3, more: Vec3| {
            if !more.is_finite() {
                return;
            }
            let top = more.max_element();
            *light += if depth > 1 && top > INDIRECT_LIMIT {
                more * (INDIRECT_LIMIT / top)
            } else {
                more
            };
        };
        let hit = stage.bvh.nearest(&ray, f32::MAX);
        let far = hit.map_or(f32::MAX, |h| h.t);
        if depth > 0 {
            // The eye does not see lamps, only what they light.
            stage.lights.along(&ray, far, |l, pdf| {
                let share = chance.map_or(1.0, |c| balance(c, pdf));
                add(&mut light, carry * l * share);
            });
        }
        let Some(hit) = hit else {
            if depth == 0 && stage.transparent {
                cover = 0.0;
            } else {
                add(&mut light, carry * stage.world.light(ray.dir));
            }
            break;
        };
        if !stage.is_opaque(hit.tri) && s.one() >= stage.cover(&hit) {
            // Straight on, as if nothing were there; a limit ends endless sheets.
            passed += 1;
            if passed > 64 {
                break;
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
            add(&mut light, carry * surface.emission * share);
        }
        if depth == bounces {
            break;
        }
        let shader = Shader::new(&surface, -ray.dir);
        let away = surface.flat * step(surface.at);
        let outside = surface.raised + away;
        let (pick, aim) = (s.one(), s.two());
        if let Some(a) = stage.lights.aim(outside, pick, aim) {
            let (f, pdf) = shader.look(a.dir);
            if f != Vec3::ZERO {
                let l = match a.light {
                    Glow::Light(l) => l,
                    Glow::Face { tri, u, v } => stage.glow(tri, u, v),
                };
                let ray = Ray {
                    from: outside,
                    dir: a.dir,
                };
                let seen = clear(stage, &ray, a.far * 0.9999 - step(outside));
                if seen > 0.0 {
                    add(
                        &mut light,
                        carry * f * l * (seen * balance(a.pdf, pdf) / a.pdf),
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
        ray = Ray {
            from: if inwards { surface.at - away } else { outside },
            dir: b.dir,
        };
        if depth >= 3 {
            // Dim paths end by chance, and those that go on make up for them.
            let keep = carry.max_element().clamp(0.02, 0.98);
            if s.one() >= keep {
                break;
            }
            carry /= keep;
        }
        depth += 1;
    }
    [light.x, light.y, light.z, cover]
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
fn clear(stage: &Stage, ray: &Ray, far: f32) -> f32 {
    let mut left = 1.0;
    stage.bvh.every(ray, far, |h| {
        left *= if stage.is_opaque(h.tri) {
            0.0
        } else {
            1.0 - stage.cover(&h)
        };
        left > 0.0
    });
    left
}
