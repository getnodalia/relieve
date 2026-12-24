// SPDX-License-Identifier: MIT OR Apache-2.0
//! Edge loops, edge rings and the cut that runs along a ring.

use crate::mesh::{edge_key, EdgeKey, Mesh, MeshError};
use crate::topology::{ring_edges, Topology};
use glam::Vec2;
use std::collections::{BTreeSet, HashMap, HashSet};

/// The edges that carry on straight from `start` across vertices with four edges.
pub fn edge_loop(mesh: &Mesh, start: EdgeKey) -> BTreeSet<EdgeKey> {
    let topo = Topology::new(mesh);
    let mut out = BTreeSet::new();
    let Some(first) = topo.edge(start) else {
        return out;
    };
    let mut at: HashMap<u32, Vec<EdgeKey>> = HashMap::new();
    for e in &topo.edges {
        at.entry(e.key.0).or_default().push(e.key);
        at.entry(e.key.1).or_default().push(e.key);
    }
    out.insert(start);
    let border = first.faces.len() == 1;
    for mut v in [start.0, start.1] {
        let mut edge = start;
        while let Some(around) = at.get(&v) {
            let mine = topo.faces_of(edge);
            // On a border the loop follows the border; inside it takes the edge with no face
            // in common.
            let mut next = around.iter().filter(|e| {
                **e != edge
                    && if border {
                        topo.faces_of(**e).len() == 1
                    } else {
                        around.len() == 4 && !topo.faces_of(**e).iter().any(|f| mine.contains(f))
                    }
            });
            let (Some(to), None) = (next.next(), next.next()) else {
                break;
            };
            if !out.insert(*to) {
                break;
            }
            v = if to.0 == v { to.1 } else { to.0 };
            edge = *to;
        }
    }
    out
}

/// The ring of edges from `start` across four-sided faces, each as (left end, right end) so that
/// all ends on one side match.
fn ring(mesh: &Mesh, topo: &Topology, start: EdgeKey) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let Some(first) = topo.edge(start) else {
        return out;
    };
    out.push(start);
    let mut seen: HashSet<EdgeKey> = HashSet::from([start]);
    let mut crossed: HashSet<u32> = HashSet::new();
    for f in first.faces.iter().take(2) {
        let (mut side, mut face) = (start, *f);
        while crossed.insert(face) {
            let ring = mesh.face(face as usize);
            if ring.len() != 4 {
                break;
            }
            let Some(i) = ring.iter().position(|v| *v == side.0) else {
                break;
            };
            // [a, b, c, d] with side (a, b) faces (d, c), whichever way round it is read.
            let (across, beside) = if ring[(i + 1) % 4] == side.1 {
                (ring[(i + 2) % 4], ring[(i + 3) % 4])
            } else {
                (ring[(i + 2) % 4], ring[(i + 1) % 4])
            };
            side = (beside, across);
            let key = edge_key(side.0, side.1);
            if !seen.insert(key) {
                break;
            }
            out.push(side);
            match topo.faces_of(key) {
                [a, b] => face = if *a == face { *b } else { *a },
                _ => break,
            }
        }
    }
    out
}

/// The edges side by side with `start` across four-sided faces.
pub fn edge_ring(mesh: &Mesh, start: EdgeKey) -> BTreeSet<EdgeKey> {
    ring(mesh, &Topology::new(mesh), start)
        .into_iter()
        .map(|(a, b)| edge_key(a, b))
        .collect()
}

