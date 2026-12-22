// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a scene is made of.

use crate::material::MaterialId;
use glam::{EulerRot, Mat4, Quat, Vec3};
use relieve_mesh::modifier::Entry;
use relieve_mesh::Mesh;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Names an object in its scene. Never used twice.
pub type ObjectId = u32;

/// Where an object is, relative to its parent.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// In metres.
    pub location: Vec3,
    /// Turns around X, then Y, then Z, in radians.
    pub rotation: Vec3,
    /// Along its own axes.
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            location: Vec3::ZERO,
            rotation: Vec3::ZERO,
            scale: Vec3::ONE,
        }
    }
}

impl Transform {
    /// At a place, neither turned nor scaled.
    pub fn at(location: Vec3) -> Transform {
        Transform {
            location,
            ..Transform::default()
        }
    }

    /// The rotation as a quaternion.
    pub fn quat(&self) -> Quat {
        Quat::from_euler(
            EulerRot::ZYX,
            self.rotation.z,
            self.rotation.y,
            self.rotation.x,
        )
    }

    /// Sets the rotation from a quaternion.
    pub fn set_quat(&mut self, q: Quat) {
        let (z, y, x) = q.normalize().to_euler(EulerRot::ZYX);
        let r = Vec3::new(x, y, z);
        if r.is_finite() {
            self.rotation = r;
        }
    }

    /// As a matrix.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.quat(), self.location)
    }

    /// The nearest transform to a matrix, and whether it is the same: a skewed matrix has none.
    pub fn from_matrix(m: Mat4) -> (Transform, bool) {
        if !m.is_finite() {
            return (Transform::default(), false);
        }
        let (scale, q, location) = m.to_scale_rotation_translation();
        let mut t = Transform {
            location,
            rotation: Vec3::ZERO,
            scale: if scale.is_finite() { scale } else { Vec3::ONE },
        };
        if q.is_finite() && q.length_squared() > 0.5 {
            t.set_quat(q);
        }
        let size = m.to_cols_array().iter().fold(1.0f32, |a, v| a.max(v.abs()));
        (t, t.matrix().abs_diff_eq(m, size * 1e-3))
    }

    /// Whether every number is finite.
    pub fn is_finite(&self) -> bool {
        self.location.is_finite() && self.rotation.is_finite() && self.scale.is_finite()
    }

    /// Looks from `eye` towards `target`, as a camera or a light does.
    pub fn looking(eye: Vec3, target: Vec3) -> Transform {
        let back = (eye - target).normalize_or(Vec3::Z);
        let right = Vec3::Z.cross(back).normalize_or(Vec3::X);
        let mut t = Transform::at(eye);
        t.set_quat(Quat::from_mat3(&glam::Mat3::from_cols(
            right,
            back.cross(right),
            back,
        )));
        t
    }
}

/// The mesh of an object and what is done to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshData {
    /// The mesh as edited, before modifiers. Objects may share it.
    #[serde(skip)]
    pub mesh: Arc<Mesh>,
    /// What is done to it, in order.
    #[serde(default)]
    pub modifiers: Vec<Entry>,
    /// The material of each slot its faces name; `None` is the plain one.
    #[serde(default)]
    pub slots: Vec<Option<MaterialId>>,
    /// Smooth faces that turn more than this many degrees still show an edge.
    #[serde(default = "smooth_angle")]
    pub smooth_angle: f32,
}

fn smooth_angle() -> f32 {
    180.0
}

impl MeshData {
    /// A mesh with neither modifiers nor materials.
    pub fn new(mesh: Mesh) -> MeshData {
        MeshData {
            mesh: Arc::new(mesh),
            modifiers: Vec::new(),
            slots: Vec::new(),
            smooth_angle: smooth_angle(),
        }
    }

    /// Lets the edges a cut leaves show on a mesh that was smooth all over.
    pub fn show_edges(&mut self) {
        const ANGLE: f32 = 40.0;
        if self.smooth_angle >= smooth_angle() {
            self.smooth_angle = ANGLE;
        }
    }

