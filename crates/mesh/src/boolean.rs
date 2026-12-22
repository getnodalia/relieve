// SPDX-License-Identifier: MIT OR Apache-2.0
//! Joining, cutting and crossing solids.
//!
//! Both surfaces are put on one fine grid and cut into flat convex pieces wherever they meet,
//! with exact decisions throughout ([`crate::exact`]). A piece then lies wholly inside, outside
//! or on the other solid, so choosing which to keep is a matter of asking once per group of
//! pieces that touch without crossing the other surface. The pieces that are left of one face are
//! joined again, so what the operation did not touch comes out as it went in.
//!
//! The idea of keeping every corner as three planes, and so every test exact with numbers of a
//! fixed size, is from Campen and Kobbelt, "Exact and Robust (Self-)Intersections for Polygonal
//! Meshes" (2010).

use crate::exact::{Cell, Plane, Point, REACH};
use crate::mesh::{edge_key, valid_ring, EdgeKey, Mesh, MeshError, MAX_CORNERS};
use glam::{DVec3, Vec2, Vec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

/// What to make of two solids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BooleanKind {
    /// Everything in either.
    Union,
    /// The first without the second.
    Difference,
    /// What is in both.
    Intersection,
}

/// Most pieces one triangle may be cut into.
const MOST_PIECES: usize = 200_000;

struct Tri {
    corners: [u32; 3],
    face: u32,
    cells: [Cell; 3],
    plane: Plane,
    /// The planes of its sides, facing in.
    sides: [Plane; 3],
}

impl Tri {
    fn bounds(&self) -> Bounds {
        let mut b = Bounds::NONE;
        for c in &self.cells {
            b.take(DVec3::from_array(c.map(|v| v as f64)));
        }
        b
    }
}

/// A flat convex part of a triangle. `sides[i]` holds the line from `points[i]` to the next and
/// faces in.
#[derive(Clone)]
struct Piece<P> {
    points: Vec<P>,
    sides: Vec<Plane>,
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: DVec3,
    hi: DVec3,
}

impl Bounds {
    const NONE: Bounds = Bounds {
        lo: DVec3::INFINITY,
        hi: DVec3::NEG_INFINITY,
    };

    fn take(&mut self, p: DVec3) {
        self.lo = self.lo.min(p);
        self.hi = self.hi.max(p);
    }

    fn touches(&self, o: &Bounds) -> bool {
        self.lo.cmple(o.hi).all() && o.lo.cmple(self.hi).all()
    }
}

/// Boxes, to ask which touch another.
struct Boxes {
    /// Each node covers a stretch of `order`; its halves are at `2i + 1` and `2i + 2`.
    nodes: Vec<Bounds>,
    order: Vec<u32>,
    boxes: Vec<Bounds>,
}

const LEAF: usize = 4;

impl Boxes {
    fn new(boxes: Vec<Bounds>) -> Boxes {
        let mut order: Vec<u32> = (0..boxes.len() as u32).collect();
        let mut nodes = Vec::new();
        let mut todo = vec![(0, 0, order.len())];
        while let Some((node, from, to)) = todo.pop() {
            let mut all = Bounds::NONE;
            for i in &order[from..to] {
                all.take(boxes[*i as usize].lo);
                all.take(boxes[*i as usize].hi);
            }
            if nodes.len() <= node {
                nodes.resize(node + 1, Bounds::NONE);
            }
            nodes[node] = all;
            if to - from > LEAF {
                let axis = (all.hi - all.lo).max_position();
                let middle = (to - from) / 2;
                let at = |i: &u32| boxes[*i as usize].lo[axis] + boxes[*i as usize].hi[axis];
                order[from..to].select_nth_unstable_by(middle, |a, b| at(a).total_cmp(&at(b)));
                todo.push((2 * node + 1, from, from + middle));
                todo.push((2 * node + 2, from + middle, to));
            }
        }
        Boxes {
            nodes,
            order,
            boxes,
        }
    }

    fn touching(&self, b: &Bounds, mut each: impl FnMut(u32)) {
        let mut todo = vec![(0, 0, self.order.len())];
        while let Some((node, from, to)) = todo.pop() {
            if !self.nodes[node].touches(b) {
                continue;
            }
            if to - from > LEAF {
                let middle = from + (to - from) / 2;
                todo.push((2 * node + 1, from, middle));
                todo.push((2 * node + 2, middle, to));
                continue;
            }
            for i in &self.order[from..to] {
                if self.boxes[*i as usize].touches(b) {
                    each(*i);
                }
            }
        }
    }
}

