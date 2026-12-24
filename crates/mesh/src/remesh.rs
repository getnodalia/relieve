// SPDX-License-Identifier: MIT OR Apache-2.0
//! Another mesh for the same shape: even quads of one size, in one skin.
//!
//! The mesh is crossed by straight lines along X, Y and Z, one through each point of a grid. Where
//! they go in and out tells which points of the grid are inside, and exactly where the surface is
//! between two of them. Each cell with a surface through it gets a vertex per sheet, in the middle
//! of where its edges are crossed, and each crossed edge a quad between the cells around it.

use crate::mesh::{Mesh, MeshError};
use glam::Vec3;
use std::collections::HashMap;

/// Most cells along the longest side.
pub const MAX_REMESH: u32 = 512;

/// Where a line crosses the surface: how far along, which way the surface faces, and which face.
#[derive(Clone, Copy, Debug)]
struct Hit {
    at: f32,
    face: u32,
    out: bool,
}

/// Every line along one axis. Lines are numbered as `v * across + u`.
struct Lines {
    across: usize,
    /// Where the hits of each line start, and the hits, in order.
    starts: Vec<u32>,
    hits: Vec<Hit>,
}

impl Lines {
    fn of(&self, u: usize, v: usize) -> &[Hit] {
        let i = v * self.across + u;
        match (self.starts.get(i), self.starts.get(i + 1)) {
            (Some(a), Some(b)) => &self.hits[*a as usize..*b as usize],
            _ => &[],
        }
    }
}

/// The two other axes of each, so that the three go round.
fn others(axis: usize) -> (usize, usize) {
    ((axis + 1) % 3, (axis + 2) % 3)
}

/// Remakes a closed mesh with cells of its longest side over `detail`. The result has no texture
/// map; each quad takes the material of the face it came from.
pub fn remesh(mesh: &Mesh, detail: u32) -> Result<Mesh, MeshError> {
    if !(2..=MAX_REMESH).contains(&detail) {
        return Err(MeshError::Parameter("the detail goes from 2 to 512"));
    }
    let empty = MeshError::Selection("it encloses no space to make a new mesh of");
    let (lo, hi) = mesh.bounds().ok_or(empty.clone())?;
    let long = (hi - lo).max_element();
    let cell = long / detail as f32;
    if !(cell.is_finite() && cell > 0.0) || lo.abs().max(hi.abs()).max_element() / cell > 4e6 {
        return Err(empty);
    }
    // Off by a bit no mesh is likely to have been made with, so that lines miss its edges, and
    // with a cell to spare all around.
    let first = lo - Vec3::new(1.372_41, 1.418_93, 1.331_57) * cell;
    let size = ((hi - first) / cell).ceil().as_ivec3() + 2;
    let size = size.to_array().map(|v| v.max(2) as usize);
    let lines = [0, 1, 2].map(|axis| cross(mesh, first, cell, size, axis));
    let inside = Inside::new(&lines, size);
    let mut b = Builder {
        size,
        first,
        cell,
        lines: &lines,
        inside: &inside,
        points: HashMap::new(),
        sums: Vec::new(),
    };
    let out = b.build(mesh)?;
    if out.face_count() == 0 {
        return Err(empty);
    }
    Ok(out)
}

