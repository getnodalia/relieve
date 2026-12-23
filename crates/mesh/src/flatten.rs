// SPDX-License-Identifier: MIT OR Apache-2.0
//! Laying a surface flat between its seams.
//!
//! Each piece the seams leave becomes one chart. One that would not lie flat (a tube, a closed
//! shell) is cut open first. The chart is then flattened keeping its angles: that is the map with
//! the least Dirichlet energy over the area it covers, a sparse linear system. After that, rounds
//! of turning every triangle rigidly and joining them again even out the sizes.

use crate::mesh::{edge_key, EdgeKey, Mesh, MeshError};
use crate::sparse::{order, Factor, Symmetric};
use crate::topology::{ring_edges, Topology};
use crate::uv::{pack, Chart};
use glam::{DVec2, DVec3, Vec2};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap};
use std::f64::consts::TAU;

/// How an unwrap went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flat {
    /// Pieces of the map.
    pub charts: usize,
    /// Edges cut on top of the seams, for pieces that would not lie flat.
    pub cuts: usize,
    /// How far lengths are off on average, as a share: 0 is a perfect copy.
    pub stretch: f32,
}

/// Lays the surface flat, cut along the seams and wherever else it has to be. `rounds` even out
/// the sizes; with none the angles are kept as well as they can be. The charts go in the picture
/// `margin` apart.
pub fn unwrap_seams(mesh: &mut Mesh, rounds: u32, margin: f32) -> Result<Flat, MeshError> {
    let nf = mesh.face_count();
    if nf == 0 {
        return Ok(Flat::default());
    }
    let topo = Topology::new(mesh);
    let mut joined: Vec<bool> = topo
        .edges
        .iter()
        .map(|e| {
            let (a, b) = e.key;
            e.faces.len() == 2
                && !mesh.seams().contains(&e.key)
                && topo.face_from(a, b).is_some()
                && topo.face_from(b, a).is_some()
        })
        .collect();
    let before = joined.clone();
    let mut uvs = vec![Vec2::ZERO; mesh.corner_count()];
    let mut charts = Vec::new();
    let (mut off, mut area) = (0.0, 0.0);
    let mut todo = pieces(mesh, &topo, &joined, None);
    for round in 0..=SPLITS {
        let sheet = Sheet::new(mesh, &topo, &joined);
        let cut: Vec<Vec<usize>> = todo
            .par_iter()
            .map(|faces| open(mesh, &topo, &joined, &sheet, faces))
            .collect();
        for e in cut.iter().flatten() {
            joined[*e] = false;
        }
        let sheet = Sheet::new(mesh, &topo, &joined);
        let done: Vec<(Vec<DVec2>, f64, f64)> = todo
            .par_iter()
            .map(|faces| flatten(mesh, &sheet, faces, rounds.min(100)))
            .collect();
        let mut again = Vec::new();
        for ((faces, cut), (points, bad, size)) in todo.into_iter().zip(cut).zip(done) {
            if rounds > 0 && round < SPLITS && bad > size * TOO_FAR && faces.len() > 1 {
                for e in cut {
                    joined[e] = true;
                }
                again.push(faces);
                continue;
            }
            let corners: Vec<usize> = faces.iter().flat_map(|f| mesh.range(*f)).collect();
            for (c, p) in corners.iter().zip(points) {
                uvs[*c] = p.as_vec2();
            }
            off += bad;
            area += size;
            charts.push(Chart::upright(corners, &mut uvs));
        }
        if again.is_empty() {
            break;
        }
        let parted: Vec<Vec<usize>> = again
            .par_iter()
            .map(|faces| halves(mesh, &topo, &joined, faces))
            .collect();
        for e in parted.into_iter().flatten() {
            joined[e] = false;
        }
        todo = pieces(mesh, &topo, &joined, Some(&again));
    }
    let cuts = before.iter().zip(&joined).filter(|(a, b)| a != b).count();
    pack(&mut uvs, &charts, margin);
    if uvs.iter().any(|u| !u.is_finite()) {
        return Err(MeshError::Parameter("the mesh is too big to lay flat"));
    }
    mesh.uvs = uvs;
    Ok(Flat {
        charts: charts.len(),
        cuts,
        stretch: (off / area.max(1e-30)) as f32,
    })
}

