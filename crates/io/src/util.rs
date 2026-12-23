// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the readers and writers share.

use crate::ExportOptions;
use glam::{Mat4, Vec2, Vec3};
use relieve_mesh::{Mesh, MeshError};
use relieve_scene::{Evaluator, Material, MaterialId, Object, Scene};
use std::collections::HashMap;

/// Turns Y up into Z up.
pub(crate) fn y_to_z() -> Mat4 {
    Mat4::from_cols_array(&[
        1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ])
}

/// Collects faces from a file, joining vertices in the same place.
#[derive(Default)]
pub(crate) struct Builder {
    positions: Vec<Vec3>,
    known: HashMap<[u32; 3], u32>,
    starts: Vec<u32>,
    corners: Vec<u32>,
    uvs: Vec<Vec2>,
    normals: Vec<Vec3>,
    materials: Vec<u16>,
    smooth: Vec<Option<bool>>,
    any_uv: bool,
    any_normal: bool,
    /// Faces left out for having fewer than three different vertices.
    pub dropped: usize,
}

/// A face corner: where, and its texture coordinate and normal if the file gives them.
#[derive(Clone, Copy)]
pub(crate) struct Corner {
    pub at: Vec3,
    pub uv: Option<Vec2>,
    pub normal: Option<Vec3>,
}

impl Builder {
    pub fn vertex(&mut self, p: Vec3) -> u32 {
        // Adding zero makes -0 the same as 0.
        let p = if p.is_finite() { p + 0.0 } else { Vec3::ZERO };
        *self
            .known
            .entry(p.to_array().map(f32::to_bits))
            .or_insert_with(|| {
                self.positions.push(p);
                (self.positions.len() - 1) as u32
            })
    }

    /// Adds a face. `smooth`: `None` to tell from its normals.
    pub fn face(&mut self, face: &[Corner], material: u16, smooth: Option<bool>) {
        if self.starts.is_empty() {
            self.starts.push(0);
        }
        let from = self.corners.len();
        for c in face {
            let v = self.vertex(c.at);
            if self.corners[from..].contains(&v) {
                continue;
            }
            self.corners.push(v);
            self.any_uv |= c.uv.is_some();
            self.any_normal |= c.normal.is_some();
            let uv = c.uv.filter(|u| u.is_finite()).unwrap_or_default();
            self.uvs.push(uv);
            let n = c.normal.filter(|n| n.is_finite()).unwrap_or_default();
            self.normals.push(n.normalize_or_zero());
        }
        if self.corners.len() - from < 3 {
            self.corners.truncate(from);
            self.uvs.truncate(from);
            self.normals.truncate(from);
            self.dropped += 1;
            return;
        }
        self.starts.push(self.corners.len() as u32);
        self.materials.push(material);
        self.smooth.push(smooth);
    }

    pub fn is_empty(&self) -> bool {
        self.materials.is_empty()
    }

    pub fn finish(mut self) -> Result<Mesh, MeshError> {
        if self.starts.is_empty() {
            self.starts.push(0);
        }
        if !self.any_uv {
            self.uvs.clear();
        }
        let faces = self.materials.len();
        let plain = Mesh::from_parts(
            self.positions,
            self.starts,
            self.corners,
            self.uvs,
            Vec::new(),
            self.materials,
            self.smooth.iter().map(|s| s.unwrap_or(false)).collect(),
        )?;
        if !self.any_normal {
            return Ok(plain);
        }
        let mut smooth = vec![false; faces];
        for f in 0..faces {
            let own = plain.face_normal(f);
            let given = &mut self.normals[plain.range(f)];
            for n in given.iter_mut().filter(|n| **n == Vec3::ZERO) {
                *n = own;
            }
            smooth[f] = self.smooth[f].unwrap_or(given.iter().any(|n| n.dot(own) < 0.9995));
        }
        Mesh::from_parts(
            plain.positions().to_vec(),
            plain.starts().to_vec(),
            plain.corners().to_vec(),
            plain.uvs().to_vec(),
            self.normals,
            (0..faces).map(|f| plain.material(f)).collect(),
            smooth,
        )
    }
}