/// The triangles of `mesh` on the grid. Those with no area there are left out.
fn triangles(mesh: &Mesh, scale: f64) -> Vec<Tri> {
    let on_grid = |v: u32| {
        (mesh.positions()[v as usize].as_dvec3() * scale)
            .round()
            .to_array()
            .map(|c| c as i64)
    };
    mesh.triangles()
        .into_iter()
        .filter_map(|(corners, face)| {
            let [a, b, c] = corners.map(on_grid);
            let plane = Plane::through(a, b, c)?;
            Some(Tri {
                corners,
                face,
                cells: [a, b, c],
                plane,
                sides: [plane.along(a, b), plane.along(b, c), plane.along(c, a)],
            })
        })
        .collect()
}

/// Cuts `piece`, which lies on `on`, along `by`. None if it lies on one side.
fn split(on: &Plane, piece: &Piece<Point>, by: &Plane) -> Option<[Piece<Point>; 2]> {
    let n = piece.points.len();
    let side: Vec<i32> = piece.points.iter().map(|p| by.side(p)).collect();
    if !side.contains(&1) || !side.contains(&-1) {
        return None;
    }
    let mut met = vec![None; n];
    for i in 0..n {
        if side[i] * side[(i + 1) % n] < 0 {
            met[i] = Some(Point::meet(on, &piece.sides[i], by)?);
        }
    }
    let half = |s: i32| {
        let along = if s > 0 { *by } else { by.flipped() };
        let mut out = Piece {
            points: Vec::with_capacity(n + 1),
            sides: Vec::with_capacity(n + 1),
        };
        let mut put = |p: Point, e: Plane| {
            out.points.push(p);
            out.sides.push(e);
        };
        for i in 0..n {
            let (a, b) = (s * side[i], s * side[(i + 1) % n]);
            if a == 0 && b < 0 {
                put(piece.points[i], along);
            } else if a >= 0 {
                put(piece.points[i], piece.sides[i]);
            }
            if let Some(m) = met[i] {
                put(m, if a > 0 { along } else { piece.sides[i] });
            }
        }
        out
    };
    Some([half(1), half(-1)])
}

/// Whether `piece`, or its cut along `by`, may reach into `tri`: some of it is strictly inside
/// each of the triangle's sides, or all of it runs along that side.
fn reaches(on: &Plane, piece: &Piece<Point>, by: Option<&Plane>, tri: &Tri) -> bool {
    let n = piece.points.len();
    let mut ends = Vec::with_capacity(n);
    if let Some(by) = by {
        let side: Vec<i32> = piece.points.iter().map(|p| by.side(p)).collect();
        for i in 0..n {
            if side[i] == 0 {
                ends.push(piece.points[i]);
            } else if side[i] * side[(i + 1) % n] < 0 {
                ends.extend(Point::meet(on, &piece.sides[i], by));
            }
        }
    }
    let ends = if by.is_some() { &ends } else { &piece.points };
    tri.sides.iter().all(|s| {
        let sides = ends.iter().map(|p| s.side(p));
        let (mut within, mut along) = (false, true);
        for v in sides {
            within |= v > 0;
            along &= v == 0;
        }
        within || along
    })
}

/// Cuts `tri` wherever one of `others` crosses it or lies on it. The cuts may go on a little
/// beyond the crossing, which does no harm: the pieces are joined again.
fn cut(tri: &Tri, others: &[&Tri]) -> Option<Vec<Piece<Point>>> {
    let on = &tri.plane;
    let mut pieces = vec![Piece {
        points: tri.cells.map(Point::on_grid).to_vec(),
        sides: tri.sides.to_vec(),
    }];
    for o in others {
        let side = o.cells.map(|c| on.side_of_cell(c));
        let flat = side == [0; 3];
        if !flat && (side.iter().all(|s| *s > 0) || side.iter().all(|s| *s < 0)) {
            continue;
        }
        let mut next = Vec::with_capacity(pieces.len() + 2);
        for p in pieces {
            if !flat {
                match reaches(on, &p, Some(&o.plane), o)
                    .then(|| split(on, &p, &o.plane))
                    .flatten()
                {
                    Some(two) => next.extend(two),
                    None => next.push(p),
                }
                continue;
            }
            if !reaches(on, &p, None, o) {
                next.push(p);
                continue;
            }
            let mut inner = p;
            for s in &o.sides {
                if let Some([within, without]) = split(on, &inner, s) {
                    next.push(without);
                    inner = within;
                }
            }
            next.push(inner);
        }
        pieces = next;
        if pieces.len() > MOST_PIECES {
            return None;
        }
    }
    Some(pieces)
}

/// Every different point, once.
#[derive(Default)]
struct Pool {
    points: Vec<Point>,
    near: HashMap<[i64; 3], Vec<u32>>,
}

