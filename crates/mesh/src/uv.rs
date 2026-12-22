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
    let mut placed = Vec::with_capacity(charts.len());
    for list in &charts {
        let (right, up) = frame(normals[list[0]]);
        let corners: Vec<usize> = list.iter().flat_map(|f| mesh.range(*f)).collect();
        for c in &corners {
            let p = mesh.positions()[mesh.corners()[*c] as usize];
            uvs[*c] = Vec2::new(p.dot(right), p.dot(up));
        }
        placed.push(Chart::new(corners, &mut uvs));
    }
    pack(&mut uvs, &placed, margin);
    replace(mesh, uvs);
}

/// A piece of a map: the corners in it, from the origin up to `size`.
pub(crate) struct Chart {
    corners: Vec<usize>,
    size: Vec2,
}

impl Chart {
    /// Moves the corners to the origin.
    pub(crate) fn new(corners: Vec<usize>, uvs: &mut [Vec2]) -> Chart {
        let (lo, hi) = corners
            .iter()
            .map(|c| uvs[*c])
            .fold((Vec2::MAX, Vec2::MIN), |(l, h), u| (l.min(u), h.max(u)));
        for c in &corners {
            uvs[*c] -= lo;
        }
        let size = (hi - lo).max(Vec2::ZERO);
        Chart { corners, size }
    }

    /// Turns the corners so that they take the least room, longer than tall, and moves them to
    /// the origin.
    pub(crate) fn upright(corners: Vec<usize>, uvs: &mut [Vec2]) -> Chart {
        let hull = hull(corners.iter().map(|c| uvs[*c]).collect());
        let mut best = (f32::MAX, Vec2::X);
        for i in 0..hull.len() {
            let Some(along) = (hull[(i + 1) % hull.len()] - hull[i]).try_normalize() else {
                continue;
            };
            let (lo, hi) = hull
                .iter()
                .map(|p| Vec2::new(p.dot(along), p.dot(along.perp())))
                .fold((Vec2::MAX, Vec2::MIN), |(l, h), u| (l.min(u), h.max(u)));
            let size = hi - lo;
            // A hair of difference must not decide which way a chart lies.
            if size.x * size.y < best.0 * 0.9999 {
                let along = if size.x >= size.y {
                    along
                } else {
                    along.perp()
                };
                best = (size.x * size.y, along);
            }
        }
        let along = best.1;
        for c in &corners {
            let p = uvs[*c];
            uvs[*c] = Vec2::new(p.dot(along), p.dot(along.perp()));
        }
        Chart::new(corners, uvs)
    }
}

/// The corners of the smallest convex shape around some points, counter-clockwise.
fn hull(mut points: Vec<Vec2>) -> Vec<Vec2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup();
    let mut out: Vec<Vec2> = Vec::new();
    let mut half = |points: &mut dyn Iterator<Item = &Vec2>| {
        let from = out.len();
        for p in points {
            while out.len() >= from + 2 {
                let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
                if (b - a).perp_dot(*p - a) > 0.0 {
                    break;
                }
                out.pop();
            }
            out.push(*p);
        }
        out.pop();
    };
    half(&mut points.iter());
    half(&mut points.iter().rev());
    out
}

/// Puts charts side by side in the picture, `margin` apart, all at the same scale.
pub(crate) fn pack(uvs: &mut [Vec2], charts: &[Chart], margin: f32) {
    // Shelves: tallest charts first. The width that leaves the smallest square wins.
    let mut order: Vec<&Chart> = charts.iter().collect();
    order.sort_by(|a, b| b.size.y.total_cmp(&a.size.y));
    let total: f32 = charts.iter().map(|c| c.size.x * c.size.y).sum();
    let side = total.sqrt().max(1e-9);
    let gap = side * margin.clamp(0.0, 0.2);
    let widest = charts.iter().map(|c| c.size.x).fold(0.0, f32::max);
    let lay = |width: f32| {
        let (mut at, mut row, mut far) = (Vec2::ZERO, 0.0f32, Vec2::ZERO);
        let mut places = Vec::with_capacity(order.len());
        for c in &order {
            if at.x > 0.0 && at.x + c.size.x > width {
                at = Vec2::new(0.0, at.y + row + gap);
                row = 0.0;
            }
            places.push(at);
            far = far.max(at + c.size);
            at.x += c.size.x + gap;
            row = row.max(c.size.y);
        }
        (far.max_element().max(1e-9), places)
    };
    let mut best = lay(widest);
    for i in 0..=24 {
        let next = lay((side * (0.9 + i as f32 * 0.04)).max(widest));
        if next.0 < best.0 {
            best = next;
        }
    }
    let (span, places) = best;
    for (c, at) in order.iter().zip(places) {
        for k in &c.corners {
            uvs[*k] = (uvs[*k] + at) / span;
        }
    }
}