/// A chart where lengths are off by more than this, on average, is parted in two.
const TOO_FAR: f64 = 0.6;
/// How often a chart may be parted.
const SPLITS: u32 = 8;

/// The edges to cut so that a piece becomes two that each face more one way.
fn halves(mesh: &Mesh, topo: &Topology, joined: &[bool], faces: &[usize]) -> Vec<usize> {
    let normal = |f: usize| mesh.face_normal(f).as_dvec3();
    let least = |to: DVec3| {
        let turn = |f: &usize| normal(*f).dot(to);
        let far = faces.iter().min_by(|a, b| turn(a).total_cmp(&turn(b)));
        far.copied().unwrap_or(faces[0])
    };
    let mean: DVec3 = faces
        .iter()
        .map(|f| mesh.face_area_vector(*f).as_dvec3())
        .sum();
    let one = least(mean.normalize_or(DVec3::Z));
    let mut two = least(normal(one));
    if one == two {
        two = faces.iter().copied().rfind(|f| *f != one).unwrap_or(one);
    }
    let mut ways = [normal(one), normal(two)];
    let mut side: HashMap<usize, usize> = HashMap::new();
    for _ in 0..4 {
        side.clear();
        let mut heap = BinaryHeap::from([Reverse((Far(0.0), one, 0)), Reverse((Far(0.0), two, 1))]);
        while let Some(Reverse((Far(d), f, s))) = heap.pop() {
            if side.contains_key(&f) {
                continue;
            }
            side.insert(f, s);
            let c = mesh.face_centre(f).as_dvec3();
            for (_, g) in across(mesh, topo, joined, f) {
                if !side.contains_key(&g) {
                    let far = c.distance(mesh.face_centre(g).as_dvec3());
                    let off = 1.02 - normal(g).dot(ways[s]);
                    heap.push(Reverse((Far(d + far * off), g, s)));
                }
            }
        }
        let mut sums = [DVec3::ZERO; 2];
        for (f, s) in &side {
            sums[*s] += mesh.face_area_vector(*f).as_dvec3();
        }
        let next = [0, 1].map(|s| sums[s].normalize_or(ways[s]));
        if next[0].dot(ways[0]).min(next[1].dot(ways[1])) > 0.9999 {
            break;
        }
        ways = next;
    }
    let mut out: BTreeSet<usize> = BTreeSet::new();
    for f in faces {
        let other = |(_, g): &(usize, usize)| side.get(g) != side.get(f);
        out.extend(across(mesh, topo, joined, *f).filter(other).map(|a| a.0));
    }
    out.into_iter().collect()
}

/// The faces in pieces that hang together over joined edges: all, or those in a few lists.
fn pieces(
    mesh: &Mesh,
    topo: &Topology,
    joined: &[bool],
    only: Option<&[Vec<usize>]>,
) -> Vec<Vec<usize>> {
    let mut seen = vec![only.is_some(); mesh.face_count()];
    for f in only.into_iter().flatten().flatten() {
        seen[*f] = false;
    }
    let mut out = Vec::new();
    for s in 0..seen.len() {
        if std::mem::replace(&mut seen[s], true) {
            continue;
        }
        let mut list = vec![s];
        let mut i = 0;
        while i < list.len() {
            for (_, g) in across(mesh, topo, joined, list[i]) {
                if !std::mem::replace(&mut seen[g], true) {
                    list.push(g);
                }
            }
            i += 1;
        }
        out.push(list);
    }
    out
}

/// The joined edges of a face, each with the face on the other side.
fn across<'a>(
    mesh: &'a Mesh,
    topo: &'a Topology,
    joined: &'a [bool],
    f: usize,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    ring_edges(mesh.face(f)).filter_map(move |(a, b)| {
        let e = topo.edge_index(edge_key(a, b)).filter(|e| joined[*e])?;
        let g = topo.edges[e].faces.iter().find(|g| **g as usize != f)?;
        Some((e, *g as usize))
    })
}

/// Which corners are one point of the map: those that joined edges tie together.
pub(crate) struct Sheet {
    point: Vec<u32>,
}

