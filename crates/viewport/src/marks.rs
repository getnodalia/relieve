// SPDX-License-Identifier: MIT OR Apache-2.0
//! Lines that stand for what has no surface: lights, cameras and empties.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use relieve_scene::{Camera, Light, LightKind, ObjectId, ObjectKind, Scene};
use std::f32::consts::TAU;

/// A thick line with round ends, or a dot when both ends are the same.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Capsule {
    /// One end.
    pub a: [f32; 3],
    /// How thick, in pixels.
    pub thick: f32,
    /// The other end.
    pub b: [f32; 3],
    /// Red, green, blue and alpha.
    pub color: [u8; 4],
}

impl Capsule {
    /// A line.
    pub fn line(a: Vec3, b: Vec3, thick: f32, color: [u8; 4]) -> Capsule {
        Capsule {
            a: a.to_array(),
            thick,
            b: b.to_array(),
            color,
        }
    }

    /// A dot.
    pub fn dot(at: Vec3, thick: f32, color: [u8; 4]) -> Capsule {
        Capsule::line(at, at, thick, color)
    }
}

/// The lines of each object that has them, in the world.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    /// Whose, and between which points.
    pub lines: Vec<(ObjectId, Vec3, Vec3)>,
}

impl Marks {
    /// Of everything that is shown. `size` says how many metres an icon should have at a point, so
    /// that lights can be seen from any distance.
    pub fn of(scene: &Scene, skip: Option<ObjectId>, size: impl Fn(Vec3) -> f32) -> Marks {
        let mut out = Marks::default();
        let places = scene.matrices();
        let aspect = scene.render.height as f32 / scene.render.width.max(1) as f32;
        for o in &scene.objects {
            let Some(m) = places.get(&o.id).filter(|m| m.is_finite()) else {
                continue;
            };
            if skip == Some(o.id) || !scene.is_shown(o.id) {
                continue;
            }
            let at = m.w_axis.truncate();
            // Without its scale: a light's icon is not a thing.
            let (_, turn, _) = m.to_scale_rotation_translation();
            let turn = if turn.is_finite() {
                turn
            } else {
                glam::Quat::IDENTITY
            };
            let m = Mat4::from_rotation_translation(turn, at);
            let mut pen = Pen {
                out: &mut out.lines,
                id: o.id,
                m,
            };
            match &o.kind {
                ObjectKind::Mesh(_) => {}
                ObjectKind::Light(l) => pen.light(l, size(at)),
                ObjectKind::Camera(c) => pen.camera(c, aspect, size(at)),
                ObjectKind::Empty => {
                    for a in Vec3::AXES {
                        pen.line(-a * size(at), a * size(at));
                    }
                }
            }
        }
        out
    }
}

struct Pen<'a> {
    out: &'a mut Vec<(ObjectId, Vec3, Vec3)>,
    id: ObjectId,
    m: Mat4,
}

impl Pen<'_> {
    fn line(&mut self, a: Vec3, b: Vec3) {
        let (a, b) = (self.m.transform_point3(a), self.m.transform_point3(b));
        self.out.push((self.id, a, b));
    }

    fn ring(&mut self, at: Vec3, x: Vec3, y: Vec3) {
        const N: usize = 32;
        let p = |i: usize| {
            let a = i as f32 / N as f32 * TAU;
            at + x * a.cos() + y * a.sin()
        };
        for i in 0..N {
            self.line(p(i), p(i + 1));
        }
    }

    fn light(&mut self, l: &Light, s: f32) {
        let (x, y, z) = (Vec3::X, Vec3::Y, Vec3::Z);
        match l.kind {
            LightKind::Point { radius } => {
                let r = radius.max(s * 0.35);
                self.ring(Vec3::ZERO, x * r, y * r);
                self.ring(Vec3::ZERO, y * r, z * r);
                self.ring(Vec3::ZERO, z * r, x * r);
            }
            LightKind::Sun { .. } => {
                self.ring(Vec3::ZERO, x * s * 0.35, y * s * 0.35);
                for i in 0..8 {
                    let a = i as f32 / 8.0 * TAU;
                    let d = Vec3::new(a.cos(), a.sin(), 0.0);
                    self.line(d * s * 0.55, d * s * 0.85);
                }
                self.line(-z * s * 0.4, -z * s * 3.0);
            }
            LightKind::Spot { angle, .. } => {
                let half = (angle.to_radians() * 0.5).clamp(0.01, 1.5);
                let far = s * 2.5;
                let r = far * half.tan().min(4.0);
                self.ring(-z * far, x * r, y * r);
                for d in [x, -x, y, -y] {
                    self.line(Vec3::ZERO, -z * far + d * r);
                }
            }
            LightKind::Area { width, height } => {
                let (w, h) = (x * width * 0.5, y * height * 0.5);
                let c = [-w - h, w - h, w + h, h - w];
                for i in 0..4 {
                    self.line(c[i], c[(i + 1) % 4]);
                }
                self.line(Vec3::ZERO, -z * s * 1.6);
            }
        }
    }

    fn camera(&mut self, c: &Camera, aspect: f32, s: f32) {
        let half = c.half_extent(1.0, aspect);
        let far = s * 1.8;
        let (w, h, from) = match c.kind {
            relieve_scene::CameraKind::Perspective { .. } => {
                (half.x * far, half.y * far, Vec3::ZERO)
            }
            relieve_scene::CameraKind::Orthographic { .. } => (half.x, half.y, -Vec3::Z * 0.0),
        };
        let at = -Vec3::Z * far;
        let (x, y) = (Vec3::X * w, Vec3::Y * h);
        let c = [at - x - y, at + x - y, at + x + y, at - x + y];
        for i in 0..4 {
            self.line(c[i], c[(i + 1) % 4]);
            self.line(from, c[i]);
        }
        // Which way is up.
        let top = at + y * 1.12;
        let (l, r, up) = (top - x * 0.35, top + x * 0.35, top + y * 0.45);
        self.line(l, r);
        self.line(r, up);
        self.line(up, l);
    }
}