impl Pool {
    /// The number of this point. Floating point puts it well within `ROOM` of where it is.
    fn put(&mut self, p: Point) -> u32 {
        const ROOM: f64 = 1e-4;
        const CELLS: f64 = 256.0;
        let place = |v: DVec3| (v * CELLS).floor().to_array().map(|c| c as i64);
        let (lo, hi) = (
            place(p.near - DVec3::splat(ROOM)),
            place(p.near + DVec3::splat(ROOM)),
        );
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    for i in self.near.get(&[x, y, z]).into_iter().flatten() {
                        let q = &self.points[*i as usize];
                        if (q.near - p.near).abs().max_element() < ROOM && p.same(q) {
                            return *i;
                        }
                    }
                }
            }
        }
        let i = self.points.len() as u32;
        self.near.entry(place(p.near)).or_default().push(i);
        self.points.push(p);
        i
    }
}

/// Where a piece is, seen from the other solid.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Outside,
    Inside,
    /// On its surface, facing the same way or not.
    On {
        same: bool,
    },
}

/// How a piece touches the other surface.
#[derive(Default)]
struct Touch {
    /// Whether it lies on it, and if so whether it faces the same way.
    flat: Option<bool>,
    /// Which of its sides are on it.
    sides: Vec<EdgeKey>,
    /// Whether it leaves it to the inside, where one of those sides tells.
    inside: Option<bool>,
}

/// Whether a piece whose side `e` lies on the triangles `met` goes into the solid from there.
fn beside(met: &[(usize, &Tri)], e: [u32; 2], ring: &[u32], points: &[Point]) -> Option<bool> {
    // The piece is flat and convex, so all of it is on the side that one point off the plane is.
    let side = |t: &Tri| {
        let mut sides = ring.iter().map(|v| t.plane.side(&points[*v as usize]));
        sides.find(|s| *s != 0).unwrap_or(0)
    };
    match met {
        [(_, t)] => {
            let edge = |s: &Plane| e.iter().all(|v| s.side(&points[*v as usize]) == 0);
            let s = side(t);
            // On the rim of a triangle its neighbour has a say, and here there is none.
            (s != 0 && !t.sides.iter().any(edge)).then_some(s < 0)
        }
        [(_, a), (_, b)] => {
            let (x, y) = (side(a), side(b));
            let bend = b.cells.map(|c| a.plane.side_of_cell(c));
            if bend.contains(&1) {
                Some(x < 0 || y < 0)
            } else if bend.contains(&-1) {
                Some(x < 0 && y < 0)
            } else {
                (x != 0).then_some(x < 0)
            }
        }
        _ => None,
    }
}

/// One of the two solids, in pieces.
struct Side {
    tris: Vec<Tri>,
    /// The triangles of the other solid that are near each of these.
    near: Vec<Vec<u32>>,
    pieces: Vec<Piece<u32>>,
    /// The triangle each piece is of.
    of: Vec<u32>,
}

fn sums(points: &[Point], ring: &[u32]) -> (DVec3, DVec3) {
    let at = |i: usize| points[ring[i % ring.len()] as usize].near;
    let middle = (0..ring.len()).map(at).sum::<DVec3>() / ring.len().max(1) as f64;
    let area = (0..ring.len())
        .map(|i| (at(i) - middle).cross(at(i + 1) - middle))
        .sum::<DVec3>();
    (middle, area)
}

/// How many times the surface goes round `p`.
fn winding(tris: &[Tri], p: DVec3) -> f64 {
    let sum: f64 = tris
        .par_iter()
        .with_min_len(2048)
        .map(|t| {
            let [a, b, c] = t.cells.map(|c| DVec3::from_array(c.map(|v| v as f64)) - p);
            let (x, y, z) = (a.length(), b.length(), c.length());
            let below = x * y * z + a.dot(b) * z + b.dot(c) * x + c.dot(a) * y;
            2.0 * a.dot(b.cross(c)).atan2(below)
        })
        .sum();
    sum / (4.0 * std::f64::consts::PI)
}

struct Groups(Vec<u32>);

impl Groups {
    fn new(n: usize) -> Groups {
        Groups((0..n as u32).collect())
    }

    fn find(&mut self, mut i: u32) -> u32 {
        while self.0[i as usize] != i {
            let up = self.0[self.0[i as usize] as usize];
            self.0[i as usize] = up;
            i = up;
        }
        i
    }

    fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[b as usize] = a;
    }
}