impl Sheet {
    pub fn new(mesh: &Mesh, topo: &Topology, joined: &[bool]) -> Sheet {
        fn root(up: &mut [u32], mut c: u32) -> u32 {
            while up[c as usize] != c {
                up[c as usize] = up[up[c as usize] as usize];
                c = up[c as usize];
            }
            c
        }
        let mut up: Vec<u32> = (0..mesh.corner_count() as u32).collect();
        let corner = |f: u32, v: u32| {
            let i = mesh.face(f as usize).iter().position(|w| *w == v)?;
            Some((mesh.range(f as usize).start + i) as u32)
        };
        for (e, _) in topo.edges.iter().zip(joined).filter(|(_, j)| **j) {
            let [f, g] = e.faces[..] else { continue };
            for v in [e.key.0, e.key.1] {
                if let (Some(a), Some(b)) = (corner(f, v), corner(g, v)) {
                    let (a, b) = (root(&mut up, a), root(&mut up, b));
                    up[a.max(b) as usize] = a.min(b);
                }
            }
        }
        let point = (0..up.len() as u32).map(|c| root(&mut up, c)).collect();
        Sheet { point }
    }

    /// The two ends of each side of a face.
    fn sides<'a>(&'a self, mesh: &Mesh, f: usize) -> impl Iterator<Item = (u32, u32)> + 'a {
        let r = mesh.range(f);
        let (from, n) = (r.start, r.len());
        (0..n).map(move |i| (self.point[from + i], self.point[from + (i + 1) % n]))
    }
}

#[derive(PartialEq)]
struct Far(f64);
impl Eq for Far {}
impl PartialOrd for Far {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Far {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

/// The edges to cut so that a piece can lie flat; none for one that already can.
fn open(
    mesh: &Mesh,
    topo: &Topology,
    joined: &[bool],
    sheet: &Sheet,
    faces: &[usize],
) -> Vec<usize> {
    // The edges of the piece, by the points they join, and whether each is on its rim.
    let mut sides: HashMap<usize, (u32, u32, bool)> = HashMap::new();
    let mut rim: BTreeSet<u32> = BTreeSet::new();
    let (mut points, mut lone) = (BTreeSet::new(), 0i64);
    for f in faces {
        for ((a, b), (p, q)) in ring_edges(mesh.face(*f)).zip(sheet.sides(mesh, *f)) {
            points.insert(p);
            let Some(e) = topo.edge_index(edge_key(a, b)) else {
                continue;
            };
            if joined[e] {
                sides.insert(e, (p, q, false));
            } else {
                lone += 1;
                rim.extend([p, q]);
            }
        }
    }
    let shape = points.len() as i64 - (sides.len() as i64 + lone) + faces.len() as i64;
    let at = |p: u32| mesh.positions()[mesh.corners()[p as usize] as usize].as_dvec3();
    // How much of a full turn is missing around each point.
    let mut turn: HashMap<u32, f64> = HashMap::new();
    for f in faces {
        let ring: Vec<u32> = mesh.range(*f).map(|c| sheet.point[c]).collect();
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (at(ring[(i + 1) % n]), at(ring[(i + n - 1) % n]));
            *turn.entry(ring[i]).or_default() += (a - at(ring[i])).angle_between(b - at(ring[i]));
        }
    }
    let bent = |p: &u32| (turn.get(p).copied().unwrap_or_default() - TAU).abs();
    // A disc lies flat as it is, unless it has the point of a cone inside.
    if shape == 1 && !points.iter().any(|p| !rim.contains(p) && bent(p) > 2.0) {
        return Vec::new();
    }
    // Walk out over the faces from the first. The edges the walk never crosses hold the rest of
    // the surface together, and the surface cut along all of them lies flat.
    let mut near: HashMap<usize, f64> = HashMap::new();
    let mut heap = BinaryHeap::new();
    heap.push(Reverse((Far(0.0), faces[0], usize::MAX)));
    let mut crossed = BTreeSet::new();
    while let Some(Reverse((Far(d), f, by))) = heap.pop() {
        if near.contains_key(&f) {
            continue;
        }
        near.insert(f, d);
        crossed.insert(by);
        let c = mesh.face_centre(f).as_dvec3();
        for (e, g) in across(mesh, topo, joined, f) {
            if !near.contains_key(&g) {
                let on = d + c.distance(mesh.face_centre(g).as_dvec3());
                heap.push(Reverse((Far(on), g, e)));
            }
        }
    }
    let mut left: BTreeSet<usize> = sides
        .keys()
        .copied()
        .filter(|e| !crossed.contains(e))
        .collect();
    // Dead ends open nothing, except at a corner: that has to be on the rim.
    let mut on: HashMap<u32, Vec<usize>> = HashMap::new();
    for e in &left {
        let (p, q, _) = sides[e];
        on.entry(p).or_default().push(*e);
        on.entry(q).or_default().push(*e);
    }
    let mut ends: Vec<u32> = on.keys().copied().collect();
    while let Some(p) = ends.pop() {
        if rim.contains(&p) || bent(&p) > 0.8 {
            continue;
        }
        let mut own = on
            .get(&p)
            .into_iter()
            .flatten()
            .filter(|e| left.contains(e));
        if let (Some(e), None) = (own.next().copied(), own.next()) {
            left.remove(&e);
            let (a, b, _) = sides[&e];
            ends.push(if a == p { b } else { a });
        }
    }
    if left.is_empty() && rim.is_empty() {
        // A closed shell: from end to end.
        let mut next: HashMap<u32, Vec<(u32, usize)>> = HashMap::new();
        for (e, (p, q, _)) in &sides {
            next.entry(*p).or_default().push((*q, *e));
            next.entry(*q).or_default().push((*p, *e));
        }
        let walk = |from: u32| {
            let mut came: HashMap<u32, (u32, usize)> = HashMap::new();
            let mut heap = BinaryHeap::from([Reverse((Far(0.0), from, from, usize::MAX))]);
            let mut last = from;
            while let Some(Reverse((Far(d), p, by, e))) = heap.pop() {
                if came.contains_key(&p) {
                    continue;
                }
                came.insert(p, (by, e));
                last = p;
                for (q, e) in next.get(&p).into_iter().flatten() {
                    if !came.contains_key(q) {
                        heap.push(Reverse((Far(d + at(p).distance(at(*q))), *q, p, *e)));
                    }
                }
            }
            (last, came)
        };
        let start = points.first().copied().unwrap_or(0);
        let (one, _) = walk(start);
        let (mut p, came) = walk(one);
        while let Some((by, e)) = came.get(&p).filter(|c| c.1 != usize::MAX) {
            left.insert(*e);
            p = *by;
        }
    }
    left.into_iter().collect()
}

/// A triangle of a chart: its points, itself laid flat, and the weight of the side across from
/// each corner.
pub(crate) struct Tri {
    p: [usize; 3],
    flat: [DVec2; 3],
    cot: [f64; 3],
    area: f64,
}

/// The ties between the points of a chart: for each pair of a triangle, its weight.
fn ties(tris: &[Tri]) -> impl Iterator<Item = (u32, u32, f64)> + '_ {
    tris.iter().flat_map(|t| {
        [0, 1, 2].map(|i| {
            let (a, b) = (t.p[(i + 1) % 3] as u32, t.p[(i + 2) % 3] as u32);
            (a, b, t.cot[i] * 0.5)
        })
    })
}

