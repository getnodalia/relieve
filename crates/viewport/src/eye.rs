// SPDX-License-Identifier: MIT OR Apache-2.0
//! Where the scene is seen from.

use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use std::f32::consts::{FRAC_PI_2, PI};

/// The width of the frame that focal lengths are given for, in millimetres.
const FRAME: f32 = 36.0;

/// The sides a scene can be looked at from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Side {
    Front,
    Back,
    Right,
    Left,
    Top,
    Bottom,
}

/// An eye that goes around a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    /// What it looks at.
    pub target: Vec3,
    /// Where it is around Z, in radians: 0 is in front, on −Y.
    pub yaw: f32,
    /// How high, in radians: 0 is level, π/2 on top.
    pub pitch: f32,
    /// Metres to the target.
    pub distance: f32,
    /// Whether far things look as large as near ones.
    pub flat: bool,
    /// Focal length in millimetres.
    pub focal: f32,
}

impl Default for Eye {
    fn default() -> Self {
        Eye {
            target: Vec3::Z * 0.8,
            yaw: 0.7,
            pitch: 0.42,
            distance: 9.0,
            flat: false,
            focal: 50.0,
        }
    }
}

impl Eye {
    /// The rotation from the eye's axes (X right, Y up, −Z ahead) to the world.
    pub fn turn(&self) -> Quat {
        Quat::from_rotation_z(self.yaw) * Quat::from_rotation_x(FRAC_PI_2 - self.pitch)
    }

    /// From the eye's space to the world.
    pub fn place(&self) -> Mat4 {
        let turn = self.turn();
        Mat4::from_rotation_translation(turn, self.target + turn * Vec3::Z * self.distance)
    }

    /// Goes around, by an angle to the right and one up.
    pub fn orbit(&mut self, yaw: f32, pitch: f32) {
        self.yaw = (self.yaw + yaw).rem_euclid(2.0 * PI);
        self.pitch = (self.pitch + pitch).clamp(-FRAC_PI_2, FRAC_PI_2);
    }

    /// Metres across the view at the target.
    pub fn width(&self) -> f32 {
        self.distance * FRAME / self.focal
    }

    /// Moves along the view, so that what is at the target's depth follows a pointer that went
    /// `by` in a view `wide`, both in the same unit.
    pub fn pan(&mut self, by: Vec2, wide: f32) {
        let k = self.width() / wide.max(1.0);
        self.target += self.turn() * Vec3::new(-by.x * k, by.y * k, 0.0);
    }

    /// Goes nearer (above 1) or away (below 1).
    pub fn zoom(&mut self, by: f32) {
        self.distance = (self.distance / by.clamp(0.01, 100.0)).clamp(1e-3, 1e5);
    }

    /// Looks from a side, without perspective, as drawings do.
    pub fn look_from(&mut self, side: Side) {
        (self.yaw, self.pitch) = match side {
            Side::Front => (0.0, 0.0),
            Side::Back => (PI, 0.0),
            Side::Right => (FRAC_PI_2, 0.0),
            Side::Left => (1.5 * PI, 0.0),
            Side::Top => (0.0, FRAC_PI_2),
            Side::Bottom => (0.0, -FRAC_PI_2),
        };
        self.flat = true;
    }

    /// The side it looks from exactly, if it does.
    pub fn side(&self) -> Option<Side> {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let level = near(self.pitch, 0.0);
        if near(self.pitch, FRAC_PI_2) {
            Some(Side::Top)
        } else if near(self.pitch, -FRAC_PI_2) {
            Some(Side::Bottom)
        } else if level && (near(self.yaw, 0.0) || near(self.yaw, 2.0 * PI)) {
            Some(Side::Front)
        } else if level && near(self.yaw, PI) {
            Some(Side::Back)
        } else if level && near(self.yaw, FRAC_PI_2) {
            Some(Side::Right)
        } else if level && near(self.yaw, 1.5 * PI) {
            Some(Side::Left)
        } else {
            None
        }
    }