/// Cuts the ring of faces through `start` with `cuts` new loops. `slide` moves them from the
/// middle (0) towards one side (-1) or the other (1). Returns the mesh and the new edges.
pub fn loop_cut(
    mesh: &Mesh,
    start: EdgeKey,
    cuts: u32,
    slide: f32,
) -> Result<(Mesh, BTreeSet<EdgeKey>), MeshError> {
    if !slide.is_finite() {
        return Err(MeshError::Parameter("the slide must be a finite number"));
    }
    let cuts = cuts.clamp(1, 256) as usize;
    let slide = slide.clamp(-0.999, 0.999);
    let topo = Topology::new(mesh);
    let ring = ring(mesh, &topo, start);
    if ring.is_empty() {
        return Err(MeshError::Selection("select the edge the cut goes through"));
    }
    if mesh.vertex_count() + ring.len() * cuts > crate::MAX_VERTICES {
        return Err(MeshError::TooBig);
    }
    let step = 1.0 / (cuts + 1) as f32;
    let share: Vec<f32> = (1..=cuts).map(|i| i as f32 * step + slide * step).collect();
    let mut out = Mesh {
        positions: mesh.positions().to_vec(),
        ..Mesh::default()
    };
    // New vertices per cut edge, from its left end to its right end.
    let mut made: HashMap<EdgeKey, (u32, Vec<u32>)> = HashMap::new();
    for (a, b) in &ring {
        let (p, q) = (mesh.positions()[*a as usize], mesh.positions()[*b as usize]);
        let line = share
            .iter()
            .map(|t| out.push_vertex(p.lerp(q, *t)))
            .collect();
        made.insert(edge_key(*a, *b), (*a, line));
    }
    // The new vertices from `a` to `b`, with how far along each is.
    let along = |a: u32, b: u32| -> Vec<(u32, f32)> {
        match made.get(&edge_key(a, b)) {
            None => Vec::new(),
            Some((left, line)) => {
                let it = line.iter().copied().zip(share.iter().copied());
                if *left == a {
                    it.collect()
                } else {
                    it.rev().map(|(v, t)| (v, 1.0 - t)).collect()
                }
            }
        }
    };
    let mut fresh = BTreeSet::new();
    for f in 0..mesh.face_count() {
        let (face, uvs) = (mesh.face(f), mesh.face_uvs(f));
        let n = face.len();
        let (slot, smooth) = (mesh.material(f), mesh.is_smooth(f));
        let uv = |i: usize, j: usize, t: f32| -> Option<Vec2> {
            Some(uvs.get(i)?.lerp(*uvs.get(j)?, t))
        };
        let cut: Vec<bool> = (0..n)
            .map(|i| made.contains_key(&edge_key(face[i], face[(i + 1) % n])))
            .collect();
        let count = cut.iter().filter(|c| **c).count();
        if n == 4 && count == 2 && cut[0] == cut[2] {
            let i = usize::from(!cut[0]);
            let c = |k: usize| (i + k) % 4;
            // Sides (0, 1) and (3, 2) are cut; strips run between them.
            let mut near = vec![(face[c(0)], uv(c(0), c(0), 0.0))];
            let mut far = vec![(face[c(3)], uv(c(3), c(3), 0.0))];
            for (v, t) in along(face[c(0)], face[c(1)]) {
                near.push((v, uv(c(0), c(1), t)));
            }
            for (v, t) in along(face[c(3)], face[c(2)]) {
                far.push((v, uv(c(3), c(2), t)));
            }
            near.push((face[c(1)], uv(c(1), c(1), 0.0)));
            far.push((face[c(2)], uv(c(2), c(2), 0.0)));
            for k in 0..=cuts {
                let quad = [near[k], near[k + 1], far[k + 1], far[k]];
                let verts = quad.map(|q| q.0);
                let quv: Vec<Vec2> = quad.iter().filter_map(|q| q.1).collect();
                out.push_face(&verts, &quv, slot, smooth);
                if k > 0 {
                    fresh.insert(edge_key(near[k].0, far[k].0));
                }
            }
            continue;
        }
        if count == 0 {
            out.push_face(face, uvs, slot, smooth);
            continue;
        }
        let mut verts = Vec::with_capacity(n + cuts);
        let mut vuv: Vec<Vec2> = Vec::new();
        for (i, (a, b)) in ring_edges(face).enumerate() {
            verts.push(a);
            vuv.extend(uvs.get(i));
            for (v, t) in along(a, b) {
                verts.push(v);
                vuv.extend(uv(i, (i + 1) % n, t));
            }
        }
        out.push_face(&verts, &vuv, slot, smooth);
    }
    out.follow_marks(mesh, |(a, b)| {
        along(a, b).into_iter().map(|v| v.0).collect()
    });
    out.check()?;
    Ok((out, fresh))
}
