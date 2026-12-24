// SPDX-License-Identifier: MIT OR Apache-2.0
//! Editing operations. Each takes a mesh and what is selected, and returns the new mesh with
//! what should be selected in it; the mesh given is never touched, so a failure loses nothing.

use crate::mesh::{edge_key, EdgeKey, Mesh, MeshError};
use crate::topology::{ring_edges, Topology};
use glam::{Vec2, Vec3};
use std::collections::{BTreeSet, HashMap, HashSet};

type Edited = Result<(Mesh, BTreeSet<u32>), MeshError>;

const PICK_FACES: MeshError = MeshError::Selection("select at least one face");

fn selected(mesh: &Mesh, faces: &BTreeSet<u32>) -> Vec<bool> {
    let mut picked = vec![false; mesh.face_count()];
    for f in faces {
        if let Some(p) = picked.get_mut(*f as usize) {
            *p = true;
        }
    }
    picked
}

/// The group of each picked face: its connected region, or the face alone when `individual`.
fn groups(mesh: &Mesh, topo: &Topology, picked: &[bool], individual: bool) -> Vec<u32> {
    let mut group = vec![u32::MAX; mesh.face_count()];
    for f in 0..mesh.face_count() {
        if !picked[f] || group[f] != u32::MAX {
            continue;
        }
        group[f] = f as u32;
        if individual {
            continue;
        }
        let mut stack = vec![f];
        while let Some(g) = stack.pop() {
            for (a, b) in ring_edges(mesh.face(g)) {
                for h in topo.faces_of(edge_key(a, b)) {
                    let h = *h as usize;
                    if picked[h] && group[h] == u32::MAX {
                        group[h] = f as u32;
                        stack.push(h);
                    }
                }
            }
        }
    }
    group
}

/// The border of the groups: directed edges `(a, b)` of a picked face whose other side is not in
/// the same group, with that face.
fn borders(mesh: &Mesh, topo: &Topology, group: &[u32]) -> Vec<(u32, u32, u32)> {
    let mut out = Vec::new();
    for f in (0..mesh.face_count()).filter(|f| group[*f] != u32::MAX) {
        for (a, b) in ring_edges(mesh.face(f)) {
            let inside = topo
                .faces_of(edge_key(a, b))
                .iter()
                .any(|g| *g as usize != f && group[*g as usize] == group[f]);
            if !inside {
                out.push((a, b, f as u32));
            }
        }
    }
    out
}

/// Lifts groups of faces off the mesh onto new vertices put by `place`, and walls the gap.
/// `base` keeps a turned copy of groups with nothing around them, so that a loose sheet becomes
/// a solid.
fn raise(
    mesh: &Mesh,
    topo: &Topology,
    group: &[u32],
    base: bool,
    place: impl Fn(u32, u32) -> Vec3,
) -> Edited {
    let border = borders(mesh, topo, group);
    let mut attached: HashSet<u32> = HashSet::new();
    for (a, b, f) in &border {
        if topo.faces_of(edge_key(*a, *b)).len() > 1 {
            attached.insert(group[*f as usize]);
        }
    }
    let mut out = mesh.with_faces(|f| group[f] == u32::MAX);
    if base {
        for f in 0..mesh.face_count() {
            if group[f] != u32::MAX && !attached.contains(&group[f]) {
                out.push_face(
                    mesh.face(f),
                    mesh.face_uvs(f),
                    mesh.material(f),
                    mesh.is_smooth(f),
                );
                out.flip(out.face_count() - 1);
            }
        }
    }
    let mut fresh: HashMap<(u32, u32), u32> = HashMap::new();
    let mut tops: Vec<Vec<u32>> = Vec::new();
    for f in (0..mesh.face_count()).filter(|f| group[*f] != u32::MAX) {
        let mut ring = Vec::with_capacity(mesh.face(f).len());
        for v in mesh.face(f) {
            let new = *fresh
                .entry((group[f], *v))
                .or_insert_with(|| out.push_vertex(place(group[f], *v)));
            ring.push(new);
        }
        tops.push(ring);
    }
    for (a, b, f) in &border {
        let f = *f as usize;
        let up = |v: &u32| fresh.get(&(group[f], *v)).copied().unwrap_or(*v);
        let uv_of = |v: &u32| {
            let i = mesh.face(f).iter().position(|w| w == v).unwrap_or(0);
            mesh.face_uvs(f).get(i).copied()
        };
        let uvs: Vec<Vec2> = [a, b, b, a].into_iter().filter_map(uv_of).collect();
        out.push_face(&[*a, *b, up(b), up(a)], &uvs, mesh.material(f), false);
    }
    let first = out.face_count() as u32;
    let faces = (0..mesh.face_count()).filter(|f| group[*f] != u32::MAX);
    for (f, ring) in faces.zip(&tops) {
        out.push_face(ring, mesh.face_uvs(f), mesh.material(f), mesh.is_smooth(f));
    }
    let last = out.face_count() as u32;
    out.compact();
    out.check()?;
    Ok((out, (first..last).collect()))
}