    /// Shows all of a box, in a view with this width over height.
    pub fn frame(&mut self, lo: Vec3, hi: Vec3, aspect: f32) {
        let r = ((hi - lo).length() * 0.5).clamp(1e-3, 1e5);
        if !lo.is_finite() || !hi.is_finite() {
            return;
        }
        self.target = (lo + hi) * 0.5;
        let half = (FRAME * 0.5 / self.focal) * aspect.recip().min(1.0);
        let half = half.atan().sin().max(1e-3);
        self.distance = (r * 1.05 / half).clamp(1e-3, 1e5);
    }

    /// The view on a surface of this size.
    pub fn view(&self, size: Vec2) -> View {
        let half = FRAME * 0.5 / self.focal;
        let half = Vec2::new(half, half * size.y / size.x.max(1.0));
        if self.flat {
            View::flat(self.place(), half * self.distance, self.distance, size)
        } else {
            View::deep(self.place(), half, self.distance * 1e-3, size)
        }
    }
}

/// A place to look from and a surface to see it on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// From the eye's space to the world.
    pub place: Mat4,
    /// From the world to the surface, with depth from 1 near to 0 far.
    pub to_clip: Mat4,
    /// The way back.
    pub from_clip: Mat4,
    /// The size of the surface.
    pub size: Vec2,
    /// Whether there is no perspective.
    pub flat: bool,
}

impl View {
    /// With perspective. `half` is half the size of what is seen a metre ahead.
    pub fn deep(place: Mat4, half: Vec2, near: f32, size: Vec2) -> View {
        let near = near.max(1e-5);
        let proj = Mat4::from_cols(
            Vec4::X / half.x.max(1e-6),
            Vec4::Y / half.y.max(1e-6),
            Vec4::new(0.0, 0.0, 0.0, -1.0),
            Vec4::new(0.0, 0.0, near, 0.0),
        );
        View::new(place, proj, size, false)
    }

    /// Without. `half` is half the size of what is seen; `far` how far around the eye there is
    /// something to see.
    pub fn flat(place: Mat4, half: Vec2, far: f32, size: Vec2) -> View {
        // Things behind the eye are seen too, as distance has no meaning here.
        let reach = far.max(1.0) * 100.0;
        let proj = Mat4::orthographic_rh(
            -half.x.max(1e-6),
            half.x.max(1e-6),
            -half.y.max(1e-6),
            half.y.max(1e-6),
            reach,
            -reach,
        );
        View::new(place, proj, size, true)
    }

    fn new(place: Mat4, proj: Mat4, size: Vec2, flat: bool) -> View {
        let to_clip = proj * place.inverse();
        View {
            place,
            to_clip,
            from_clip: to_clip.inverse(),
            size,
            flat,
        }
    }

    /// Where a point is on the surface, from the top left, and its depth; `None` behind the eye.
    pub fn project(&self, p: Vec3) -> Option<(Vec2, f32)> {
        let c = self.to_clip * p.extend(1.0);
        if !c.is_finite() || c.w <= 1e-6 {
            return None;
        }
        let n = c.truncate() / c.w;
        let at = Vec2::new(n.x * 0.5 + 0.5, 0.5 - n.y * 0.5) * self.size;
        Some((at, n.z))
    }

    /// The line that starts at the eye and goes through a point of the surface: a point on it and
    /// its direction.
    pub fn ray(&self, at: Vec2) -> (Vec3, Vec3) {
        let n = at / self.size.max(Vec2::ONE);
        let (x, y) = (n.x * 2.0 - 1.0, 1.0 - n.y * 2.0);
        let on = |z: f32| {
            let p = self.from_clip * Vec4::new(x, y, z, 1.0);
            p.truncate() / p.w
        };
        if self.flat {
            return (on(1.0), self.ahead());
        }
        let from = self.place.w_axis.truncate();
        (from, (on(1.0) - from).normalize_or(self.ahead()))
    }

    /// The direction it looks in.
    pub fn ahead(&self) -> Vec3 {
        -self.place.z_axis.truncate().normalize_or(Vec3::Z)
    }

    /// Its right and its up.
    pub fn axes(&self) -> Mat3 {
        Mat3::from_mat4(self.place)
    }

    /// Metres per unit of the surface, at a point.
    pub fn scale_at(&self, p: Vec3) -> f32 {
        let c = self.to_clip * p.extend(1.0);
        let wide = self.to_clip.row(0).truncate().length().max(1e-12);
        2.0 * c.w.abs() / (wide * self.size.x.max(1.0))
    }
}
