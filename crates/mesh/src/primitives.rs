// SPDX-License-Identifier: MIT OR Apache-2.0
//! The shapes a model starts from, all centred on the origin with Z up and with texture
//! coordinates.

use crate::mesh::Mesh;
use glam::{Vec2, Vec3};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

fn size(v: f32) -> f32 {
    if v.is_finite() {
        v.abs().clamp(1e-6, 1e6)
    } else {
        1.0
    }
}

/// A square on the ground.
pub fn plane(side: f32) -> Mesh {
    grid(side, side, 1, 1)
}

/// A rectangle on the ground cut into `nx` by `ny` squares.
pub fn grid(width: f32, depth: f32, nx: u32, ny: u32) -> Mesh {
    let (w, d) = (size(width), size(depth));
    let (nx, ny) = (nx.clamp(1, 1000), ny.clamp(1, 1000));
    let mut m = Mesh::new();
    let uv = |x: u32, y: u32| Vec2::new(x as f32 / nx as f32, y as f32 / ny as f32);
    for y in 0..=ny {
        for x in 0..=nx {
            let t = uv(x, y);
            m.push_vertex(Vec3::new((t.x - 0.5) * w, (t.y - 0.5) * d, 0.0));
        }
    }
    for y in 0..ny {
        for x in 0..nx {
            let a = y * (nx + 1) + x;
            m.push_face(
                &[a, a + 1, a + nx + 2, a + nx + 1],
                &[uv(x, y), uv(x + 1, y), uv(x + 1, y + 1), uv(x, y + 1)],
                0,
                false,
            );
        }
    }
    m
}

/// A cube.
pub fn cube(side: f32) -> Mesh {
    let h = size(side) * 0.5;
    let mut m = Mesh::new();
    for i in 0..8u32 {
        let s = |bit: u32| if i & bit != 0 { h } else { -h };
        m.push_vertex(Vec3::new(s(1), s(2), s(4)));
    }
    let faces = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    // The six sides laid out as a cross, so that textures do not overlap.
    let at = [
        (1.0, 0.0),
        (1.0, 2.0),
        (1.0, 1.0),
        (3.0, 1.0),
        (0.0, 1.0),
        (2.0, 1.0),
    ];
    for (f, (x, y)) in faces.iter().zip(at) {
        let uv = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
            .map(|(u, v)| Vec2::new((x + u) / 4.0, (y + v) / 3.0));
        m.push_face(f, &uv, 0, false);
    }
    m
}

/// A flat disc: one face with `segments` sides.
pub fn circle(radius: f32, segments: u32) -> Mesh {
    let (r, n) = (size(radius), segments.clamp(3, 1024));
    let mut m = Mesh::new();
    let (mut ring, mut uv) = (Vec::new(), Vec::new());
    for i in 0..n {
        let d = Vec2::from_angle(TAU * i as f32 / n as f32);
        ring.push(m.push_vertex((d * r).extend(0.0)));
        uv.push(d * 0.5 + Vec2::splat(0.5));
    }
    m.push_face(&ring, &uv, 0, false);
    m
}

/// A cylinder standing on its axis.
pub fn cylinder(radius: f32, height: f32, segments: u32) -> Mesh {
    cone(radius, radius, height, segments)
}