/// How far each vertex of each group moves so that its faces move one unit outwards.
fn outward(mesh: &Mesh, group: &[u32]) -> HashMap<(u32, u32), Vec3> {
    let mut around: HashMap<(u32, u32), Vec<Vec3>> = HashMap::new();
    for f in (0..mesh.face_count()).filter(|f| group[*f] != u32::MAX) {
        let n = mesh.face_normal(f);
        for v in mesh.face(f) {
            around.entry((group[f], *v)).or_default().push(n);
        }
    }
    around
        .into_iter()
        .map(|(k, ns)| (k, even_offset(&ns)))
        .collect()
}

/// The shift that moves every plane with the normals `ns` about one unit along its normal.
fn even_offset(ns: &[Vec3]) -> Vec3 {
    let n = ns.iter().copied().sum::<Vec3>().normalize_or_zero();
    let lean = ns.iter().map(|m| m.dot(n)).sum::<f32>() / ns.len().max(1) as f32;
    n / lean.max(0.3)
}

/// Pulls the faces out of the mesh: by `shift` when given, and `along` units along their normals.
/// Neighbouring faces move together unless `individual`.
pub fn extrude_faces(
    mesh: &Mesh,
    faces: &BTreeSet<u32>,
    along: f32,
    shift: Vec3,
    individual: bool,
) -> Edited {
    if !along.is_finite() || !shift.is_finite() {
        return Err(MeshError::Parameter("the distance must be a finite number"));
    }
    let picked = selected(mesh, faces);
    if !picked.contains(&true) {
        return Err(PICK_FACES);
    }
    let topo = Topology::new(mesh);
    let group = groups(mesh, &topo, &picked, individual);
    let out = outward(mesh, &group);
    raise(mesh, &topo, &group, true, |g, v| {
        let n = out.get(&(g, v)).copied().unwrap_or_default();
        mesh.positions()[v as usize] + n * along + shift
    })
}

/// Makes smaller copies of the faces inside them, `amount` in from their border and `depth` out.
pub fn inset_faces(
    mesh: &Mesh,
    faces: &BTreeSet<u32>,
    amount: f32,
    depth: f32,
    individual: bool,
) -> Edited {
    if !amount.is_finite() || !depth.is_finite() {
        return Err(MeshError::Parameter("the amount must be a finite number"));
    }
    let picked = selected(mesh, faces);
    if !picked.contains(&true) {
        return Err(PICK_FACES);
    }
    let topo = Topology::new(mesh);
    let group = groups(mesh, &topo, &picked, individual);
    let out = outward(mesh, &group);
    let mut sides: HashMap<(u32, u32), Vec<Vec3>> = HashMap::new();
    for (a, b, f) in borders(mesh, &topo, &group) {
        let along = mesh.positions()[b as usize] - mesh.positions()[a as usize];
        let inward = mesh
            .face_normal(f as usize)
            .cross(along)
            .normalize_or_zero();
        for v in [a, b] {
            sides
                .entry((group[f as usize], v))
                .or_default()
                .push(inward);
        }
    }
    raise(mesh, &topo, &group, false, |g, v| {
        let slide = sides.get(&(g, v)).map_or(Vec3::ZERO, |d| even_offset(d));
        let n = out.get(&(g, v)).copied().unwrap_or_default();
        mesh.positions()[v as usize] + slide * amount + n * depth
    })
}