impl Side {
    /// Cuts every triangle where the other solid meets it.
    fn new(
        tris: Vec<Tri>,
        spots: &[u32],
        others: &[Tri],
        tree: &Boxes,
        pool: &mut Pool,
    ) -> Result<Side, MeshError> {
        let (near, cuts): (Vec<Vec<u32>>, Vec<Option<Vec<_>>>) = tris
            .par_iter()
            .map(|t| {
                let mut near = Vec::new();
                tree.touching(&t.bounds(), |i| near.push(i));
                near.sort_unstable();
                let there: Vec<&Tri> = near.iter().map(|i| &others[*i as usize]).collect();
                let pieces = cut(t, &there);
                (near, pieces)
            })
            .unzip();
        let (mut pieces, mut of) = (Vec::new(), Vec::new());
        for (i, c) in cuts.into_iter().enumerate() {
            if near[i].is_empty() {
                pieces.push(Piece {
                    points: tris[i].corners.map(|v| spots[v as usize]).to_vec(),
                    sides: tris[i].sides.to_vec(),
                });
                of.push(i as u32);
                continue;
            }
            for p in c.ok_or(MeshError::TooBig)? {
                pieces.push(Piece {
                    points: p.points.into_iter().map(|q| pool.put(q)).collect(),
                    sides: p.sides,
                });
                of.push(i as u32);
            }
        }
        if pieces.len() > MAX_CORNERS / 3 {
            return Err(MeshError::TooBig);
        }
        Ok(Side {
            tris,
            near,
            pieces,
            of,
        })
    }

    /// Gives every piece the points of others that lie along its sides, so that neighbours share
    /// all of theirs.
    fn stitch(&mut self, points: &[Point], which: &[u32], tree: &Boxes) {
        let (tris, of) = (&self.tris, &self.of);
        self.pieces.par_iter_mut().enumerate().for_each(|(i, p)| {
            let t = of[i] as usize;
            let n = p.points.len();
            let mut ring = Vec::with_capacity(n);
            for k in 0..n {
                let (a, b) = (p.points[k], p.points[(k + 1) % n]);
                ring.push(a);
                let (from, to) = (points[a as usize].near, points[b as usize].near);
                let along = (to - from).normalize_or_zero();
                let mut room = Bounds::NONE;
                for q in [from, to] {
                    room.take(q - DVec3::splat(1e-3));
                    room.take(q + DVec3::splat(1e-3));
                }
                let mut between = Vec::new();
                tree.touching(&room, |i| {
                    let v = which[i as usize];
                    let q = &points[v as usize];
                    let off = q.near - from;
                    if (off - along * off.dot(along)).abs().max_element() < 1e-3
                        && p.sides[(k + n - 1) % n].side(q) > 0
                        && p.sides[(k + 1) % n].side(q) > 0
                        && p.sides[k].side(q) == 0
                        && tris[t].plane.side(q) == 0
                    {
                        between.push((off.dot(along), v));
                    }
                });
                between.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                ring.extend(between.into_iter().map(|b| b.1));
            }
            p.points = ring;
        });
    }

    /// Where each piece is, seen from the other solid.
    fn places(&self, others: &[Tri], points: &[Point]) -> Vec<Place> {
        let holds = |t: &Tri, v: &[u32]| {
            v.iter().all(|v| {
                let p = &points[*v as usize];
                t.plane.side(p) == 0 && t.sides.iter().all(|s| s.side(p) >= 0)
            })
        };
        let touching: Vec<Touch> = self
            .pieces
            .par_iter()
            .enumerate()
            .map(|(i, p)| {
                let own = &self.tris[self.of[i] as usize];
                let near = &self.near[self.of[i] as usize];
                let mut touch = Touch::default();
                let mut met: Vec<(usize, &Tri)> = Vec::new();
                for t in near.iter().map(|t| &others[*t as usize]) {
                    let on = |v: &u32| t.plane.side(&points[*v as usize]) == 0;
                    if p.points.iter().filter(|v| on(v)).nth(1).is_none() {
                        continue;
                    }
                    if holds(t, &p.points) {
                        touch.flat = Some(t.plane.normal().dot(own.plane.normal()) > 0.0);
                    }
                    for k in 0..p.points.len() {
                        let e = [p.points[k], p.points[(k + 1) % p.points.len()]];
                        if holds(t, &e) {
                            met.push((k, t));
                        }
                    }
                }
                met.sort_by_key(|m| m.0);
                for m in met.chunk_by(|a, b| a.0 == b.0) {
                    let k = m[0].0;
                    let e = [p.points[k], p.points[(k + 1) % p.points.len()]];
                    touch.sides.push(edge_key(e[0], e[1]));
                    touch.inside = touch.inside.or_else(|| beside(m, e, &p.points, points));
                }
                touch
            })
            .collect();
        let mut across: HashMap<EdgeKey, Option<u32>> = HashMap::new();
        for e in touching.iter().flat_map(|t| &t.sides) {
            across.insert(*e, None);
        }
        let mut groups = Groups::new(self.pieces.len());
        for (i, p) in self.pieces.iter().enumerate() {
            for k in 0..p.points.len() {
                let e = edge_key(p.points[k], p.points[(k + 1) % p.points.len()]);
                match across.entry(e) {
                    Entry::Vacant(v) => {
                        v.insert(Some(i as u32));
                    }
                    Entry::Occupied(o) => {
                        if let Some(j) = o.get() {
                            groups.join(*j, i as u32);
                        }
                    }
                }
            }
        }
        // The largest piece of a group answers for all of it: far from the other surface there is
        // no doubt. In a group of slivers, one that touches the other surface knows its side.
        let mut spokesman: HashMap<u32, (f64, DVec3, Option<bool>)> = HashMap::new();
        for (i, p) in self.pieces.iter().enumerate() {
            if touching[i].flat.is_none() {
                let (middle, area) = sums(points, &p.points);
                let best = spokesman
                    .entry(groups.find(i as u32))
                    .or_insert((-1.0, middle, None));
                if area.length_squared() > best.0 {
                    (best.0, best.1) = (area.length_squared(), middle);
                }
                best.2 = best.2.or(touching[i].inside);
            }
        }
        const SLIVERS: f64 = 100.0 * REACH * REACH;
        let inside: HashMap<u32, bool> = spokesman
            .into_iter()
            .map(|(g, (area, p, side))| match side {
                Some(side) if area < SLIVERS => (g, side),
                _ => (g, winding(others, p) > 0.5),
            })
            .collect();
        (0..self.pieces.len())
            .map(|i| match touching[i].flat {
                Some(same) => Place::On { same },
                None if inside.get(&groups.find(i as u32)) == Some(&true) => Place::Inside,
                None => Place::Outside,
            })
            .collect()
    }
}