/// A cone cut at the top; with a `top` radius of zero it ends in a point.
pub fn cone(bottom: f32, top: f32, height: f32, segments: u32) -> Mesh {
    let (r, h) = (size(bottom), size(height) * 0.5);
    let n = segments.clamp(3, 1024);
    let top = if top.is_finite() {
        top.abs().min(1e6)
    } else {
        0.0
    };
    let pointed = top < 1e-6;
    let mut m = Mesh::new();
    let dir = |i: u32| Vec2::from_angle(TAU * i as f32 / n as f32);
    for i in 0..n {
        m.push_vertex((dir(i) * r).extend(-h));
    }
    if pointed {
        m.push_vertex(Vec3::new(0.0, 0.0, h));
    } else {
        for i in 0..n {
            m.push_vertex((dir(i) * top).extend(h));
        }
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let (u, w) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        if pointed {
            m.push_face(
                &[i, j, n],
                &[
                    Vec2::new(u, 0.5),
                    Vec2::new(w, 0.5),
                    Vec2::new((u + w) * 0.5, 1.0),
                ],
                0,
                true,
            );
        } else {
            m.push_face(
                &[i, j, n + j, n + i],
                &[
                    Vec2::new(u, 0.5),
                    Vec2::new(w, 0.5),
                    Vec2::new(w, 1.0),
                    Vec2::new(u, 1.0),
                ],
                0,
                true,
            );
        }
    }
    let disc = |x: f32, d: Vec2| d * 0.24 + Vec2::new(x, 0.25);
    let base: Vec<u32> = (0..n).rev().collect();
    let uv: Vec<Vec2> = base.iter().map(|i| disc(0.25, dir(*i))).collect();
    m.push_face(&base, &uv, 0, false);
    if !pointed {
        let lid: Vec<u32> = (0..n).map(|i| n + i).collect();
        let uv: Vec<Vec2> = (0..n).map(|i| disc(0.75, dir(i))).collect();
        m.push_face(&lid, &uv, 0, false);
    }
    m
}

/// A ball made of `segments` meridians and `rings` parallels.
pub fn uv_sphere(radius: f32, segments: u32, rings: u32) -> Mesh {
    let r = size(radius);
    let (n, k) = (segments.clamp(3, 512), rings.clamp(2, 512));
    let mut m = Mesh::new();
    let bottom = m.push_vertex(Vec3::new(0.0, 0.0, -r));
    for j in 1..k {
        let (s, c) = (PI * j as f32 / k as f32).sin_cos();
        for i in 0..n {
            let d = Vec2::from_angle(TAU * i as f32 / n as f32);
            m.push_vertex(Vec3::new(d.x * s, d.y * s, -c) * r);
        }
    }
    let top = m.push_vertex(Vec3::new(0.0, 0.0, r));
    let at = |j: u32, i: u32| 1 + (j - 1) * n + i % n;
    let uv = |j: u32, i: f32| Vec2::new(i / n as f32, j as f32 / k as f32);
    for i in 0..n {
        let x = i as f32;
        m.push_face(
            &[bottom, at(1, i + 1), at(1, i)],
            &[uv(0, x + 0.5), uv(1, x + 1.0), uv(1, x)],
            0,
            true,
        );
        for j in 1..k - 1 {
            m.push_face(
                &[at(j, i), at(j, i + 1), at(j + 1, i + 1), at(j + 1, i)],
                &[uv(j, x), uv(j, x + 1.0), uv(j + 1, x + 1.0), uv(j + 1, x)],
                0,
                true,
            );
        }
        m.push_face(
            &[at(k - 1, i), at(k - 1, i + 1), top],
            &[uv(k - 1, x), uv(k - 1, x + 1.0), uv(k, x + 0.5)],
            0,
            true,
        );
    }
    m
}