/// Removes faces, and the vertices nothing uses any more.
pub fn delete_faces(mesh: &Mesh, faces: &BTreeSet<u32>) -> Mesh {
    let picked = selected(mesh, faces);
    let mut out = mesh.with_faces(|f| !picked[f]);
    out.compact();
    out
}

/// Removes vertices and every face that touches them.
pub fn delete_vertices(mesh: &Mesh, verts: &BTreeSet<u32>) -> Mesh {
    let mut out = mesh.with_faces(|f| !mesh.face(f).iter().any(|v| verts.contains(v)));
    out.compact();
    out
}

/// Removes edges and the faces on them.
pub fn delete_edges(mesh: &Mesh, edges: &BTreeSet<EdgeKey>) -> Mesh {
    let mut out = mesh
        .with_faces(|f| !ring_edges(mesh.face(f)).any(|(a, b)| edges.contains(&edge_key(a, b))));
    out.compact();
    out
}

/// Removes edges but keeps the surface: the faces on both sides become one. Vertices left in the
/// middle of a straight run go too.
pub fn dissolve_edges(mesh: &Mesh, edges: &BTreeSet<EdgeKey>) -> Edited {
    let topo = Topology::new(mesh);
    let mut parent: Vec<usize> = (0..mesh.face_count()).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut joined = false;
    for e in edges {
        if let [f, g] = *topo.faces_of(*e) {
            let (a, b) = (root(&mut parent, f as usize), root(&mut parent, g as usize));
            parent[a] = b;
            joined = true;
        }
    }
    if !joined {
        return Err(MeshError::Selection(
            "select edges between two faces to dissolve",
        ));
    }
    let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
    for f in 0..mesh.face_count() {
        let r = root(&mut parent, f);
        members.entry(r).or_default().push(f);
    }
    let mut merged: Vec<(Vec<u32>, usize)> = Vec::new();
    let mut gone = vec![false; mesh.face_count()];
    for list in members.values().filter(|l| l.len() > 1) {
        let own: HashSet<(u32, u32)> = list
            .iter()
            .flat_map(|f| ring_edges(mesh.face(*f)))
            .collect();
        let rim: Vec<(u32, u32)> = own
            .iter()
            .copied()
            .filter(|(a, b)| !own.contains(&(*b, *a)))
            .collect();
        // Only a region with a single simple border can be one face.
        if let Some(ring) = single_loop(&rim) {
            for f in list {
                gone[*f] = true;
            }
            merged.push((ring, list[0]));
        }
    }
    if merged.is_empty() {
        return Err(MeshError::Selection(
            "these faces surround a hole, so they cannot become one",
        ));
    }
    merged.sort_by_key(|(_, f)| *f);
    let mut out = mesh.with_faces(|f| !gone[f]);
    let first = out.face_count() as u32;
    for (ring, f) in &merged {
        let uv: HashMap<u32, Vec2> = (0..mesh.face_count())
            .filter(|g| gone[*g])
            .flat_map(|g| {
                mesh.face(g)
                    .iter()
                    .copied()
                    .zip(mesh.face_uvs(g).iter().copied())
            })
            .collect();
        let uvs: Vec<Vec2> = ring.iter().filter_map(|v| uv.get(v).copied()).collect();
        out.push_face(ring, &uvs, mesh.material(*f), mesh.is_smooth(*f));
    }
    // Vertices of the dissolved edges that now only sit in the middle of a run.
    let after = Topology::new(&out);
    let mut degree: HashMap<u32, u32> = HashMap::new();
    for e in &after.edges {
        *degree.entry(e.key.0).or_default() += 1;
        *degree.entry(e.key.1).or_default() += 1;
    }
    let idle: HashSet<u32> = edges
        .iter()
        .flat_map(|(a, b)| [*a, *b])
        .filter(|v| degree.get(v) == Some(&2))
        .collect();
    let small =
        (0..out.face_count()).any(|f| out.face(f).iter().filter(|v| !idle.contains(v)).count() < 3);
    if !idle.is_empty() && !small {
        let mut tidy = Mesh {
            positions: out.positions.clone(),
            seams: out.seams.clone(),
            pins: out.pins.clone(),
            ..Mesh::default()
        };
        for f in 0..out.face_count() {
            let keep: Vec<usize> = (0..out.face(f).len())
                .filter(|i| !idle.contains(&out.face(f)[*i]))
                .collect();
            let ring: Vec<u32> = keep.iter().map(|i| out.face(f)[*i]).collect();
            let uvs: Vec<Vec2> = keep
                .iter()
                .filter_map(|i| out.face_uvs(f).get(*i).copied())
                .collect();
            tidy.push_face(&ring, &uvs, out.material(f), out.is_smooth(f));
        }
        out = tidy;
    }
    let last = out.face_count() as u32;
    out.compact();
    out.check()?;
    Ok((out, (first..last).collect()))
}