/// Joins two rings that share one stretch of side, if what comes out is one ring that touches
/// itself nowhere.
fn joined(a: &[u32], b: &[u32]) -> Option<Vec<u32>> {
    let (n, m) = (a.len(), b.len());
    let place: HashMap<u32, usize> = b.iter().enumerate().map(|(i, v)| (*v, i)).collect();
    let shared = |i: usize| {
        let (u, v) = (a[i % n], a[(i + 1) % n]);
        place.get(&v).is_some_and(|k| b[(k + 1) % m] == u)
    };
    let first = (0..n).find(|i| shared(*i) && !shared(i + n - 1))?;
    let run = (0..n).take_while(|k| shared(first + k)).count();
    let common = a.iter().filter(|v| place.contains_key(v)).count();
    if common != run + 1 || run + 1 > m || run >= n {
        return None;
    }
    // On from where the stretch ends, round to where it starts, then through the other ring.
    let mut out: Vec<u32> = (0..=n - run).map(|k| a[(first + run + k) % n]).collect();
    let start = *place.get(&a[first % n])?;
    out.extend((1..m - run).map(|k| b[(start + k) % m]));
    (out.len() >= 3).then_some(out)
}

/// Joins what is left of one face into as few rings as it takes.
fn rejoin(mut rings: Vec<Vec<u32>>, points: &[Point]) -> Vec<Vec<u32>> {
    if rings.len() < 2 {
        return rings;
    }
    let mut groups = Groups::new(rings.len());
    loop {
        let mut owner = HashMap::new();
        for (i, r) in rings.iter().enumerate() {
            for k in 0..r.len() {
                owner.insert((r[k], r[(k + 1) % r.len()]), i as u32);
            }
        }
        let mut seams: Vec<(f64, u32, u32, u32, u32)> = owner
            .iter()
            .filter(|((u, v), _)| u < v)
            .filter_map(|((u, v), i)| {
                let j = *owner.get(&(*v, *u))?;
                let long = points[*u as usize].near - points[*v as usize].near;
                (*i != j).then_some((long.length_squared(), *u, *v, *i, j))
            })
            .collect();
        seams.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut changed = false;
        for (_, _, _, i, j) in seams {
            let (i, j) = (groups.find(i), groups.find(j));
            if i == j {
                continue;
            }
            if let Some(r) = joined(&rings[i as usize], &rings[j as usize]) {
                groups.join(i, j);
                rings[i as usize] = r;
                rings[j as usize].clear();
                changed = true;
            }
        }
        if !changed {
            rings.retain(|r| !r.is_empty());
            return rings;
        }
    }
}

/// A face of the result.
struct Kept {
    ring: Vec<u32>,
    second: bool,
    face: u32,
}