/// The objects to write.
pub(crate) fn chosen<'a>(
    scene: &'a Scene,
    options: &'a ExportOptions,
) -> impl Iterator<Item = &'a Object> {
    scene.objects.iter().filter(|o| {
        if options.only.is_empty() {
            scene.is_shown(o.id)
        } else {
            options.only.contains(&o.id)
        }
    })
}

/// A mesh with its modifiers applied, moved to its place in the world.
pub(crate) struct Placed<'a> {
    pub object: &'a Object,
    pub mesh: Mesh,
    /// Normals per corner, turned with the mesh.
    pub normals: Vec<Vec3>,
}

/// Every mesh to write, in the world, with the file's way up.
pub(crate) fn placed<'a>(
    scene: &'a Scene,
    y_up: bool,
    options: &'a ExportOptions,
) -> Vec<Placed<'a>> {
    let places = scene.matrices();
    let turn = if y_up {
        y_to_z().inverse()
    } else {
        Mat4::IDENTITY
    } * Mat4::from_scale(Vec3::splat(1.0 / options.scale()));
    let mut ev = Evaluator::default();
    chosen(scene, options)
        .filter_map(|o| {
            let data = o.mesh()?;
            let mut mesh = (*ev.get(scene, o.id, data).mesh).clone();
            let at = turn * places.get(&o.id).copied().unwrap_or_default();
            let mut normals = mesh.corner_normals(data.smooth_angle.to_radians());
            turn_normals(&mut normals, at);
            if at.determinant() < 0.0 {
                // Faces are turned round, and their corners with them.
                for f in 0..mesh.face_count() {
                    normals[mesh.range(f)].reverse();
                }
            }
            mesh.transform(at);
            Some(Placed {
                object: o,
                mesh,
                normals,
            })
        })
        .collect()
}

pub(crate) fn turn_normals(normals: &mut [Vec3], m: Mat4) {
    let n = glam::Mat3::from_mat4(m).inverse().transpose();
    if n.is_finite() {
        for v in normals {
            *v = (n * *v).normalize_or_zero();
        }
    }
}

/// The materials used by the slots of the given objects, in order, and where each is.
pub(crate) fn used_materials<'a>(
    scene: &'a Scene,
    objects: impl Iterator<Item = &'a Object>,
) -> (Vec<&'a Material>, HashMap<MaterialId, usize>) {
    let mut list = Vec::new();
    let mut at = HashMap::new();
    for id in objects
        .filter_map(|o| o.mesh())
        .flat_map(|m| m.slots.iter().flatten())
    {
        if let (false, Some(m)) = (at.contains_key(id), scene.material(*id)) {
            at.insert(*id, list.len());
            list.push(m);
        }
    }
    (list, at)
}

/// Decodes base64, with or without padding.
pub fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut n) = (0u32, 0);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' => continue,
            _ => return None,
        };
        bits = (bits << 6) | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

/// A name for a file made from the name of something in the scene.
pub(crate) fn file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('.').to_owned();
    if s.is_empty() {
        "file".into()
    } else {
        s
    }
}

/// The pictures in use as files with different names: the picture's number, name and place.
pub(crate) fn picture_files(scene: &Scene, used: &[u32]) -> Vec<(u32, String)> {
    let mut taken: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for id in used {
        let Some(img) = scene.image(*id) else {
            continue;
        };
        let ending = if img.mime() == Some("image/jpeg") {
            "jpg"
        } else {
            "png"
        };
        let base = file_name(&img.name);
        let base = base
            .strip_suffix(&format!(".{ending}"))
            .unwrap_or(&base)
            .to_owned();
        let mut name = format!("{base}.{ending}");
        let mut n = 2;
        while taken.contains(&name.to_lowercase()) {
            name = format!("{base}_{n}.{ending}");
            n += 1;
        }
        taken.push(name.to_lowercase());
        out.push((*id, name));
    }
    out
}