/// The loops directed edges make, or `None` where one branches or does not close.
fn closed_loops(edges: &[(u32, u32)]) -> Option<Vec<Vec<u32>>> {
    let mut next: HashMap<u32, u32> = HashMap::new();
    for (a, b) in edges {
        if next.insert(*a, *b).is_some() {
            return None;
        }
    }
    let mut starts: Vec<u32> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut out = Vec::new();
    for s in starts {
        let Some(mut v) = next.remove(&s) else {
            continue;
        };
        let mut ring = vec![s];
        while v != s {
            ring.push(v);
            v = next.remove(&v)?;
        }
        out.push(ring);
    }
    Some(out)
}

fn single_loop(edges: &[(u32, u32)]) -> Option<Vec<u32>> {
    let mut loops = closed_loops(edges)?;
    if loops.len() == 1 {
        loops.pop()
    } else {
        None
    }
}

/// The border edges between the given vertices, turned so that a face over them fits the mesh.
fn open_edges(topo: &Topology, verts: &BTreeSet<u32>) -> Vec<(u32, u32)> {
    topo.edges
        .iter()
        .filter(|e| e.faces.len() == 1 && verts.contains(&e.key.0) && verts.contains(&e.key.1))
        .map(|e| {
            let (a, b) = e.key;
            if topo.face_from(a, b).is_some() {
                (b, a)
            } else {
                (a, b)
            }
        })
        .collect()
}