/// Takes out points that only two faces share and that turn nowhere: the marks the cutting left.
fn tidy(kept: &mut [Kept], points: &[Point], fixed: &[bool]) {
    let mut beside: Vec<Vec<u32>> = vec![Vec::new(); points.len()];
    for k in kept.iter() {
        let n = k.ring.len();
        for i in 0..n {
            for w in [k.ring[(i + n - 1) % n], k.ring[(i + 1) % n]] {
                let b = &mut beside[k.ring[i] as usize];
                if !b.contains(&w) && b.len() < 3 {
                    b.push(w);
                }
            }
        }
    }
    let mut left: Vec<usize> = kept.iter().map(|k| k.ring.len()).collect();
    let mut faces: Vec<Vec<u32>> = vec![Vec::new(); points.len()];
    for (i, k) in kept.iter().enumerate() {
        for v in &k.ring {
            faces[*v as usize].push(i as u32);
        }
    }
    let mut gone = vec![false; points.len()];
    for v in 0..points.len() {
        let [a, b] = beside[v][..] else { continue };
        if fixed[v] || faces[v].iter().any(|f| left[*f as usize] < 4) {
            continue;
        }
        let at = |i: u32| points[i as usize].near;
        let (here, from, to) = (at(v as u32), at(a), at(b));
        let along = (to - from).normalize_or_zero();
        let off = here - from;
        if along == DVec3::ZERO
            || (off - along * off.dot(along)).length() > 1e-3
            || beside[a as usize].contains(&b)
        {
            continue;
        }
        for (x, y) in [(a, b), (b, a)] {
            for w in &mut beside[x as usize] {
                if *w == v as u32 {
                    *w = y;
                }
            }
        }
        for f in &faces[v] {
            left[*f as usize] -= 1;
        }
        gone[v] = true;
    }
    for k in kept {
        k.ring.retain(|v| !gone[*v as usize]);
    }
}

/// Whether every side of every face is met by one that runs the other way, so that the surface
/// parts inside from outside. Solids that touch along an edge pass.
pub(crate) fn is_solid(mesh: &Mesh) -> bool {
    let mut open: HashMap<EdgeKey, i32> = HashMap::with_capacity(mesh.corner_count() / 2);
    for f in 0..mesh.face_count() {
        let ring = mesh.face(f);
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            *open.entry(edge_key(a, b)).or_default() += if a < b { 1 } else { -1 };
        }
    }
    open.values().all(|v| *v == 0)
}

/// The vertices of the triangles of `mesh` that are not in `tris`.
fn thin(mesh: &Mesh, tris: &[Tri]) -> Vec<u32> {
    let all = mesh.triangles();
    let mut there = tris.iter().map(|t| (t.corners, t.face)).peekable();
    let mut out = Vec::new();
    if all.len() > tris.len() {
        for t in all {
            if there.next_if_eq(&t).is_none() {
                out.extend(t.0);
            }
        }
    }
    out
}

