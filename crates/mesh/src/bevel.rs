// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rounding or cutting off edges.
//!
//! Around every vertex of a selected edge the vertex is replaced by the points where its faces
//! end after the cut: on the unselected edges next to a selected one, and inside a face between
//! two selected edges. Each selected edge then becomes a strip between the points of its two
//! sides, and what is left open at the vertex becomes a cap.

use crate::mesh::{edge_key, EdgeKey, Mesh, MeshError};
use crate::topology::{ring_edges, Topology};
use glam::{Vec2, Vec3};
use std::collections::{BTreeSet, HashMap};
use std::f32::consts::FRAC_PI_2;

/// One face corner at a vertex, as met going around it.
struct Turn {
    face: u32,
    prev: u32,
    next: u32,
}

/// The corners around `v` in order, or `None` where the surface branches there. The bool says
/// whether they go all the way round.
fn fan(turns: Vec<Turn>) -> Option<(Vec<Turn>, bool)> {
    let n = turns.len();
    let by_prev: HashMap<u32, usize> = turns.iter().enumerate().map(|(i, t)| (t.prev, i)).collect();
    let by_next: HashMap<u32, usize> = turns.iter().enumerate().map(|(i, t)| (t.next, i)).collect();
    if by_prev.len() != n || by_next.len() != n {
        return None;
    }
    // An open fan starts at the corner whose first side has nothing before it.
    let start = turns.iter().position(|t| !by_next.contains_key(&t.prev));
    let mut order = Vec::with_capacity(n);
    let mut at = start.unwrap_or(0);
    loop {
        order.push(at);
        match by_prev.get(&turns.get(at)?.next) {
            Some(i) if *i != order[0] && order.len() < n => at = *i,
            _ => break,
        }
    }
    if order.len() != n {
        return None;
    }
    let mut slots: Vec<Option<Turn>> = turns.into_iter().map(Some).collect();
    let sorted = order.iter().filter_map(|i| slots[*i].take()).collect();
    Some((sorted, start.is_none()))
}