    /// The material of a slot.
    pub fn slot(&self, i: u16) -> Option<MaterialId> {
        // Faces past the last slot use the last one.
        let i = (i as usize).min(self.slots.len().saturating_sub(1));
        self.slots.get(i).copied().flatten()
    }
}

/// The shape of a light.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum LightKind {
    /// So far away that it comes from one direction.
    Sun {
        /// How wide it looks, in degrees; wider makes softer shadows.
        angle: f32,
    },
    /// Shines all around.
    Point {
        /// Of the glowing ball.
        radius: f32,
    },
    /// Shines in a cone.
    Spot {
        /// Of the glowing ball.
        radius: f32,
        /// Of the cone from side to side, in degrees.
        angle: f32,
        /// The share of the cone that fades out.
        blend: f32,
    },
    /// A glowing rectangle that shines one way.
    Area {
        /// Along its X.
        width: f32,
        /// Along its Y.
        height: f32,
    },
}

/// A light.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    /// Its shape.
    #[serde(flatten)]
    pub kind: LightKind,
    /// Its colour.
    pub color: Vec3,
    /// Watts, or watts per square metre for a sun.
    pub power: f32,
}

/// How a camera sees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum CameraKind {
    /// Far things look smaller.
    Perspective {
        /// Focal length in millimetres over a 36 mm wide frame.
        focal: f32,
    },
    /// Far things look as big as near ones.
    Orthographic {
        /// Metres from side to side of the longer side.
        size: f32,
    },
}

/// A camera.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    /// Its projection.
    pub kind: CameraKind,
    /// Nothing nearer is seen.
    pub near: f32,
    /// Nor farther.
    pub far: f32,
    /// Where things are sharp, in metres.
    pub focus: f32,
    /// The lens opening; zero keeps everything sharp.
    pub f_stop: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            kind: CameraKind::Perspective { focal: 50.0 },
            near: 0.05,
            far: 1000.0,
            focus: 5.0,
            f_stop: 0.0,
        }
    }
}

/// The width of the camera's frame in millimetres.
pub const FRAME: f32 = 36.0;

impl Camera {
    /// How far to each side it sees one metre away (perspective), or in metres (orthographic),
    /// for a picture of `width` by `height`.
    pub fn half_extent(&self, width: f32, height: f32) -> glam::Vec2 {
        let long = width.max(height).max(1.0);
        let half = match self.kind {
            CameraKind::Perspective { focal } => FRAME * 0.5 / focal.max(0.1),
            CameraKind::Orthographic { size } => size.abs().max(1e-4) * 0.5,
        };
        glam::Vec2::new(width, height) / long * half
    }
}

/// What an object is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ObjectKind {
    /// A shape.
    Mesh(MeshData),
    /// A light.
    Light(Light),
    /// A camera.
    Camera(Camera),
    /// Only a place, to hold others.
    Empty,
}

/// A thing in the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Object {
    /// Its own number.
    pub id: ObjectId,
    /// Its name.
    pub name: String,
    /// The object it moves with.
    pub parent: Option<ObjectId>,
    /// Where it is, relative to its parent.
    pub transform: Transform,
    /// Whether the viewport shows it.
    pub visible: bool,
    /// Whether pictures show it.
    pub rendered: bool,
    /// What it is.
    pub kind: ObjectKind,
}

impl Object {
    /// Its mesh, if it is one.
    pub fn mesh(&self) -> Option<&MeshData> {
        match &self.kind {
            ObjectKind::Mesh(m) => Some(m),
            _ => None,
        }
    }

    /// Its mesh, to change it.
    pub fn mesh_mut(&mut self) -> Option<&mut MeshData> {
        match &mut self.kind {
            ObjectKind::Mesh(m) => Some(m),
            _ => None,
        }
    }
}
