// SPDX-License-Identifier: MIT OR Apache-2.0
//! Operations that move vertices and leave the faces as they are.

use crate::mesh::Mesh;
use crate::topology::Topology;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// An axis of space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Right.
    X,
    /// Back.
    Y,
    /// Up.
    #[default]
    Z,
}

impl Axis {
    /// Its place in a vector.
    pub fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }

    /// The unit vector along it.
    pub fn unit(self) -> Vec3 {
        [Vec3::X, Vec3::Y, Vec3::Z][self.index()]
    }
}

/// How [`simple_deform`] bends a mesh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeformKind {
    /// Turns each slice more the further along the axis it is.
    #[default]
    Twist,
    /// Curls the axis into an arc.
    Bend,
    /// Widens one end and narrows the other.
    Taper,
}

/// Moves every vertex along its normal by smooth noise between -1 and 1 times `strength`.
/// `size` is how wide the bumps are.
pub fn displace(mesh: &Mesh, strength: f32, size: f32, detail: u32, seed: u32) -> Mesh {
    let normals = mesh.vertex_normals();
    let scale = 1.0 / size.abs().max(1e-4);
    let mut out = mesh.clone();
    out.map_positions(|i, p| {
        let n = normals.get(i).copied().unwrap_or(Vec3::Z);
        p + n * strength * fractal(p * scale, detail.clamp(1, 10), seed)
    });
    out
}

/// Layers of noise, each half as wide and half as strong as the one before.
fn fractal(p: Vec3, layers: u32, seed: u32) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
    let mut q = p;
    for i in 0..layers {
        sum += weight * noise(q, seed.wrapping_add(i));
        total += weight;
        weight *= 0.5;
        q *= 2.0;
    }
    sum / total
}

/// Gradient noise over the whole-number lattice.
fn noise(p: Vec3, seed: u32) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let c = cell.as_ivec3();
    let ease = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let at = |x: i32, y: i32, z: i32| {
        let d = IVec3::new(x, y, z);
        let h = hash(c.wrapping_add(d), seed);
        // One of the twelve directions to the middles of a cube's edges.
        let (a, b) = (
            if h & 1 == 0 { 1.0 } else { -1.0 },
            if h & 2 == 0 { 1.0 } else { -1.0 },
        );
        let g = match (h >> 2) % 3 {
            0 => Vec3::new(a, b, 0.0),
            1 => Vec3::new(a, 0.0, b),
            _ => Vec3::new(0.0, a, b),
        };
        g.dot(t - d.as_vec3())
    };
    let mix = |a: f32, b: f32, k: f32| a + (b - a) * k;
    let row = |y: i32, z: i32| mix(at(0, y, z), at(1, y, z), ease.x);
    let sheet = |z: i32| mix(row(0, z), row(1, z), ease.y);
    mix(sheet(0), sheet(1), ease.z).clamp(-1.0, 1.0)
}

fn hash(c: IVec3, seed: u32) -> u32 {
    let mut h = seed.wrapping_mul(0x9e37_79b9) ^ 0x51ed_270b;
    for v in [c.x, c.y, c.z] {
        h = (h ^ v as u32).wrapping_mul(0x85eb_ca6b);
        h ^= h >> 13;
        h = h.wrapping_mul(0xc2b2_ae35);
        h ^= h >> 16;
    }
    h
}

/// Twists, bends or tapers the mesh along `axis`. `amount` is the whole angle in radians for
/// twist and bend, and the change of size from one end to the other for taper.
pub fn simple_deform(mesh: &Mesh, kind: DeformKind, axis: Axis, amount: f32) -> Mesh {
    let mut out = mesh.clone();
    let Some((lo, hi)) = mesh.bounds() else {
        return out;
    };
    let k = axis.index();
    let (u, v) = ((k + 1) % 3, (k + 2) % 3);
    let span = hi[k] - lo[k];
    if span < 1e-9 || !amount.is_finite() {
        return out;
    }
    let mid = (hi[k] + lo[k]) * 0.5;
    out.map_positions(|_, p| {
        // From -0.5 at one end to 0.5 at the other.
        let t = (p[k] - mid) / span;
        let mut q = p;
        match kind {
            DeformKind::Twist => {
                let (s, c) = (amount * t).sin_cos();
                q[u] = p[u] * c - p[v] * s;
                q[v] = p[u] * s + p[v] * c;
            }
            DeformKind::Taper => {
                let s = 1.0 + amount * t;
                q[u] = p[u] * s;
                q[v] = p[v] * s;
            }
            DeformKind::Bend if amount.abs() > 1e-5 => {
                // The axis becomes an arc of the same length.
                let r = span / amount;
                let (s, c) = (amount * t).sin_cos();
                q[k] = mid + (r - p[u]) * s;
                q[u] = r - (r - p[u]) * c;
            }
            DeformKind::Bend => {}
        }
        q
    });
    out
}

/// Moves vertices towards the middle of their neighbours, `factor` of the way each time. Border
/// vertices only look along the border. `only` limits which move.
pub fn smooth_vertices(mesh: &Mesh, factor: f32, times: u32, only: Option<&BTreeSet<u32>>) -> Mesh {
    let topo = Topology::new(mesh);
    let mut on_border = vec![false; mesh.vertex_count()];
    for e in topo.edges.iter().filter(|e| e.faces.len() == 1) {
        on_border[e.key.0 as usize] = true;
        on_border[e.key.1 as usize] = true;
    }
    let mut out = mesh.clone();
    let factor = if factor.is_finite() {
        factor.clamp(-2.0, 2.0)
    } else {
        0.0
    };
    for _ in 0..times.min(200) {
        let mut sums = vec![(Vec3::ZERO, 0u32); mesh.vertex_count()];
        for e in &topo.edges {
            for (v, w) in [e.key, (e.key.1, e.key.0)] {
                if on_border[v as usize] && e.faces.len() != 1 {
                    continue;
                }
                let s = &mut sums[v as usize];
                s.0 += out.positions[w as usize];
                s.1 += 1;
            }
        }
        out.map_positions(|i, p| {
            let (sum, n) = sums[i];
            if n == 0 || only.is_some_and(|o| !o.contains(&(i as u32))) {
                p
            } else {
                p.lerp(sum / n as f32, factor)
            }
        });
    }
    out
}