/// Makes a face over the given vertices: along the hole they surround when they do, else around
/// their middle.
pub fn fill(mesh: &Mesh, verts: &BTreeSet<u32>) -> Edited {
    let verts: BTreeSet<u32> = verts
        .iter()
        .copied()
        .filter(|v| (*v as usize) < mesh.vertex_count())
        .collect();
    if verts.len() < 3 {
        return Err(MeshError::Selection(
            "select at least three vertices to make a face",
        ));
    }
    let topo = Topology::new(mesh);
    let open = open_edges(&topo, &verts);
    let mut rings = match closed_loops(&open) {
        Some(l) if !l.is_empty() && l.iter().map(Vec::len).sum::<usize>() == verts.len() => l,
        _ => vec![around_middle(mesh, &verts)],
    };
    // A ring made by hand must agree with the faces it touches.
    if open.is_empty() || rings.len() == 1 {
        if let Some(ring) = rings.first_mut() {
            let wrong = ring_edges(ring)
                .filter(|(a, b)| topo.face_from(*a, *b).is_some())
                .count();
            let right = ring_edges(ring)
                .filter(|(a, b)| topo.face_from(*b, *a).is_some())
                .count();
            if wrong > right {
                ring.reverse();
            }
        }
    }
    let mut out = mesh.clone();
    let first = out.face_count() as u32;
    for ring in &rings {
        let taken = ring_edges(ring).any(|(a, b)| topo.faces_of(edge_key(a, b)).len() > 1);
        let twin = (0..mesh.face_count()).any(|f| {
            mesh.face(f).len() == ring.len() && ring.iter().all(|v| mesh.face(f).contains(v))
        });
        if taken || twin {
            return Err(MeshError::Selection(
                "there is already a face there; an edge can only join two faces",
            ));
        }
        out.push_face(ring, &[], 0, false);
    }
    let last = out.face_count() as u32;
    out.check()?;
    Ok((out, (first..last).collect()))
}

/// The vertices in order around their middle, in the plane that fits them best.
fn around_middle(mesh: &Mesh, verts: &BTreeSet<u32>) -> Vec<u32> {
    let points: Vec<(u32, Vec3)> = verts
        .iter()
        .map(|v| (*v, mesh.positions()[*v as usize]))
        .collect();
    let mid = points.iter().map(|(_, p)| *p).sum::<Vec3>() / points.len() as f32;
    // The widest cross product of two spokes is a fair normal, also for thin sets.
    let mut n = Vec3::ZERO;
    let far = points
        .iter()
        .map(|(_, p)| *p - mid)
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap_or(Vec3::X);
    for (_, p) in &points {
        let c = far.cross(*p - mid);
        if c.length_squared() > n.length_squared() {
            n = c;
        }
    }
    let n = n.normalize_or(Vec3::Z);
    let n = if n.z < 0.0 { -n } else { n };
    let u = far.normalize_or(Vec3::X);
    let v = n.cross(u);
    let mut order: Vec<(f32, u32)> = points
        .iter()
        .map(|(i, p)| ((*p - mid).dot(v).atan2((*p - mid).dot(u)), *i))
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    order.into_iter().map(|(_, i)| i).collect()
}

/// Joins two holes with a band of faces. The selected vertices must be two borders with the same
/// number of vertices.
pub fn bridge(mesh: &Mesh, verts: &BTreeSet<u32>) -> Edited {
    let need = MeshError::Selection(
        "select two open borders with the same number of vertices to bridge them",
    );
    let topo = Topology::new(mesh);
    let Some(loops) = closed_loops(&open_edges(&topo, verts)) else {
        return Err(need);
    };
    let [a, b] = &loops[..] else {
        return Err(need);
    };
    let n = a.len();
    if b.len() != n {
        return Err(need);
    }
    let at = |v: u32| mesh.positions()[v as usize];
    // a runs one way and b the other; the pairing with the shortest rungs has no twist.
    let pair = |k: usize, i: usize| b[(k + n - i) % n];
    let cost = |k: usize| -> f32 {
        (0..n)
            .map(|i| at(a[i]).distance_squared(at(pair(k, i))))
            .sum()
    };
    let k = if n <= 2048 {
        (0..n)
            .min_by(|x, y| cost(*x).total_cmp(&cost(*y)))
            .unwrap_or(0)
    } else {
        (0..n)
            .min_by(|x, y| {
                at(a[0])
                    .distance_squared(at(pair(*x, 0)))
                    .total_cmp(&at(a[0]).distance_squared(at(pair(*y, 0))))
            })
            .unwrap_or(0)
    };
    let mut out = mesh.clone();
    let first = out.face_count() as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        out.push_face(&[a[i], a[j], pair(k, j), pair(k, i)], &[], 0, false);
    }
    let last = out.face_count() as u32;
    out.check()?;
    Ok((out, (first..last).collect()))
}