/// Cuts the given edges off, `width` from each side, with `segments` faces across. Edges on a
/// border, and those that end where the surface branches, are left alone. Returns the mesh and
/// the new faces.
pub fn bevel_edges(
    mesh: &Mesh,
    edges: &BTreeSet<EdgeKey>,
    width: f32,
    segments: u32,
) -> Result<(Mesh, BTreeSet<u32>), MeshError> {
    if !width.is_finite() || width <= 0.0 {
        return Err(MeshError::Parameter("the width must be greater than zero"));
    }
    let segments = segments.clamp(1, 32) as usize;
    let topo = Topology::new(mesh);
    let mut turns: HashMap<u32, Vec<Turn>> = HashMap::new();
    for f in 0..mesh.face_count() {
        let ring = mesh.face(f);
        let n = ring.len();
        for i in 0..n {
            turns.entry(ring[i]).or_default().push(Turn {
                face: f as u32,
                prev: ring[(i + n - 1) % n],
                next: ring[(i + 1) % n],
            });
        }
    }
    let mut fans: HashMap<u32, (Vec<Turn>, bool)> = HashMap::new();
    let mut broken: BTreeSet<u32> = BTreeSet::new();
    let touched: BTreeSet<u32> = edges.iter().flat_map(|(a, b)| [*a, *b]).collect();
    for v in &touched {
        match turns.remove(v).and_then(fan) {
            Some(f) => {
                fans.insert(*v, f);
            }
            None => {
                broken.insert(*v);
            }
        }
    }
    let cut: BTreeSet<EdgeKey> = edges
        .iter()
        .copied()
        .filter(|(a, b)| {
            topo.faces_of((*a, *b)).len() == 2
                && topo.face_from(*a, *b).is_some()
                && topo.face_from(*b, *a).is_some()
                && !broken.contains(a)
                && !broken.contains(b)
        })
        .collect();
    if cut.is_empty() {
        return Err(MeshError::Selection(
            "select edges between two faces to bevel",
        ));
    }
    let at = |v: u32| mesh.positions()[v as usize];
    let is_cut = |a: u32, b: u32| cut.contains(&edge_key(a, b));
    // Never past the middle of a side, where cuts from both ends would cross.
    let limit = |a: u32, b: u32| at(a).distance(at(b)) * 0.499;

    let mut out = Mesh {
        positions: mesh.positions().to_vec(),
        seams: mesh.seams().clone(),
        ..Mesh::default()
    };
    // Where a face's corner went, and the two ends of the strip of each cut edge at each vertex.
    let mut corner: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    let mut side: HashMap<(u32, u32, u32), u32> = HashMap::new();
    let mut around: Vec<(u32, Vec<Joint>, bool)> = Vec::new();
    for v in &touched {
        let Some((turns, closed)) = fans.get(v) else {
            continue;
        };
        if !turns
            .iter()
            .any(|t| is_cut(*v, t.prev) || is_cut(*v, t.next))
        {
            continue;
        }
        let p = at(*v);
        let dir = |o: u32| (at(o) - p).normalize_or_zero();
        // How far along each unselected edge the cut beside it reaches; both sides are averaged.
        let mut slides: HashMap<u32, (f32, u32)> = HashMap::new();
        for t in turns {
            let (cp, cn) = (is_cut(*v, t.prev), is_cut(*v, t.next));
            if cp == cn {
                continue;
            }
            let (free, taken) = if cp {
                (t.next, t.prev)
            } else {
                (t.prev, t.next)
            };
            let sin = dir(free).cross(dir(taken)).length().max(0.2);
            let s = slides.entry(free).or_insert((0.0, 0));
            s.0 += (width / sin).min(limit(*v, free));
            s.1 += 1;
        }
        let mut slid: HashMap<u32, u32> = HashMap::new();
        for (o, (sum, count)) in &slides {
            slid.insert(*o, out.push_vertex(p + dir(*o) * (sum / *count as f32)));
        }
        let mut joints: Vec<Joint> = Vec::new();
        for t in turns {
            let (cp, cn) = (is_cut(*v, t.prev), is_cut(*v, t.next));
            let mut list: Vec<u32> = Vec::new();
            if cp && cn {
                let (a, b) = (dir(t.prev), dir(t.next));
                // In the face: `width` from both sides.
                let sin = a.cross(b).length().max(0.2);
                let reach = (width / sin).min(limit(*v, t.prev).min(limit(*v, t.next)));
                let inside = if a.dot(b) < -0.98 {
                    mesh.face_normal(t.face as usize)
                        .cross(b)
                        .normalize_or_zero()
                        * width
                } else {
                    (a + b) * reach
                };
                list.push(out.push_vertex(p + inside));
            } else {
                list.extend(slid.get(&t.prev));
                if !cp && !cn {
                    // Neither side is cut: the vertex stays unless both sides moved it.
                    if list.is_empty() || !slid.contains_key(&t.next) {
                        list.push(*v);
                    }
                }
                list.extend(slid.get(&t.next));
            }
            if let (true, Some(first)) = (cp, list.first()) {
                side.insert((*v, t.prev, t.face), *first);
            }
            if let (true, Some(last)) = (cn, list.last()) {
                side.insert((*v, t.next, t.face), *last);
            }
            joints.push(Joint {
                points: list.clone(),
                after: cn.then_some(t.next),
            });
            corner.insert((*v, t.face), list);
        }
        around.push((*v, joints, *closed));
    }

    // A face that comes out with a vertex twice would leave a hole.
    let mut sound = true;
    for f in 0..mesh.face_count() {
        let (ring, uvs) = (mesh.face(f), mesh.face_uvs(f));
        let mut new = Vec::with_capacity(ring.len() + 2);
        let mut new_uvs: Vec<Vec2> = Vec::new();
        for (i, v) in ring.iter().enumerate() {
            match corner.get(&(*v, f as u32)) {
                Some(points) => {
                    for q in points {
                        new.push(*q);
                        if !uvs.is_empty() {
                            new_uvs.push(corner_uv(mesh, f, i, out.positions[*q as usize]));
                        }
                    }
                }
                None => {
                    new.push(*v);
                    new_uvs.extend(uvs.get(i));
                }
            }
        }
        sound &= out.push_face(&new, &new_uvs, mesh.material(f), mesh.is_smooth(f));
    }
    let first = out.face_count() as u32;

    // The arc across each cut edge at each end, from one face's side to the other's.
    let mut arcs: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    let round = segments > 1;
    for (a, b) in &cut {
        let (Some(f), Some(g)) = (topo.face_from(*a, *b), topo.face_from(*b, *a)) else {
            continue;
        };
        for (v, o) in [(*a, *b), (*b, *a)] {
            let (Some(s), Some(e)) = (side.get(&(v, o, f)), side.get(&(v, o, g))) else {
                continue;
            };
            let (ps, pe) = (out.positions[*s as usize], out.positions[*e as usize]);
            let line = (at(o) - at(v)).normalize_or_zero();
            let p = at(v) + line * ((ps + pe) * 0.5 - at(v)).dot(line);
            let mut arc = vec![*s];
            for k in 1..segments {
                let (sin, cos) = (FRAC_PI_2 * k as f32 / segments as f32).sin_cos();
                arc.push(out.push_vertex(p + (ps - p) * (1.0 - sin) + (pe - p) * (1.0 - cos)));
            }
            arc.push(*e);
            arcs.insert((v, o), arc);
        }
        let (Some(near), Some(far)) = (arcs.get(&(*a, *b)), arcs.get(&(*b, *a))) else {
            continue;
        };
        let (near, far) = (near.clone(), far.clone());
        let slot = mesh.material(f as usize);
        for k in 0..segments {
            // f runs a → b, so the strip runs b → a beside it.
            let strip = [far[k], near[k], near[k + 1], far[k + 1]];
            sound &= out.push_face(&strip, &[], slot, round);
        }
    }
    for (v, joints, closed) in &around {
        let mut ring: Vec<u32> = Vec::new();
        let add = |ring: &mut Vec<u32>, q: u32| {
            if ring.last() != Some(&q) {
                ring.push(q);
            }
        };
        for j in joints {
            for q in &j.points {
                add(&mut ring, *q);
            }
            // Going round, a corner's `next` side is where the strip starts.
            if let Some(arc) = j.after.and_then(|o| arcs.get(&(*v, o))) {
                let forward = arc.first() == ring.last();
                let inner = &arc[1..arc.len() - 1];
                if forward {
                    inner.iter().for_each(|q| add(&mut ring, *q));
                } else {
                    inner.iter().rev().for_each(|q| add(&mut ring, *q));
                }
            }
        }
        while ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        // An open fan of points already on one line needs no cap.
        if ring.len() < 3 || (!closed && joints.len() < 3 && segments == 1) {
            continue;
        }
        // The cap runs against the faces around it.
        ring.reverse();
        let slot = joints_material(mesh, &fans, *v);
        if round && ring.len() > 4 {
            let mid = ring
                .iter()
                .map(|q| out.positions[*q as usize])
                .sum::<Vec3>()
                / ring.len() as f32;
            // Lifted a little towards the old corner, so that a rounded corner stays round.
            let hub = out.push_vertex(mid + (at(*v) - mid) * 0.18);
            for (x, y) in ring_edges(&ring.clone()) {
                sound &= out.push_face(&[x, y, hub], &[], slot, round);
            }
        } else {
            sound &= out.push_face(&ring, &[], slot, round);
        }
    }
    if !sound {
        return Err(MeshError::Selection(
            "the faces beside these edges are too thin or folded to bevel",
        ));
    }
    let last = out.face_count() as u32;
    out.compact();
    out.check()?;
    Ok((out, (first..last).collect()))
}