/// Most entries a factor may have: about two gigabytes.
const MOST: usize = 160_000_000;
/// What holds points no triangle weighs down.
const HELD: f64 = 1e-9;

/// The map with the least energy over its area where `ends` go to two given places.
fn keep_angles(
    n: usize,
    tris: &[Tri],
    rim: &[(usize, usize)],
    ends: [(usize, DVec2); 2],
    by: &[u32],
) -> Option<Vec<DVec2>> {
    // Point i has its x at 2i and its y at 2i + 1.
    let mut all = Vec::with_capacity(tris.len() * 24 + rim.len() * 4);
    let mut b = vec![0.0; n * 2];
    let place = |i: u32| ends.iter().find(|e| e.0 == i as usize / 2);
    let mut add = |i: u32, j: u32, w: f64| match (place(i), place(j)) {
        (None, None) => all.push((i, j, w)),
        (None, Some((_, at))) => b[i as usize] -= w * if j.is_multiple_of(2) { at.x } else { at.y },
        _ => {}
    };
    for (p, q, w) in ties(tris) {
        for k in 0..2 {
            let (i, j) = (p * 2 + k, q * 2 + k);
            add(i, i, w);
            add(j, j, w);
            add(i, j, -w);
            add(j, i, -w);
        }
    }
    // The rim from p to q goes round half of p cross q.
    for (p, q) in rim {
        let (p, q) = (*p as u32 * 2, *q as u32 * 2);
        for (i, j, w) in [(p, q + 1, -0.5), (p + 1, q, 0.5)] {
            add(i, j, w);
            add(j, i, w);
        }
    }
    all.extend((0..n as u32 * 2).map(|i| (i, i, if place(i).is_some() { 1.0 } else { HELD })));
    for (i, at) in ends {
        b[i * 2] = at.x;
        b[i * 2 + 1] = at.y;
    }
    let by = by.iter().flat_map(|i| [i * 2, i * 2 + 1]).collect();
    let x = Factor::new(&Symmetric::new(n * 2, all), by, MOST)?.solve(&b);
    Some(
        x.as_chunks::<2>()
            .0
            .iter()
            .map(|c| DVec2::from(*c))
            .collect(),
    )
}