/// Joins vertices closer than `distance`. Returns the mesh and how many went.
pub fn merge_by_distance(
    mesh: &Mesh,
    distance: f32,
    only: Option<&BTreeSet<u32>>,
) -> (Mesh, usize) {
    let mut out = mesh.clone();
    let d = if distance.is_finite() {
        distance.max(0.0)
    } else {
        0.0
    };
    // Cells as wide as the distance, so that a near vertex is in one of the 27 around.
    let cell = d.max(1e-7);
    let key = |p: Vec3| (p / cell).floor().as_i64vec3();
    let mut cells: HashMap<glam::I64Vec3, Vec<u32>> = HashMap::new();
    let mut map: Vec<u32> = (0..mesh.vertex_count() as u32).collect();
    let mut gone = 0;
    for (i, p) in mesh.positions().iter().enumerate() {
        if only.is_some_and(|s| !s.contains(&(i as u32))) {
            continue;
        }
        let k = key(*p);
        let mut to = None;
        'near: for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let c = glam::I64Vec3::new(
                        k.x.saturating_add(x),
                        k.y.saturating_add(y),
                        k.z.saturating_add(z),
                    );
                    for j in cells.get(&c).into_iter().flatten() {
                        if mesh.positions()[*j as usize].distance_squared(*p) <= d * d {
                            to = Some(*j);
                            break 'near;
                        }
                    }
                }
            }
        }
        match to {
            Some(j) => {
                map[i] = j;
                gone += 1;
            }
            None => cells.entry(k).or_default().push(i as u32),
        }
    }
    if gone > 0 {
        out.remap(&map);
    }
    (out, gone)
}

/// Joins the given vertices into one at their middle.
pub fn merge_at_centre(mesh: &Mesh, verts: &BTreeSet<u32>) -> Edited {
    let list: Vec<u32> = verts
        .iter()
        .copied()
        .filter(|v| (*v as usize) < mesh.vertex_count())
        .collect();
    let [first, _, ..] = list[..] else {
        return Err(MeshError::Selection(
            "select at least two vertices to merge",
        ));
    };
    let mid = list
        .iter()
        .map(|v| mesh.positions()[*v as usize])
        .sum::<Vec3>()
        / list.len() as f32;
    let mut out = mesh.clone();
    out.positions[first as usize] = mid;
    let mut map: Vec<u32> = (0..mesh.vertex_count() as u32).collect();
    for v in &list {
        map[*v as usize] = first;
    }
    let went = out.remap(&map);
    let new = went.get(first as usize).copied().unwrap_or(u32::MAX);
    out.check()?;
    Ok((
        out,
        std::iter::once(new).filter(|v| *v != u32::MAX).collect(),
    ))
}

/// Turns faces so that neighbours agree and closed parts face outwards.
pub fn orient_outwards(mesh: &mut Mesh) {
    let topo = Topology::new(mesh);
    let n = mesh.face_count();
    let mut seen = vec![false; n];
    let mut turn = vec![false; n];
    for start in 0..n {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut part = vec![start];
        let mut i = 0;
        while i < part.len() {
            let f = part[i];
            i += 1;
            for (a, b) in ring_edges(mesh.face(f)) {
                let faces = topo.faces_of(edge_key(a, b));
                if faces.len() != 2 {
                    continue;
                }
                for g in faces.iter().map(|g| *g as usize).filter(|g| *g != f) {
                    if !seen[g] {
                        seen[g] = true;
                        // The neighbour should run this edge the other way.
                        let same = ring_edges(mesh.face(g)).any(|e| e == (a, b));
                        turn[g] = turn[f] != same;
                        part.push(g);
                    }
                }
            }
        }
        let mid = part.iter().map(|f| mesh.face_centre(*f)).sum::<Vec3>() / part.len() as f32;
        let out: f32 = part
            .iter()
            .map(|f| {
                let s = (mesh.face_centre(*f) - mid).dot(mesh.face_area_vector(*f));
                if turn[*f] {
                    -s
                } else {
                    s
                }
            })
            .sum();
        if out < 0.0 {
            for f in part {
                turn[f] = !turn[f];
            }
        }
    }
    for (f, t) in turn.into_iter().enumerate() {
        if t {
            mesh.flip(f);
        }
    }
}

