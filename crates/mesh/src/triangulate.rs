// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cutting faces into triangles.

use crate::mesh::Mesh;
use glam::{Vec2, Vec3};

impl Mesh {
    /// Calls `emit` with the corners (positions in the face's ring) of the triangles of face `f`.
    pub fn triangles_of(&self, f: usize, mut emit: impl FnMut([usize; 3])) {
        let face = self.face(f);
        let at = |i: usize| self.positions[face[i] as usize];
        match face.len() {
            0..=2 => {}
            3 => emit([0, 1, 2]),
            4 => {
                // The diagonal that leaves both halves facing the same way, else the shorter one.
                let n = self.face_area_vector(f);
                let good = |a: usize, b: usize, c: usize| {
                    (at(b) - at(a)).cross(at(c) - at(a)).dot(n) > 0.0
                };
                let first = good(0, 1, 2) && good(0, 2, 3);
                let second = good(1, 2, 3) && good(1, 3, 0);
                let shorter = at(0).distance_squared(at(2)) <= at(1).distance_squared(at(3));
                if (first && (!second || shorter)) || (!second && shorter) {
                    emit([0, 1, 2]);
                    emit([0, 2, 3]);
                } else {
                    emit([1, 2, 3]);
                    emit([1, 3, 0]);
                }
            }
            _ => {
                let points: Vec<Vec3> = (0..face.len()).map(at).collect();
                for t in ear_clip(&points, self.face_area_vector(f)) {
                    emit(t);
                }
            }
        }
    }

    /// Every face as triangles of vertex indices, with the face each came from.
    pub fn triangles(&self) -> Vec<([u32; 3], u32)> {
        let mut out = Vec::with_capacity(self.corner_count());
        for f in 0..self.face_count() {
            let face = self.face(f);
            self.triangles_of(f, |t| out.push((t.map(|i| face[i]), f as u32)));
        }
        out
    }

    /// The same surface with every face a triangle.
    pub fn triangulated(&self) -> Mesh {
        let mut out = Mesh {
            positions: self.positions.clone(),
            seams: self.seams.clone(),
            ..Mesh::default()
        };
        for f in 0..self.face_count() {
            let (face, uvs) = (self.face(f), self.face_uvs(f));
            self.triangles_of(f, |t| {
                let uv: Vec<Vec2> = t.iter().filter_map(|i| uvs.get(*i).copied()).collect();
                out.push_face(
                    &t.map(|i| face[i]),
                    &uv,
                    self.material(f),
                    self.is_smooth(f),
                );
            });
        }
        out
    }
}

/// Triangles of a simple polygon, seen along `normal`. Always returns `n - 2` triangles, also for
/// a polygon that crosses itself.
fn ear_clip(points: &[Vec3], normal: Vec3) -> Vec<[usize; 3]> {
    let n = normal.normalize_or(Vec3::Z);
    let (u, v) = n.any_orthonormal_pair();
    let flat: Vec<Vec2> = points
        .iter()
        .map(|p| Vec2::new(p.dot(u), p.dot(v)))
        .collect();
    // any_orthonormal_pair gives u × v = ±n; keep the ring counter-clockwise.
    let sign = if u.cross(v).dot(n) < 0.0 { -1.0 } else { 1.0 };
    let turn =
        |a: usize, b: usize, c: usize| sign * (flat[b] - flat[a]).perp_dot(flat[c] - flat[a]);
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut out = Vec::with_capacity(points.len().saturating_sub(2));
    while left.len() > 3 {
        let m = left.len();
        let mut best: Option<(usize, f32)> = None;
        for i in 0..m {
            let (a, b, c) = (left[(i + m - 1) % m], left[i], left[(i + 1) % m]);
            if turn(a, b, c) <= 0.0 {
                continue;
            }
            let blocked = left.iter().any(|p| {
                *p != a
                    && *p != b
                    && *p != c
                    && turn(a, b, *p) >= 0.0
                    && turn(b, c, *p) >= 0.0
                    && turn(c, a, *p) >= 0.0
            });
            if blocked {
                continue;
            }
            // The ear with the shortest new side gives the rounder triangles.
            let d = flat[a].distance_squared(flat[c]);
            if best.is_none_or(|(_, e)| d < e) {
                best = Some((i, d));
            }
        }
        let i = best.map_or(0, |(i, _)| i);
        out.push([left[(i + m - 1) % m], left[i], left[(i + 1) % m]]);
        left.remove(i);
    }
    if let [a, b, c] = left[..] {
        out.push([a, b, c]);
    }
    out
}
