// SPDX-License-Identifier: MIT OR Apache-2.0
//! Texture coordinates from the shape itself.

use crate::mesh::{edge_key, Mesh};
use crate::topology::{ring_edges, Topology};
use glam::{Vec2, Vec3};

/// The two directions a picture runs along on a surface facing `n`: right, and up.
fn frame(n: Vec3) -> (Vec3, Vec3) {
    if n.z.abs() > 0.999 {
        return (Vec3::X * n.z.signum(), Vec3::Y);
    }
    let right = Vec3::Z.cross(n).normalize_or(Vec3::X);
    (right, n.cross(right))
}

fn replace(mesh: &mut Mesh, uvs: Vec<Vec2>) {
    if uvs.len() == mesh.corner_count() && uvs.iter().all(|u| u.is_finite()) {
        mesh.uvs = uvs;
    }
}

/// Projects each face from the side of a box it faces most. `scale` is how many times the
/// picture repeats per unit.
pub fn unwrap_box(mesh: &mut Mesh, scale: f32) {
    let mut uvs = Vec::with_capacity(mesh.corner_count());
    for f in 0..mesh.face_count() {
        let n = mesh.face_normal(f);
        let a = n.abs();
        let side = if a.z >= a.x && a.z >= a.y {
            Vec3::Z * n.z.signum()
        } else if a.x >= a.y {
            Vec3::X * n.x.signum()
        } else {
            Vec3::Y * n.y.signum()
        };
        let (right, up) = frame(side);
        for v in mesh.face(f) {
            let p = mesh.positions()[*v as usize];
            uvs.push(Vec2::new(p.dot(right), p.dot(up)) * scale + 0.5);
        }
    }
    replace(mesh, uvs);
}

/// Projects the whole mesh along `direction` and fits it in the picture.
pub fn unwrap_planar(mesh: &mut Mesh, direction: Vec3) {
    let (right, up) = frame(direction.normalize_or(Vec3::Z));
    let flat: Vec<Vec2> = mesh
        .corners()
        .iter()
        .map(|v| {
            let p = mesh.positions()[*v as usize];
            Vec2::new(p.dot(right), p.dot(up))
        })
        .collect();
    let (Some(lo), Some(hi)) = (
        flat.iter().copied().reduce(Vec2::min),
        flat.iter().copied().reduce(Vec2::max),
    ) else {
        return;
    };
    let span = (hi - lo).max_element().max(1e-9);
    replace(mesh, flat.iter().map(|u| (*u - lo) / span).collect());
}

/// Longitude and latitude around the middle of the mesh.
pub fn unwrap_sphere(mesh: &mut Mesh) {
    let Some((lo, hi)) = mesh.bounds() else {
        return;
    };
    let mid = (lo + hi) * 0.5;
    let mut uvs = Vec::with_capacity(mesh.corner_count());
    for f in 0..mesh.face_count() {
        let from = uvs.len();
        let mut pole = Vec::new();
        for (i, v) in mesh.face(f).iter().enumerate() {
            let d = (mesh.positions()[*v as usize] - mid).normalize_or_zero();
            if d.x.abs() + d.y.abs() < 1e-5 {
                pole.push(from + i);
            }
            uvs.push(Vec2::new(
                d.y.atan2(d.x) / std::f32::consts::TAU + 0.5,
                0.5 + d.z.clamp(-1.0, 1.0).asin() / std::f32::consts::PI,
            ));
        }
        // A face over the seam goes on past the right edge instead of back across the picture.
        let own = &mut uvs[from..];
        let sides = || (0..own.len()).filter(|i| !pole.contains(&(from + i)));
        let most = sides().map(|i| own[i].x).fold(0.0, f32::max);
        let wraps: Vec<usize> = sides().filter(|i| most - own[*i].x > 0.5).collect();
        for i in wraps {
            own[i].x += 1.0;
        }
        let (sum, n) = (0..own.len())
            .filter(|i| !pole.contains(&(from + i)))
            .fold((0.0, 0), |(s, n), i| (s + own[i].x, n + 1));
        for i in pole {
            uvs[i].x = sum / n.max(1) as f32;
        }
    }
    replace(mesh, uvs);
}

/// Cuts the surface into charts of faces that turn less than `max_angle` (radians) from the
/// first one, lays each flat and packs them side by side in the picture, `margin` apart.
pub fn unwrap_charts(mesh: &mut Mesh, max_angle: f32, margin: f32) {
    let topo = Topology::new(mesh);
    let n = mesh.face_count();
    let normals: Vec<Vec3> = (0..n).map(|f| mesh.face_normal(f)).collect();
    let cos = max_angle.clamp(0.02, 1.5).cos();
    let mut chart = vec![usize::MAX; n];
    let mut seeds: Vec<usize> = (0..n).collect();
    // Big faces first: they make the better charts.
    let area: Vec<f32> = (0..n).map(|f| mesh.face_area_vector(f).length()).collect();
    seeds.sort_by(|a, b| area[*b].total_cmp(&area[*a]));
    let mut charts: Vec<Vec<usize>> = Vec::new();
    for s in seeds {
        if chart[s] != usize::MAX {
            continue;
        }
        let id = charts.len();
        chart[s] = id;
        let mut list = vec![s];
        let mut i = 0;
        while i < list.len() {
            for (a, b) in ring_edges(mesh.face(list[i])) {
                for g in topo.faces_of(edge_key(a, b)) {
                    let g = *g as usize;
                    if chart[g] == usize::MAX && normals[g].dot(normals[s]) >= cos {
                        chart[g] = id;
                        list.push(g);
                    }
                }
            }
            i += 1;
        }
        charts.push(list);
    }

    let mut uvs = vec![Vec2::ZERO; mesh.corner_count()];
    let mut sizes: Vec<Vec2> = Vec::with_capacity(charts.len());
    for list in &charts {
        let (right, up) = frame(normals[list[0]]);
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for f in list {
            for c in mesh.range(*f) {
                let p = mesh.positions()[mesh.corners()[c] as usize];
                let u = Vec2::new(p.dot(right), p.dot(up));
                uvs[c] = u;
                lo = lo.min(u);
                hi = hi.max(u);
            }
        }
        for f in list {
            for c in mesh.range(*f) {
                uvs[c] -= lo;
            }
        }
        sizes.push(hi - lo);
    }

    // Shelves: tallest charts first, in rows as wide as a square that would hold them all.
    let mut order: Vec<usize> = (0..charts.len()).collect();
    order.sort_by(|a, b| sizes[*b].y.total_cmp(&sizes[*a].y));
    let total: f32 = sizes.iter().map(|s| s.x * s.y).sum();
    let side = total.sqrt().max(1e-9);
    let gap = side * margin.clamp(0.0, 0.2);
    let widest = sizes.iter().map(|s| s.x).fold(0.0, f32::max);
    let width = (side * 1.12).max(widest) + gap;
    let (mut at, mut row) = (Vec2::ZERO, 0.0f32);
    let mut far = Vec2::ZERO;
    for c in order {
        if at.x > 0.0 && at.x + sizes[c].x > width {
            at = Vec2::new(0.0, at.y + row + gap);
            row = 0.0;
        }
        for f in &charts[c] {
            for k in mesh.range(*f) {
                uvs[k] += at;
            }
        }
        far = far.max(at + sizes[c]);
        at.x += sizes[c].x + gap;
        row = row.max(sizes[c].y);
    }
    let span = far.max_element().max(1e-9);
    replace(mesh, uvs.iter().map(|u| *u / span).collect());
}