/// The union, difference or intersection of two solids. Both must be closed; the materials of `b`
/// are taken as they are.
pub fn boolean(a: &Mesh, b: &Mesh, kind: BooleanKind) -> Result<Mesh, MeshError> {
    for m in [a, b] {
        if m.is_empty() || !is_solid(m) {
            return Err(MeshError::Selection(
                "both must be closed solids, without holes in their surface",
            ));
        }
    }
    let far = [a, b]
        .iter()
        .flat_map(|m| m.positions())
        .fold(0.0f32, |f, p| f.max(p.abs().max_element())) as f64;
    // A power of two, so that round numbers stay exactly where they are.
    let scale = (REACH / far.max(1e-30)).log2().floor().exp2();
    let first = triangles(a, scale);
    let second = triangles(b, scale);
    if first.is_empty() || second.is_empty() {
        return Err(MeshError::Selection("one of them is flat"));
    }
    let boxes = |t: &[Tri]| Boxes::new(t.iter().map(Tri::bounds).collect());
    let (tree_a, tree_b) = (boxes(&first), boxes(&second));

    let mut pool = Pool::default();
    // The points that were vertices, and of which of the two.
    let mut was: Vec<[Option<u32>; 2]> = Vec::new();
    // The point of each vertex.
    let mut spots = [a, b].map(|m| vec![u32::MAX; m.vertex_count()]);
    for (m, tris) in [&first, &second].into_iter().enumerate() {
        for t in tris {
            for (v, c) in t.corners.iter().zip(&t.cells) {
                let known = &mut spots[m][*v as usize];
                if *known == u32::MAX {
                    *known = pool.put(Point::on_grid(*c));
                    let i = *known as usize;
                    if was.len() <= i {
                        was.resize(i + 1, [None; 2]);
                    }
                    was[i][m].get_or_insert(*v);
                }
            }
        }
    }
    let mut sides = [
        Side::new(first, &spots[0], &second, &tree_b, &mut pool)?,
        Side {
            tris: second,
            near: Vec::new(),
            pieces: Vec::new(),
            of: Vec::new(),
        },
    ];
    let second = std::mem::take(&mut sides[1].tris);
    sides[1] = Side::new(second, &spots[1], &sides[0].tris, &tree_a, &mut pool)?;
    let points = pool.points;
    was.resize(points.len(), [None; 2]);

    let mut met = vec![false; points.len()];
    for s in &sides {
        for (p, t) in s.pieces.iter().zip(&s.of) {
            if !s.near[*t as usize].is_empty() {
                for v in &p.points {
                    met[*v as usize] = true;
                }
            }
        }
    }
    for (m, s) in sides.iter_mut().enumerate() {
        // Away from the cuts whole sides meet at their vertices already. The exception is a
        // triangle too thin for the grid, which was left out.
        let mut loose = met.clone();
        for v in thin(if m == 0 { a } else { b }, &s.tris) {
            if let Some(l) = spots[m]
                .get(v as usize)
                .and_then(|i| loose.get_mut(*i as usize))
            {
                *l = true;
            }
        }
        let which: Vec<u32> = (0..points.len() as u32)
            .filter(|i| loose[*i as usize])
            .collect();
        let at = |i: &u32| Bounds {
            lo: points[*i as usize].near,
            hi: points[*i as usize].near,
        };
        let tree = Boxes::new(which.iter().map(at).collect());
        s.stitch(&points, &which, &tree);
    }

    let mut kept: Vec<Kept> = Vec::new();
    let mut fixed = vec![false; points.len()];
    // The triangle a corner of a face is in, to read its place in the picture there.
    let mut within: HashMap<(bool, u32, u32), u32> = HashMap::new();
    for (m, s) in sides.iter().enumerate() {
        let second = m == 1;
        let others = &sides[1 - m].tris;
        let mut left: HashMap<u32, Vec<Vec<u32>>> = HashMap::new();
        for (i, place) in s.places(others, &points).into_iter().enumerate() {
            let stays = match (kind, place) {
                (BooleanKind::Union, Place::Outside) => true,
                (BooleanKind::Union, Place::On { same }) => !second && same,
                (BooleanKind::Difference, Place::Outside) => !second,
                (BooleanKind::Difference, Place::Inside) => second,
                (BooleanKind::Difference, Place::On { same }) => !second && !same,
                (BooleanKind::Intersection, Place::Inside) => true,
                (BooleanKind::Intersection, Place::On { same }) => !second && same,
                _ => false,
            };
            if stays {
                let face = s.tris[s.of[i] as usize].face;
                for v in &s.pieces[i].points {
                    within.entry((second, face, *v)).or_insert(s.of[i]);
                }
                left.entry(face)
                    .or_default()
                    .push(s.pieces[i].points.clone());
            }
        }
        let mut left: Vec<_> = left.into_iter().collect();
        left.sort_unstable_by_key(|l| l.0);
        let rejoined: Vec<_> = left
            .into_par_iter()
            .map(|(face, rings)| (face, rejoin(rings, &points)))
            .collect();
        for (face, rings) in rejoined {
            for ring in rings {
                for v in &ring {
                    fixed[*v as usize] |= was[*v as usize][m].is_some();
                }
                kept.push(Kept { ring, second, face });
            }
        }
    }
    tidy(&mut kept, &points, &fixed);
    build([a, b], &sides, kind, kept, &points, &was, &within, scale)
}

fn build(
    meshes: [&Mesh; 2],
    sides: &[Side; 2],
    kind: BooleanKind,
    kept: Vec<Kept>,
    points: &[Point],
    was: &[[Option<u32>; 2]],
    within: &HashMap<(bool, u32, u32), u32>,
    scale: f64,
) -> Result<Mesh, MeshError> {
    let mut out = Mesh::new();
    let mut number: HashMap<u32, u32> = HashMap::new();
    let mut there: HashMap<[u32; 3], u32> = HashMap::new();
    let pictured = meshes.iter().any(|m| m.has_uvs());
    for k in kept {
        let m = usize::from(k.second);
        let mut ring: Vec<(u32, Vec2)> = Vec::with_capacity(k.ring.len());
        for v in &k.ring {
            let n = *number.entry(*v).or_insert_with(|| {
                let p: Vec3 = match was[*v as usize] {
                    [Some(i), _] => meshes[0].positions()[i as usize],
                    [_, Some(i)] => meshes[1].positions()[i as usize],
                    _ => (points[*v as usize].near / scale).as_vec3(),
                };
                *there
                    .entry((p + 0.0).to_array().map(f32::to_bits))
                    .or_insert_with(|| out.push_vertex(p))
            });
            let uv = within
                .get(&(k.second, k.face, *v))
                .filter(|_| meshes[m].has_uvs())
                .map_or(Vec2::ZERO, |t| {
                    let t = &sides[m].tris[*t as usize];
                    picture_at(meshes[m], t, points[*v as usize].near)
                });
            ring.push((n, uv));
        }
        if k.second && kind == BooleanKind::Difference {
            ring.reverse();
        }
        let f = k.face as usize;
        let (slot, smooth) = (meshes[m].material(f), meshes[m].is_smooth(f));
        // Points nearer than the numbers can tell apart have become one, so the ring may touch
        // itself: it falls into loops, and what has two corners left has no area.
        let mut put = |ring: Vec<(u32, Vec2)>| {
            let (verts, uvs): (Vec<u32>, Vec<Vec2>) = ring.into_iter().unzip();
            if valid_ring(&verts) {
                out.push_face(&verts, if pictured { &uvs } else { &[] }, slot, smooth);
            }
        };
        let mut walk: Vec<(u32, Vec2)> = Vec::with_capacity(ring.len());
        let mut place: HashMap<u32, usize> = HashMap::with_capacity(ring.len());
        for c in ring {
            if let Some(at) = place.get(&c.0).copied() {
                let round = walk.split_off(at);
                for w in &round {
                    place.remove(&w.0);
                }
                put(round);
            }
            place.insert(c.0, walk.len());
            walk.push(c);
        }
        put(walk);
    }
    if !close(&mut out, 1e-6 / scale * REACH) {
        return Err(MeshError::Selection(
            "one of them passes through itself, so its inside cannot be told from its outside",
        ));
    }
    out.compact();
    out.check()?;
    Ok(out)
}