struct Joint {
    points: Vec<u32>,
    /// The other end of the cut edge after this corner, if it is cut.
    after: Option<u32>,
}

fn joints_material(mesh: &Mesh, fans: &HashMap<u32, (Vec<Turn>, bool)>, v: u32) -> u16 {
    fans.get(&v)
        .and_then(|(t, _)| t.first())
        .map_or(0, |t| mesh.material(t.face as usize))
}

/// The texture coordinate of a point near corner `i` of face `f`, along its two sides.
fn corner_uv(mesh: &Mesh, f: usize, i: usize, p: Vec3) -> Vec2 {
    let (ring, uvs) = (mesh.face(f), mesh.face_uvs(f));
    let n = ring.len();
    let (h, j) = ((i + n - 1) % n, (i + 1) % n);
    let at = |k: usize| mesh.positions()[ring[k] as usize];
    let (a, b, d) = (at(h) - at(i), at(j) - at(i), p - at(i));
    // d = s a + t b, by least squares.
    let (aa, ab, bb, da, db) = (a.dot(a), a.dot(b), b.dot(b), d.dot(a), d.dot(b));
    let det = aa * bb - ab * ab;
    if det.abs() < 1e-12 {
        return uvs[i];
    }
    let (s, t) = ((da * bb - db * ab) / det, (db * aa - da * ab) / det);
    uvs[i] + (uvs[h] - uvs[i]) * s + (uvs[j] - uvs[i]) * t
}
