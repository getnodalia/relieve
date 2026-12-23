// SPDX-License-Identifier: MIT OR Apache-2.0
//! The faces around each vertex, and corner normals of only some faces from them.

use crate::mesh::Mesh;
use glam::Vec3;

/// The faces around each vertex, packed.
#[derive(Clone, Debug, Default)]
pub struct Fans {
    starts: Vec<u32>,
    faces: Vec<u32>,
}

impl Fans {
    /// Those of `mesh`, counting only the faces that `pick` takes.
    pub fn new(mesh: &Mesh, pick: impl Fn(usize) -> bool) -> Fans {
        let mut starts = vec![0u32; mesh.vertex_count() + 1];
        let picked = || (0..mesh.face_count()).filter(|f| pick(*f));
        for f in picked() {
            for v in mesh.face(f) {
                starts[*v as usize + 1] += 1;
            }
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut fill = starts.clone();
        let mut faces = vec![0u32; starts.last().copied().unwrap_or(0) as usize];
        for f in picked() {
            for v in mesh.face(f) {
                let slot = &mut fill[*v as usize];
                faces[*slot as usize] = f as u32;
                *slot += 1;
            }
        }
        Fans { starts, faces }
    }

    /// The faces around a vertex; none for one that does not exist.
    pub fn of(&self, v: u32) -> &[u32] {
        let v = v as usize;
        match (self.starts.get(v), self.starts.get(v + 1)) {
            (Some(a), Some(b)) => self.faces.get(*a as usize..*b as usize).unwrap_or(&[]),
            _ => &[],
        }
    }
}

/// The normals of a face's corners, in `out`. `fans` holds the smooth faces only and `area` is
/// each face's area vector; `cos` is that of the largest angle that is still smooth.
pub(crate) fn face_normals(
    mesh: &Mesh,
    fans: &Fans,
    cos: f32,
    f: usize,
    area: impl Fn(usize) -> Vec3,
    out: &mut Vec<Vec3>,
) {
    let own = area(f).normalize_or_zero();
    if !mesh.is_smooth(f) {
        out.extend(std::iter::repeat_n(own, mesh.face(f).len()));
        return;
    }
    for v in mesh.face(f) {
        let mut sum = Vec3::ZERO;
        for g in fans.of(*v) {
            let a = area(*g as usize);
            if a.normalize_or_zero().dot(own) >= cos - 1e-5 {
                sum += a;
            }
        }
        let n = sum.normalize_or_zero();
        out.push(if n == Vec3::ZERO { own } else { n });
    }
}