/// A chart to lay flat: its points, and the triangles between them.
pub(crate) struct Net {
    /// The point of each corner of its faces, in order.
    pub corners: Vec<usize>,
    place: Vec<DVec3>,
    pub tris: Vec<Tri>,
    /// The sides nothing runs back along.
    pub rim: Vec<(usize, usize)>,
    /// The size of the surface. The triangles are of unit size, so that tolerances mean the same
    /// for a ring and for a stadium.
    pub unit: f64,
}

impl Net {
    pub fn new(mesh: &Mesh, sheet: &Sheet, faces: &[usize]) -> Net {
        let mut number: HashMap<u32, usize> = HashMap::new();
        let mut place: Vec<DVec3> = Vec::new();
        let mut corners = Vec::new();
        let mut tris = Vec::new();
        let mut turn: HashMap<(usize, usize), i32> = HashMap::new();
        for f in faces {
            let from = corners.len();
            for c in mesh.range(*f) {
                let next = place.len();
                let i = *number.entry(sheet.point[c]).or_insert(next);
                if i == next {
                    place.push(mesh.positions()[mesh.corners()[c] as usize].as_dvec3());
                }
                corners.push(i);
            }
            let own = &corners[from..];
            for i in 0..own.len() {
                let (a, b) = (own[i], own[(i + 1) % own.len()]);
                *turn.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
            mesh.triangles_of(*f, |t| tris.push(t.map(|i| own[i])));
        }
        let mut rim: Vec<(usize, usize)> = turn
            .into_iter()
            .filter(|(_, n)| *n != 0)
            .map(|((a, b), n)| if n > 0 { (a, b) } else { (b, a) })
            .collect();
        rim.sort_unstable();
        let (lo, hi) = place
            .iter()
            .fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        let unit = (hi - lo).max_element().max(1e-30);
        let tris = tris
            .into_iter()
            .filter(|p| p[0] != p[1] && p[1] != p[2] && p[2] != p[0])
            .map(|p| laid(p, p.map(|i| place[i] / unit)))
            .collect();
        Net {
            corners,
            place,
            tris,
            rim,
            unit,
        }
    }

    /// How many points there are.
    pub fn len(&self) -> usize {
        self.place.len()
    }

    /// The area of the surface, and the signed one it takes in a map.
    pub fn areas(&self, x: &[DVec2]) -> (f64, f64) {
        let whole = self.tris.iter().map(|t| t.area).sum();
        (whole, self.tris.iter().map(|t| spread(t, x)).sum())
    }

    /// The system that joins triangles again. Points that are `held` are only themselves in it.
    fn joints(&self, held: &[bool]) -> Symmetric {
        let is = |i: u32| held.get(i as usize) == Some(&true);
        let mut all = Vec::with_capacity(self.tris.len() * 12 + self.len());
        for (i, j, w) in ties(&self.tris) {
            for (a, b, w) in [(i, i, w), (j, j, w), (i, j, -w), (j, i, -w)] {
                if !is(a) && !is(b) {
                    all.push((a, b, w));
                }
            }
        }
        all.extend((0..self.len() as u32).map(|i| (i, i, if is(i) { 1.0 } else { HELD })));
        Symmetric::new(self.len(), all)
    }

    /// Evens out the sizes: every triangle turned rigidly, then all joined again, `rounds` times
    /// or until a round takes off less than `enough` of what is left. Points that are `held` stay.
    /// `may` says whether as many triangles may lie turned over as a round would leave.
    pub fn even(
        &self,
        x: &mut Vec<DVec2>,
        held: &[bool],
        by: Option<Vec<u32>>,
        (rounds, enough): (u32, f64),
        may: impl Fn(usize, usize) -> bool,
    ) {
        if rounds == 0 {
            return;
        }
        let m = self.joints(held);
        let by = by.unwrap_or_else(|| order(&m));
        let Some(joint) = Factor::new(&m, by, MOST) else {
            return;
        };
        let is = |i: usize| held.get(i) == Some(&true);
        let whole: f64 = self.tris.iter().map(|t| t.area).sum();
        let mut b = vec![DVec2::ZERO; self.len()];
        let mut last = f64::MAX;
        let mut over = self.turned(x);
        let along = |b: &[DVec2], f: fn(&DVec2) -> f64| b.iter().map(f).collect::<Vec<f64>>();
        for _ in 0..rounds {
            // What holds points no triangle weighs down holds them where they are.
            for (b, x) in b.iter_mut().zip(x.iter()) {
                *b = *x * HELD;
            }
            let mut off = 0.0;
            for t in &self.tris {
                let (r, bad) = rigid(t, x);
                off += bad;
                for i in 0..3 {
                    let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                    let d = r.rotate(t.flat[j] - t.flat[k]) * (t.cot[i] * 0.5);
                    let (j, k) = (t.p[j], t.p[k]);
                    b[j] += d;
                    b[k] -= d;
                    if is(j) != is(k) {
                        let (free, still) = if is(k) { (j, k) } else { (k, j) };
                        b[free] += x[still] * (t.cot[i] * 0.5);
                    }
                }
            }
            if off < whole * 1e-9 || off > last * (1.0 - enough) {
                break;
            }
            last = off;
            for i in (0..x.len()).filter(|i| is(*i)) {
                b[i] = x[i];
            }
            let (one, two) = (
                joint.solve(&along(&b, |p| p.x)),
                joint.solve(&along(&b, |p| p.y)),
            );
            let to: Vec<DVec2> = one.into_iter().zip(two).map(DVec2::from).collect();
            // Only as far as no triangle turns over.
            let step = [1.0, 0.5, 0.25, 0.1].into_iter().find_map(|t| {
                let next: Vec<DVec2> = x.iter().zip(&to).map(|(a, b)| a.lerp(*b, t)).collect();
                let turned = self.turned(&next);
                may(turned, over).then_some((next, turned))
            });
            match step {
                Some(next) => (*x, over) = next,
                None => break,
            }
        }
    }

    /// How many triangles lie turned over.
    fn turned(&self, x: &[DVec2]) -> usize {
        self.tris.iter().filter(|t| spread(t, x) <= 0.0).count()
    }
}

/// The flat place of each corner of these faces, in order, with how far it is off and its area.
fn flatten(mesh: &Mesh, sheet: &Sheet, faces: &[usize], rounds: u32) -> (Vec<DVec2>, f64, f64) {
    let net = Net::new(mesh, sheet, faces);
    let Net {
        place,
        tris,
        rim,
        unit,
        ..
    } = &net;
    let (n, unit) = (net.len(), *unit);
    let normal: DVec3 = faces
        .iter()
        .map(|f| mesh.face_area_vector(*f).as_dvec3())
        .sum();
    let (right, up) = normal
        .try_normalize()
        .unwrap_or(DVec3::Z)
        .any_orthonormal_pair();
    let start: Vec<DVec2> = place
        .iter()
        .map(|p| DVec2::new(p.dot(right), p.dot(up)) / unit)
        .collect();
    let by = order(&net.joints(&[]));
    let mut x = start.clone();
    // Two far points hold the chart: without them it could shrink to nothing.
    let edge = |from: DVec3| {
        rim.iter()
            .map(|e| e.0)
            .max_by(|a, b| {
                let far = |i: usize| place[i].distance_squared(from);
                far(*a).total_cmp(&far(*b))
            })
            .unwrap_or(0)
    };
    let one = edge(place.first().copied().unwrap_or_default());
    let two = edge(place.get(one).copied().unwrap_or_default());
    if one != two && !is_flat(tris, &start) {
        let far = DVec2::new(place[one].distance(place[two]) / unit, 0.0);
        let ends = [(one, DVec2::ZERO), (two, far)];
        if let Some(good) = keep_angles(n, tris, rim, ends, &by) {
            x = good;
        }
    }
    let (whole, covers) = net.areas(&x);
    let s = (whole / covers).sqrt();
    if s.is_finite() && s > 0.0 {
        x.iter_mut().for_each(|p| *p *= s);
    } else {
        x = start;
    }
    // A map without folds stays so. One that has some may trade them for better sizes.
    let over = match net.turned(&x) {
        0 => 0,
        n => n.max(tris.len() / 50),
    };
    net.even(&mut x, &[], Some(by), (rounds, 0.005), |now, _| now <= over);
    let bad = tris.iter().map(|t| stretch(t, &x) * t.area).sum::<f64>();
    (
        net.corners.iter().map(|i| x[*i] * unit).collect(),
        bad * unit * unit,
        whole * unit * unit,
    )
}

/// Whether a map is already a perfect copy.
fn is_flat(tris: &[Tri], x: &[DVec2]) -> bool {
    tris.iter().all(|t| stretch(t, x) < 1e-6)
}

fn laid(p: [usize; 3], at: [DVec3; 3]) -> Tri {
    let (e, f) = (at[1] - at[0], at[2] - at[0]);
    let long = e.length().max(f.length()).max((f - e).length()).max(1e-15);
    let base = e.length().max(long * 1e-3);
    let along = e.normalize_or_zero();
    let foot = f.dot(along);
    // A sliver counts as a little wider than it is: its weights would drown all others.
    let tall = (f - along * foot).length().max(long * 1e-3);
    let flat = [DVec2::ZERO, DVec2::new(base, 0.0), DVec2::new(foot, tall)];
    let cot = [0, 1, 2].map(|i| {
        let (a, b) = (flat[(i + 1) % 3] - flat[i], flat[(i + 2) % 3] - flat[i]);
        a.dot(b) / a.perp_dot(b)
    });
    Tri {
        p,
        flat,
        cot,
        area: base * tall * 0.5,
    }
}

/// The signed area a triangle has in the map.
fn spread(t: &Tri, x: &[DVec2]) -> f64 {
    let [a, b, c] = t.p.map(|i| x[i]);
    (b - a).perp_dot(c - a) * 0.5
}

/// The two columns of the map from the flat triangle to where it is.
fn columns(t: &Tri, x: &[DVec2]) -> (DVec2, DVec2) {
    let [a, b, c] = t.p.map(|i| x[i]);
    let one = (b - a) / t.flat[1].x;
    (one, (c - a - one * t.flat[2].x) / t.flat[2].y)
}

/// The rotation closest to what the map does to a triangle, and how far from it the map is.
fn rigid(t: &Tri, x: &[DVec2]) -> (DVec2, f64) {
    let (u, v) = columns(t, x);
    let r = DVec2::new(u.x + v.y, u.y - v.x)
        .try_normalize()
        .unwrap_or(DVec2::X);
    let off = (u - r).length_squared() + (v - r.perp()).length_squared();
    (r, off * t.area)
}

/// How far lengths are off in a triangle, as a share: the worse of too long and too short.
fn stretch(t: &Tri, x: &[DVec2]) -> f64 {
    let (u, v) = columns(t, x);
    let (sum, half) = (
        (u.length_squared() + v.length_squared()) * 0.5,
        DVec2::new((u.length_squared() - v.length_squared()) * 0.5, u.dot(v)).length(),
    );
    let (long, short) = ((sum + half).sqrt(), (sum - half).max(0.0).sqrt());
    (long.max(1.0 / short.max(0.01)) - 1.0).max(0.0)
}

/// The edges a map comes apart at.
pub fn map_borders(mesh: &Mesh) -> BTreeSet<EdgeKey> {
    let mut first: HashMap<EdgeKey, (Vec2, Vec2)> = HashMap::new();
    let mut out = BTreeSet::new();
    for f in 0..mesh.face_count() {
        let uv = mesh.face_uvs(f);
        if uv.is_empty() {
            break;
        }
        for (i, (a, b)) in ring_edges(mesh.face(f)).enumerate() {
            let (p, q) = (uv[i], uv[(i + 1) % uv.len()]);
            let ends = if a < b { (p, q) } else { (q, p) };
            match first.entry(edge_key(a, b)) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(ends);
                }
                std::collections::hash_map::Entry::Occupied(e) => {
                    let (p, q) = *e.get();
                    if p.distance(ends.0) > 1e-5 || q.distance(ends.1) > 1e-5 {
                        out.insert(edge_key(a, b));
                    }
                }
            }
        }
    }
    out
}