/// Adds the mirror image across the plane where `axis` (0, 1 or 2) is zero. Vertices within
/// `weld` of the plane are put on it and shared.
pub fn mirror_geometry(mesh: &Mesh, axis: usize, weld: f32) -> Result<Mesh, MeshError> {
    let axis = axis.min(2);
    let weld = if weld.is_finite() { weld.max(0.0) } else { 0.0 };
    let mut out = mesh.clone();
    out.normals.clear();
    let mut map = Vec::with_capacity(mesh.vertex_count());
    for i in 0..mesh.vertex_count() {
        let p = &mut out.positions[i];
        if p[axis].abs() <= weld {
            p[axis] = 0.0;
            map.push(i as u32);
        } else {
            let mut q = *p;
            q[axis] = -q[axis];
            map.push(out.positions.len() as u32);
            out.positions.push(q);
        }
    }
    if out.positions.len() > crate::MAX_VERTICES {
        return Err(MeshError::TooBig);
    }
    // A face lying in the plane would end up twice, inside the result.
    let on_plane = |f: usize| weld > 0.0 && mesh.face(f).iter().all(|v| map[*v as usize] == *v);
    let mut whole = out.with_faces(|f| !on_plane(f));
    for f in (0..mesh.face_count()).filter(|f| !on_plane(*f)) {
        let ring: Vec<u32> = mesh.face(f).iter().map(|v| map[*v as usize]).collect();
        whole.push_face(&ring, mesh.face_uvs(f), mesh.material(f), mesh.is_smooth(f));
        whole.flip(whole.face_count() - 1);
    }
    whole.compact();
    Ok(whole)
}

/// Gives a surface a thickness. `offset` says where the original is: -1 on the outside, 0 in the
/// middle, 1 on the inside.
pub fn solidify(mesh: &Mesh, thickness: f32, offset: f32) -> Result<Mesh, MeshError> {
    if !thickness.is_finite() || !offset.is_finite() {
        return Err(MeshError::Parameter(
            "the thickness must be a finite number",
        ));
    }
    if mesh.vertex_count() * 2 > crate::MAX_VERTICES {
        return Err(MeshError::TooBig);
    }
    let topo = Topology::new(mesh);
    let n = mesh.vertex_count() as u32;
    let all = vec![0; mesh.face_count()];
    let shift = outward(mesh, &all);
    let at = |v: u32| shift.get(&(0, v)).copied().unwrap_or_default();
    let (out_by, in_by) = (
        thickness * (offset + 1.0) * 0.5,
        thickness * (offset - 1.0) * 0.5,
    );
    let mut out = Mesh::new();
    for by in [out_by, in_by] {
        for (i, p) in mesh.positions().iter().enumerate() {
            out.push_vertex(*p + at(i as u32) * by);
        }
    }
    for inner in [false, true] {
        for f in 0..mesh.face_count() {
            let ring: Vec<u32> = mesh
                .face(f)
                .iter()
                .map(|v| if inner { v + n } else { *v })
                .collect();
            out.push_face(&ring, mesh.face_uvs(f), mesh.material(f), mesh.is_smooth(f));
            if inner {
                out.flip(out.face_count() - 1);
            }
        }
    }
    for f in 0..mesh.face_count() {
        for (a, b) in ring_edges(mesh.face(f)) {
            if topo.faces_of(edge_key(a, b)).len() == 1 {
                out.push_face(&[b, a, a + n, b + n], &[], mesh.material(f), false);
            }
        }
    }
    if thickness < 0.0 {
        out.flip_all();
    }
    out.compact();
    Ok(out)
}