/// Where the lines along an axis meet the mesh.
fn cross(mesh: &Mesh, first: Vec3, cell: f32, size: [usize; 3], axis: usize) -> Lines {
    let (iu, iv) = others(axis);
    let across = size[iu];
    // In cells, and in doubles: whether a line is in one triangle or its neighbour must never be
    // answered twice or not at all.
    let flat = |v: u32| {
        let p = (mesh.positions()[v as usize] - first) / cell;
        [f64::from(p[iu]), f64::from(p[iv]), f64::from(p[axis])]
    };
    let mut found: Vec<(u32, Hit)> = Vec::new();
    for f in 0..mesh.face_count() {
        let face = mesh.face(f);
        mesh.triangles_of(f, |t| {
            let p = t.map(|i| flat(face[i]));
            let side = |a: usize, b: usize, q: [f64; 2]| {
                // Always from the same end, so that both triangles on an edge agree.
                let swap = (p[a][0], p[a][1]) > (p[b][0], p[b][1]);
                let (s, e) = if swap { (p[b], p[a]) } else { (p[a], p[b]) };
                let d = (e[0] - s[0]) * (q[1] - s[1]) - (e[1] - s[1]) * (q[0] - s[0]);
                // On the line itself counts as one side of it.
                (
                    if swap { -d } else { d },
                    if swap { d < 0.0 } else { d >= 0.0 },
                )
            };
            let whole = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1])
                - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
            if whole == 0.0 {
                return;
            }
            let range = |i: usize, n: usize| {
                let lo = p.iter().map(|q| q[i]).fold(f64::MAX, f64::min);
                let hi = p.iter().map(|q| q[i]).fold(f64::MIN, f64::max);
                (lo.ceil().max(0.0) as usize)..((hi.floor() + 1.0).max(0.0) as usize).min(n)
            };
            for v in range(1, size[iv]) {
                for u in range(0, across) {
                    let q = [u as f64, v as f64];
                    let (a, b, c) = (side(1, 2, q), side(2, 0, q), side(0, 1, q));
                    if a.1 != b.1 || b.1 != c.1 {
                        continue;
                    }
                    let at = (a.0 * p[0][2] + b.0 * p[1][2] + c.0 * p[2][2]) / (a.0 + b.0 + c.0);
                    if !at.is_finite() {
                        continue;
                    }
                    let hit = Hit {
                        at: at as f32,
                        face: f as u32,
                        out: whole > 0.0,
                    };
                    found.push(((v * across + u) as u32, hit));
                }
            }
        });
    }
    let mut starts = vec![0u32; across * size[iv] + 1];
    for (i, _) in &found {
        starts[*i as usize + 1] += 1;
    }
    for i in 1..starts.len() {
        starts[i] += starts[i - 1];
    }
    found.sort_unstable_by(|a, b| {
        (a.0, a.1.at)
            .partial_cmp(&(b.0, b.1.at))
            .unwrap_or(a.0.cmp(&b.0))
    });
    Lines {
        across,
        starts,
        hits: found.into_iter().map(|h| h.1).collect(),
    }
}

/// Which points of the grid are inside: those that at least two of the three lines through them
/// say are, so that a hole in the mesh does not leave a trail behind it.
struct Inside {
    size: [usize; 3],
    votes: Vec<u8>,
}

impl Inside {
    fn new(lines: &[Lines; 3], size: [usize; 3]) -> Inside {
        let mut votes = vec![0u8; size[0] * size[1] * size[2]];
        let stride = [1, size[0], size[0] * size[1]];
        for axis in 0..3 {
            let (iu, iv) = others(axis);
            for v in 0..size[iv] {
                for u in 0..size[iu] {
                    let hits = lines[axis].of(u, v);
                    let base = u * stride[iu] + v * stride[iv];
                    // Several skins over each other are one: inside any of them is inside.
                    let mut deep = 0i32;
                    let mut from = 0usize;
                    for h in hits {
                        let to = (h.at.max(0.0).ceil() as usize).min(size[axis]);
                        if deep != 0 {
                            for w in from..to {
                                votes[base + w * stride[axis]] += 1;
                            }
                        }
                        from = to.max(from);
                        deep += if h.out { 1 } else { -1 };
                    }
                }
            }
        }
        Inside { size, votes }
    }

    fn at(&self, p: [usize; 3]) -> bool {
        self.votes[p[0] + self.size[0] * (p[1] + self.size[1] * p[2])] >= 2
    }
}

/// The twelve edges of a cell, as their first corner and their axis; corners are numbered by the
/// bits of X, Y and Z.
const EDGES: [(usize, usize); 12] = [
    (0, 0),
    (2, 0),
    (4, 0),
    (6, 0),
    (0, 1),
    (1, 1),
    (4, 1),
    (5, 1),
    (0, 2),
    (1, 2),
    (2, 2),
    (3, 2),
];

struct Builder<'a> {
    size: [usize; 3],
    first: Vec3,
    cell: f32,
    lines: &'a [Lines; 3],
    inside: &'a Inside,
    /// The vertices of each cell, by the pair of corners' groups they are between.
    points: HashMap<usize, Vec<(u8, u8, u32)>>,
    sums: Vec<(Vec3, f32)>,
}

