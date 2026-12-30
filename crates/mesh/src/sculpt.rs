// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sculpting: brushes that push and pull the surface under them along a stroke.
//!
//! A [`Sculptor`] keeps what every touch needs (who is next to whom, normals, where each vertex
//! is) so that a stroke can go on point by point. Its touches are spaced by the brush's radius,
//! not by how many points a stroke comes in, so the same line gives the same shape however fast
//! it was drawn.

use crate::fans::Fans;
use crate::mesh::{Mesh, MeshError};
use glam::{Mat4, Vec3};

/// What a brush does to the surface under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brush {
    /// Raises it along the way it faces there as a whole.
    Draw,
    /// Lays flat strips on it, filling the hollows first.
    Clay,
    /// Swells it, each point along its own normal.
    Inflate,
    /// Evens it out.
    Smooth,
    /// Presses it to a plane.
    Flatten,
    /// Draws it together towards the middle of the stroke.
    Pinch,
    /// Cuts a groove and draws its sides together.
    Crease,
    /// Takes hold of it and moves it along.
    Grab,
}

/// How a stroke is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// What it does.
    pub brush: Brush,
    /// How far around the pointer it reaches, in the space of the points.
    pub radius: f32,
    /// How much it does, from 0 to 1.
    pub strength: f32,
    /// Does the opposite: lowers, shrinks, spreads.
    pub invert: bool,
    /// Does the same on the other side of the mesh, along its own X, Y and Z.
    pub mirror: [bool; 3],
}

/// Between two touches, in radii.
const STEP: f32 = 0.12;
/// Most touches in a stroke.
const MOST: usize = 100_000;

/// A mesh being sculpted.
#[derive(Clone, Debug)]
pub struct Sculptor {
    how: Stroke,
    /// From the mesh to the space of the points, and back.
    place: Mat4,
    back: Mat4,
    /// Where each vertex is, in the space of the points.
    at: Vec<Vec3>,
    normals: Vec<Vec3>,
    fans: Fans,
    /// Who is next to each vertex; on a border, only those along it.
    near: Vec<u32>,
    near_from: Vec<u32>,
    /// −1 when the place turns the mesh inside out.
    side: f32,
    /// Vertices moved since the stroke began, and whether each is among them.
    moved: Vec<u32>,
    is_moved: Vec<bool>,
    /// The last point of the stroke, and how far the last touch is behind it.
    last: Option<Vec3>,
    since: f32,
    touches: usize,
    /// What a grab took hold of: where from, and for each vertex where it was and how each side
    /// moves it.
    held: Option<(Vec3, Vec<Held>)>,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    vertex: u32,
    was: Vec3,
    /// How much it takes of the pull on each side.
    share: [f32; 8],
}

/// Full in the middle, nothing at the rim, and soft at both.
fn fall(d2: f32, r2: f32) -> f32 {
    let t = (1.0 - d2 / r2).max(0.0);
    t * t
}

impl Stroke {
    /// Whether it can be made at all.
    pub fn check(&self) -> Result<(), MeshError> {
        if !(self.radius.is_finite() && self.radius > 0.0) {
            return Err(MeshError::Parameter("the brush needs a radius above 0"));
        }
        if !(0.0..=1.0).contains(&self.strength) {
            return Err(MeshError::Parameter("the strength goes from 0 to 1"));
        }
        Ok(())
    }

    /// The sides it works on, as signs along the mesh's own axes. The first is the stroke itself.
    fn sides(&self) -> impl Iterator<Item = (usize, Vec3)> + '_ {
        (0..8usize)
            .filter(|i| (0..3).all(|a| i >> a & 1 == 0 || self.mirror[a]))
            .map(|i| {
                let s = |a: usize| if i >> a & 1 == 1 { -1.0 } else { 1.0 };
                (i, Vec3::new(s(0), s(1), s(2)))
            })
    }
}