/// A ball of even triangles: an icosahedron cut `subdivisions` times (at most 7).
pub fn ico_sphere(radius: f32, subdivisions: u32) -> Mesh {
    let r = size(radius);
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let mut points: Vec<Vec3> = [
        (-1.0, t, 0.0),
        (1.0, t, 0.0),
        (-1.0, -t, 0.0),
        (1.0, -t, 0.0),
        (0.0, -1.0, t),
        (0.0, 1.0, t),
        (0.0, -1.0, -t),
        (0.0, 1.0, -t),
        (t, 0.0, -1.0),
        (t, 0.0, 1.0),
        (-t, 0.0, -1.0),
        (-t, 0.0, 1.0),
    ]
    .iter()
    .map(|(x, y, z)| Vec3::new(*x, *y, *z).normalize())
    .collect();
    let mut faces: Vec<[u32; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..subdivisions.min(7) {
        let mut mids: HashMap<(u32, u32), u32> = HashMap::new();
        let mut next = Vec::with_capacity(faces.len() * 4);
        for [a, b, c] in faces {
            let [ab, bc, ca] = [(a, b), (b, c), (c, a)].map(|(p, q)| {
                *mids.entry((p.min(q), p.max(q))).or_insert_with(|| {
                    points.push((points[p as usize] + points[q as usize]).normalize());
                    points.len() as u32 - 1
                })
            });
            next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        faces = next;
    }
    let mut m = Mesh::new();
    for p in &points {
        m.push_vertex(*p * r);
    }
    for f in &faces {
        m.push_face(f, &[], 0, true);
    }
    crate::uv::unwrap_sphere(&mut m);
    m
}

/// A ring: `major` is the distance from the middle to the tube, `minor` the tube's radius.
pub fn torus(major: f32, minor: f32, around: u32, tube: u32) -> Mesh {
    let (a, b) = (size(major), size(minor));
    let (n, k) = (around.clamp(3, 512), tube.clamp(3, 256));
    let mut m = Mesh::new();
    for i in 0..n {
        let d = Vec2::from_angle(TAU * i as f32 / n as f32);
        for j in 0..k {
            let t = Vec2::from_angle(TAU * j as f32 / k as f32);
            m.push_vertex((d * (a + b * t.x)).extend(b * t.y));
        }
    }
    let at = |i: u32, j: u32| (i % n) * k + j % k;
    let uv = |i: u32, j: u32| Vec2::new(i as f32 / n as f32, j as f32 / k as f32);
    for i in 0..n {
        for j in 0..k {
            m.push_face(
                &[at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)],
                &[uv(i, j), uv(i + 1, j), uv(i + 1, j + 1), uv(i, j + 1)],
                0,
                true,
            );
        }
    }
    m
}

/// Relieve's own test shape: a solid truncated by two planes, after the polyhedron of Dürer's
/// *Melencolia I* (1514): a rhombohedron with 72° corners, its two far corners cut off.
pub fn monolith(height: f32) -> Mesh {
    // A cube stretched along its diagonal until the acute angle of its faces is 72 degrees,
    // standing on that diagonal, and cut where the sphere through the other six corners passes.
    let k = size(height);
    let c = (72f32).to_radians().cos();
    // Edges e_i with e_i·e_i = 1 and e_i·e_j = c, spread around Z.
    let up = ((1.0 + 2.0 * c) / 3.0).sqrt();
    let side = (1.0 - up * up).sqrt();
    let e: Vec<Vec3> = (0..3)
        .map(|i| (Vec2::from_angle(TAU * i as f32 / 3.0) * side).extend(up))
        .collect();
    let mid = (e[0] + e[1] + e[2]) * 0.5;
    let radius2 = (e[0] - mid).length_squared();
    // The cut point along each edge that leaves the lowest corner.
    let corner = -mid;
    let t = {
        // |corner + t e| = radius
        let (b, cc) = (corner.dot(e[0]), corner.length_squared() - radius2);
        let d = (b * b - cc).max(0.0).sqrt();
        (-b - d).clamp(0.05, 0.95)
    };
    let mut m = Mesh::new();
    let low: Vec<u32> = (0..3).map(|i| m.push_vertex(corner + e[i] * t)).collect();
    let near: Vec<u32> = (0..3).map(|i| m.push_vertex(e[i] - mid)).collect();
    let far: Vec<u32> = (0..3)
        .map(|i| m.push_vertex(e[i] + e[(i + 1) % 3] - mid))
        .collect();
    let high: Vec<u32> = (0..3)
        .map(|i| m.push_vertex(-corner - e[(i + 2) % 3] * t))
        .collect();
    m.push_face(&[low[2], low[1], low[0]], &[], 0, false);
    m.push_face(&high.clone(), &[], 0, false);
    for i in 0..3 {
        let j = (i + 1) % 3;
        m.push_face(&[low[i], low[j], near[j], far[i], near[i]], &[], 0, false);
        // The face opposite: far[i], near[j], far[j] and the cut at the top.
        m.push_face(&[near[j], far[j], high[j], high[i], far[i]], &[], 0, false);
    }
    let (a, b) = m.bounds().unwrap_or((Vec3::ZERO, Vec3::ONE));
    let scale = k / (b.z - a.z).max(1e-6);
    m.map_positions(|_, p| p * scale);
    crate::edit::orient_outwards(&mut m);
    crate::uv::unwrap_box(&mut m, 1.0 / k);
    m
}