impl Builder<'_> {
    /// Where the surface is on the edge from `p` along `axis`, in cells, and the face there.
    fn crossing(&self, p: [usize; 3], axis: usize) -> (Vec3, u32) {
        let (iu, iv) = others(axis);
        let lo = p[axis] as f32;
        let hits = self.lines[axis].of(p[iu], p[iv]);
        // Two lines outvoted this one if it has nothing here.
        let hit = hits.iter().find(|h| h.at >= lo && h.at <= lo + 1.0);
        let mut at = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        at[axis] = hit.map_or(lo + 0.5, |h| h.at);
        let near = || {
            let far = |h: &&Hit| (h.at - lo).abs();
            hits.iter().min_by(|a, b| far(a).total_cmp(&far(b)))
        };
        (at, hit.or_else(near).map_or(0, |h| h.face))
    }

    /// Which corners of the cell at `p` hang together, in or out alike, as a group for each.
    fn groups(&self, p: [usize; 3]) -> ([bool; 8], [u8; 8]) {
        let at = |c: usize| [p[0] + (c & 1), p[1] + (c >> 1 & 1), p[2] + (c >> 2)];
        let inn = std::array::from_fn(|c| self.inside.at(at(c)));
        let mut group: [u8; 8] = std::array::from_fn(|c| c as u8);
        // Three rounds reach across the cell.
        for _ in 0..3 {
            for (a, axis) in EDGES {
                let b = a | 1 << axis;
                if inn[a] == inn[b] {
                    let low = group[a].min(group[b]);
                    (group[a], group[b]) = (low, low);
                }
            }
        }
        // Whatever the order, all of a group end with its lowest.
        for _ in 0..4 {
            for c in 0..8 {
                group[c] = group[group[c] as usize];
            }
        }
        (inn, group)
    }

    /// The vertex of the cell at `p` on the sheet that crosses its edge from corner `a` along
    /// `axis`. The first time a cell is asked for, all of its vertices are made.
    fn vertex(&mut self, p: [usize; 3], a: usize, axis: usize) -> u32 {
        let id = p[0] + self.size[0] * (p[1] + self.size[1] * p[2]);
        let (inn, group) = self.groups(p);
        let key = |a: usize, axis: usize| {
            let b = a | 1 << axis;
            let (i, o) = if inn[a] { (a, b) } else { (b, a) };
            (group[i], group[o])
        };
        if !self.points.contains_key(&id) {
            let mut list: Vec<(u8, u8, u32)> = Vec::new();
            for (c, along) in EDGES {
                if inn[c] == inn[c | 1 << along] {
                    continue;
                }
                let from = [p[0] + (c & 1), p[1] + (c >> 1 & 1), p[2] + (c >> 2)];
                let at = self.crossing(from, along).0;
                let (i, o) = key(c, along);
                let n = match list.iter().find(|l| (l.0, l.1) == (i, o)) {
                    Some(l) => l.2,
                    None => {
                        let n = self.sums.len() as u32;
                        self.sums.push((Vec3::ZERO, 0.0));
                        list.push((i, o, n));
                        n
                    }
                };
                if let Some(s) = self.sums.get_mut(n as usize) {
                    s.0 += at;
                    s.1 += 1.0;
                }
            }
            self.points.insert(id, list);
        }
        let want = key(a, axis);
        let list = self.points.get(&id).map_or(&[][..], |l| l);
        let found = list.iter().find(|l| (l.0, l.1) == want);
        found.map_or(0, |l| l.2)
    }

    fn build(&mut self, mesh: &Mesh) -> Result<Mesh, MeshError> {
        let s = self.size;
        let (mut corners, mut materials) = (Vec::new(), Vec::new());
        // The outermost points are never inside, so every crossed edge has four cells around it.
        for z in 1..s[2] - 1 {
            for y in 1..s[1] - 1 {
                for x in 1..s[0] - 1 {
                    let p = [x, y, z];
                    let here = self.inside.at(p);
                    for axis in 0..3 {
                        let mut q = p;
                        q[axis] += 1;
                        if here == self.inside.at(q) {
                            continue;
                        }
                        let (iu, iv) = others(axis);
                        // Around the edge the way that faces out when it leaves the inside.
                        let round = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(u, v)| {
                            let mut c = p;
                            c[iu] -= 1 - u;
                            c[iv] -= 1 - v;
                            // The edge as a corner of that cell.
                            let corner = (1 - u) << iu | (1 - v) << iv;
                            self.vertex(c, corner, axis)
                        });
                        let quad = if here {
                            round
                        } else {
                            [round[3], round[2], round[1], round[0]]
                        };
                        corners.extend(quad);
                        materials.push(mesh.material(self.crossing(p, axis).1 as usize));
                    }
                }
            }
        }
        let positions = self
            .sums
            .iter()
            .map(|(p, n)| self.first + *p / n.max(1.0) * self.cell)
            .collect();
        let faces = materials.len();
        let starts = (0..=faces as u32).map(|f| f * 4).collect();
        Mesh::from_parts(
            positions,
            starts,
            corners,
            Vec::new(),
            Vec::new(),
            materials,
            vec![true; faces],
        )
    }
}