impl Sculptor {
    /// Gets ready to sculpt `mesh`, which stands at `place` in the space of the points.
    pub fn new(mesh: &Mesh, place: Mat4, how: Stroke) -> Result<Sculptor, MeshError> {
        how.check()?;
        let back = place.inverse();
        if !place.is_finite() || !back.is_finite() {
            return Err(MeshError::Selection("the object has no size to work on"));
        }
        let at: Vec<Vec3> = mesh
            .positions()
            .iter()
            .map(|p| place.transform_point3(*p))
            .collect();
        if at.iter().any(|p| !p.is_finite()) {
            return Err(MeshError::Selection("the object is too large to work on"));
        }
        let fans = Fans::new(mesh, |_| true);
        let (near, near_from) = neighbours(mesh, &fans);
        let n = at.len();
        let mut s = Sculptor {
            how,
            place,
            back,
            at,
            normals: vec![Vec3::ZERO; n],
            fans,
            near,
            near_from,
            side: if place.determinant() < 0.0 { -1.0 } else { 1.0 },
            moved: Vec::new(),
            is_moved: vec![false; n],
            last: None,
            since: 0.0,
            touches: 0,
            held: None,
        };
        for v in 0..n as u32 {
            s.normals[v as usize] = s.normal(mesh, v);
        }
        Ok(s)
    }

    /// Starts another stroke on the mesh as it is now.
    pub fn again(&mut self, how: Stroke) -> Result<(), MeshError> {
        how.check()?;
        self.how = how;
        for v in self.moved.drain(..) {
            self.is_moved[v as usize] = false;
        }
        (self.last, self.since, self.touches, self.held) = (None, 0.0, 0, None);
        Ok(())
    }

    /// Goes on to the next point of the stroke, or lifts the brush. `mesh` is the one it was made
    /// for, or any with the same faces.
    pub fn go(&mut self, mesh: &Mesh, to: Option<Vec3>) -> Result<(), MeshError> {
        let Some(to) = to else {
            if self.how.brush != Brush::Grab {
                self.last = None;
            }
            return Ok(());
        };
        if !to.is_finite() {
            return Err(MeshError::Parameter("a point of the stroke is not finite"));
        }
        if self.how.brush == Brush::Grab {
            self.pull(mesh, to);
            return Ok(());
        }
        let Some(from) = self.last.replace(to) else {
            self.since = 0.0;
            return self.touch(mesh, to);
        };
        let step = self.how.radius * STEP;
        let long = from.distance(to);
        if !long.is_finite() || long / step > MOST as f32 {
            return Err(MeshError::Parameter(
                "the stroke is too long for so small a brush",
            ));
        }
        let mut next = step - self.since;
        while next <= long {
            self.touch(mesh, from.lerp(to, next / long.max(f32::MIN_POSITIVE)))?;
            next += step;
        }
        self.since = long - (next - step);
        Ok(())
    }

    /// The mesh as it is now: `mesh` with its vertices where the strokes left them.
    pub fn mesh(&self, mesh: &Mesh) -> Mesh {
        let mut out = mesh.clone();
        out.normals.clear();
        for v in &self.moved {
            let p = self.back.transform_point3(self.at[*v as usize]);
            if let Some(q) = out.positions.get_mut(*v as usize).filter(|_| p.is_finite()) {
                *q = p;
            }
        }
        out
    }

    /// How many vertices the stroke has moved.
    pub fn moved(&self) -> usize {
        self.moved.len()
    }

    fn across(&self, p: Vec3, sign: Vec3) -> Vec3 {
        if sign == Vec3::ONE {
            return p;
        }
        self.place
            .transform_point3(self.back.transform_point3(p) * sign)
    }