/// Closes the slits that are left where a solid passes through itself by less than numbers can
/// tell, as bent faces do when they are cut into triangles. False if there is a gap wider than
/// `room`.
fn close(mesh: &mut Mesh, room: f64) -> bool {
    // How often each side is met one way more than the other, and a face that has it.
    let mut open: BTreeMap<EdgeKey, (i32, usize, usize)> = BTreeMap::new();
    for f in 0..mesh.face_count() {
        let ring = mesh.face(f);
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            open.entry(edge_key(a, b)).or_insert((0, f, i)).0 += if a < b { 1 } else { -1 };
        }
    }
    // From each point, where the missing sides go.
    let mut ways: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut like: HashMap<u32, (usize, usize)> = HashMap::new();
    for ((a, b), (n, f, i)) in open {
        for _ in 0..n.unsigned_abs() {
            let (from, to) = if n > 0 { (b, a) } else { (a, b) };
            ways.entry(from).or_default().push(to);
        }
        if n != 0 {
            let ring = mesh.face(f);
            for i in [i, (i + 1) % ring.len()] {
                like.insert(ring[i], (f, i));
            }
        }
    }
    while let Some((start, _)) = ways.first_key_value() {
        // As many sides come to a point as leave it, so a walk always ends in a loop.
        let mut walk = vec![*start];
        while let Some(next) = walk.last().and_then(|v| ways.get_mut(v)).and_then(Vec::pop) {
            let Some(at) = walk.iter().position(|v| *v == next) else {
                walk.push(next);
                continue;
            };
            let ring = walk.split_off(at);
            walk.push(next);
            let place = |v: &u32| mesh.positions()[*v as usize].as_dvec3();
            let middle = ring.iter().map(place).sum::<DVec3>() / ring.len() as f64;
            let (mut long, mut area) = (0.0f64, DVec3::ZERO);
            for k in 0..ring.len() {
                let (p, q) = (place(&ring[k]), place(&ring[(k + 1) % ring.len()]));
                long = long.max(p.distance(q));
                area += (p - middle).cross(q - middle);
            }
            if area.length() > room * long {
                return false;
            }
            let (f, _) = like.get(&ring[0]).copied().unwrap_or_default();
            let (slot, smooth) = (mesh.material(f), mesh.is_smooth(f));
            let uv = |v: &u32| like.get(v).and_then(|(f, i)| mesh.face_uvs(*f).get(*i));
            let uvs: Vec<Vec2> = ring.iter().filter_map(uv).copied().collect();
            mesh.push_face(&ring, &uvs, slot, smooth);
        }
        ways.retain(|_, w| !w.is_empty());
    }
    is_solid(mesh)
}

/// The place in the picture of a point of a triangle.
fn picture_at(mesh: &Mesh, t: &Tri, p: DVec3) -> Vec2 {
    let face = mesh.face(t.face as usize);
    let uvs = mesh.face_uvs(t.face as usize);
    let uv = t.corners.map(|v| {
        let i = face.iter().position(|w| *w == v);
        i.and_then(|i| uvs.get(i)).copied().unwrap_or_default()
    });
    let [a, b, c] = t.cells.map(|c| DVec3::from_array(c.map(|v| v as f64)));
    let n = (b - a).cross(c - a);
    let whole = n.length_squared();
    let v = (p - a).cross(c - a).dot(n) / whole;
    let w = (b - a).cross(p - a).dot(n) / whole;
    let at = uv[0].as_dvec2() * (1.0 - v - w) + uv[1].as_dvec2() * v + uv[2].as_dvec2() * w;
    at.as_vec2()
}