    /// The faces' own size counts, so that small slivers do not turn it.
    fn normal(&self, mesh: &Mesh, v: u32) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for f in self.fans.of(v) {
            let face = mesh.face(*f as usize);
            let o = self.at[face[0] as usize];
            for w in face[1..].windows(2) {
                sum += (self.at[w[0] as usize] - o).cross(self.at[w[1] as usize] - o);
            }
        }
        sum.normalize_or_zero() * self.side
    }

    fn ring(&self, v: u32) -> &[u32] {
        let v = v as usize;
        &self.near[self.near_from[v] as usize..self.near_from[v + 1] as usize]
    }

    /// The vertices within `r` of `c`, with how much of the brush each gets.
    fn under(&self, c: Vec3, r: f32) -> Vec<(u32, f32)> {
        let r2 = r * r;
        let d2 = |p: &Vec3| p.distance_squared(c);
        let all = self.at.iter().enumerate();
        all.filter(|(_, p)| d2(p) < r2)
            .map(|(v, p)| (v as u32, fall(d2(p), r2)))
            .collect()
    }

    /// One touch of the brush, on every side at once: each side sees the surface as it was, and
    /// where they meet they share instead of adding up, so the middle gets no ridge.
    fn touch(&mut self, mesh: &Mesh, c: Vec3) -> Result<(), MeshError> {
        self.touches += 1;
        if self.touches > MOST {
            return Err(MeshError::Parameter(
                "the stroke is too long for so small a brush",
            ));
        }
        let rounds = match self.how.brush {
            Brush::Smooth => 1 + (self.how.strength * 3.0) as usize,
            _ => 1,
        };
        for _ in 0..rounds {
            // Each vertex with the pushes it gets, one after another once sorted.
            let mut all: Vec<(u32, f32, Vec3)> = Vec::new();
            for (_, sign) in self.how.sides() {
                self.pushes(self.across(c, sign), &mut all);
            }
            all.sort_by_key(|p| p.0);
            let mut moves: Vec<(u32, Vec3)> = Vec::with_capacity(all.len());
            for same in all.chunk_by(|a, b| a.0 == b.0) {
                let sum: f32 = same.iter().map(|p| p.1).sum();
                let most = same.iter().map(|p| p.1).fold(0.0, f32::max);
                if sum > 0.0 {
                    let push: Vec3 = same.iter().map(|p| p.2 * p.1).sum();
                    moves.push((same[0].0, push * (most / sum)));
                }
            }
            for (v, by) in &moves {
                let p = self.at[*v as usize] + *by;
                if p.is_finite() {
                    self.at[*v as usize] = p;
                }
            }
            self.settle(mesh, moves.iter().map(|m| m.0));
        }
        Ok(())
    }

    /// What one side of a touch does: for each vertex, its share and the push of a full share.
    fn pushes(&self, c: Vec3, out: &mut Vec<(u32, f32, Vec3)>) {
        let (r, k) = (self.how.radius, self.how.strength);
        let sign = if self.how.invert { -1.0 } else { 1.0 };
        let all = self.under(c, r);
        // The way the surface faces and its middle, both mostly from near the centre.
        let (mut way, mut mid, mut sum) = (Vec3::ZERO, Vec3::ZERO, 0.0);
        for (v, f) in &all {
            way += self.normals[*v as usize] * *f;
        }
        let way = way.normalize_or_zero();
        // What faces away is the other side of something thin, and is left alone.
        let faces = |v: u32| (self.normals[v as usize].dot(way) * 2.5 + 0.5).clamp(0.0, 1.0);
        for (v, f) in &all {
            let f = f * faces(*v);
            mid += self.at[*v as usize] * f;
            sum += f;
        }
        let mid = if sum > 0.0 { mid / sum } else { c };
        // One pass over a place adds up to about half the radius at full strength.
        let lift = r * k * STEP * 0.55;
        for (v, f) in all {
            let p = self.at[v as usize];
            let (share, push) = match self.how.brush {
                Brush::Draw => (f * faces(v), way * lift * sign),
                Brush::Inflate => (f * faces(v), self.normals[v as usize] * lift * sign),
                Brush::Clay => {
                    let top = mid + way * r * 0.22 * k * sign;
                    let far = (top - p).dot(way) * sign;
                    // Flat on top: most of the brush at full, then down fast.
                    let f = (f * 2.5).min(1.0);
                    (f * faces(v), way * far.clamp(0.0, r) * 0.3 * k * sign)
                }
                Brush::Flatten => {
                    let far = (mid - p).dot(way);
                    let far = if self.how.invert { -far * 0.3 } else { far };
                    (f * faces(v), way * far * 0.6 * k)
                }
                Brush::Smooth => {
                    let ring = self.ring(v);
                    if ring.is_empty() {
                        continue;
                    }
                    let sum: Vec3 = ring.iter().map(|n| self.at[*n as usize]).sum();
                    let by = sum / ring.len() as f32 - p;
                    (
                        f,
                        by * (0.15 + 0.85 * k) * if self.how.invert { -0.2 } else { 1.0 },
                    )
                }
                Brush::Pinch => {
                    let to = c - p;
                    let along = to - way * to.dot(way);
                    (f * faces(v), along * 0.16 * k * sign)
                }
                Brush::Crease => {
                    let to = c - p;
                    let along = to - way * to.dot(way);
                    // Sharper than the others, or it is only a ditch.
                    let deep = -way * lift * 1.4 * f * f * sign;
                    (f * faces(v), along * 0.14 * k + deep)
                }
                Brush::Grab => continue,
            };
            if share > 0.0 {
                out.push((v, share, push));
            }
        }
    }

    /// Moves what was under the brush at the start as far as the pointer has gone since.
    fn pull(&mut self, mesh: &Mesh, to: Vec3) {
        if self.held.is_none() {
            let mut held: std::collections::BTreeMap<u32, Held> = Default::default();
            for (i, sign) in self.how.sides() {
                for (v, f) in self.under(self.across(to, sign), self.how.radius) {
                    let was = self.at[v as usize];
                    let h = held.entry(v).or_insert(Held {
                        vertex: v,
                        was,
                        share: [0.0; 8],
                    });
                    h.share[i] = f;
                }
            }
            let mut held: Vec<Held> = held.into_values().collect();
            for h in &mut held {
                let sum: f32 = h.share.iter().sum();
                let most = h.share.iter().copied().fold(0.0, f32::max);
                h.share = h.share.map(|s| s * most / sum.max(f32::MIN_POSITIVE));
            }
            self.held = Some((to, held));
        }
        let Some((from, held)) = self.held.take() else {
            return;
        };
        let by = (to - from) * self.how.strength * if self.how.invert { -1.0 } else { 1.0 };
        let mut ways = [Vec3::ZERO; 8];
        for (i, sign) in self.how.sides() {
            let own = self.back.transform_vector3(by) * sign;
            ways[i] = if i == 0 {
                by
            } else {
                self.place.transform_vector3(own)
            };
        }
        for h in &held {
            let push: Vec3 = ways.iter().zip(h.share).map(|(w, s)| *w * s).sum();
            let p = h.was + push;
            if p.is_finite() {
                self.at[h.vertex as usize] = p;
            }
        }
        self.settle(mesh, held.iter().map(|h| h.vertex));
        self.held = Some((from, held));
    }

    /// Takes note of vertices that moved, and turns the normals around them.
    fn settle(&mut self, mesh: &Mesh, all: impl Iterator<Item = u32>) {
        let mut turn: Vec<u32> = Vec::new();
        for v in all {
            if !std::mem::replace(&mut self.is_moved[v as usize], true) {
                self.moved.push(v);
            }
            turn.push(v);
            turn.extend_from_slice(self.ring(v));
        }
        turn.sort_unstable();
        turn.dedup();
        for v in turn {
            self.normals[v as usize] = self.normal(mesh, v);
        }
    }
}

/// Who is next to each vertex, packed, and where each one's list starts.
fn neighbours(mesh: &Mesh, fans: &Fans) -> (Vec<u32>, Vec<u32>) {
    let n = mesh.vertex_count();
    let (mut near, mut from) = (Vec::with_capacity(mesh.corner_count()), vec![0u32]);
    from.reserve(n);
    let mut ring: Vec<u32> = Vec::new();
    for v in 0..n as u32 {
        ring.clear();
        for f in fans.of(v) {
            let face = mesh.face(*f as usize);
            let i = face.iter().position(|u| *u == v).unwrap_or(0);
            let len = face.len();
            ring.extend([face[(i + 1) % len], face[(i + len - 1) % len]]);
        }
        ring.sort_unstable();
        // Seen from one face only: the edge is a border, and a border is smoothed along itself.
        let edge = ring.chunk_by(|a, b| a == b).any(|s| s.len() == 1);
        let keep = ring.chunk_by(|a, b| a == b);
        near.extend(keep.filter(|s| !edge || s.len() == 1).map(|s| s[0]));
        from.push(near.len() as u32);
    }
    (near, from)
}
