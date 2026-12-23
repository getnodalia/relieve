// SPDX-License-Identifier: MIT OR Apache-2.0
//! The mesh itself: storage, invariants, normals and measures.

use crate::topology::ring_edges;
use glam::{Mat4, Vec2, Vec3};
use std::collections::BTreeSet;

/// Most vertices a mesh may have.
pub const MAX_VERTICES: usize = 16_000_000;
/// Most face corners a mesh may have.
pub const MAX_CORNERS: usize = 64_000_000;

/// An edge named by its two vertices, the smaller index first.
pub type EdgeKey = (u32, u32);

/// The key of the edge between `a` and `b`.
pub fn edge_key(a: u32, b: u32) -> EdgeKey {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Why a mesh was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeshError {
    /// A face names a vertex that does not exist, or its arrays do not match.
    Broken(String),
    /// More vertices or corners than a mesh may have.
    TooBig,
    /// The operation needs another selection; the text says which.
    Selection(&'static str),
    /// A parameter is out of range; the text says which and what is allowed.
    Parameter(&'static str),
}

impl std::fmt::Display for MeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MeshError::Broken(what) => write!(f, "the mesh is broken: {what}"),
            MeshError::TooBig => write!(
                f,
                "the mesh would be too big (at most {MAX_VERTICES} vertices and {MAX_CORNERS} corners)"
            ),
            MeshError::Selection(what) | MeshError::Parameter(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for MeshError {}

/// A polygon mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub(crate) positions: Vec<Vec3>,
    /// Where each face's corners start; one more entry than faces.
    pub(crate) starts: Vec<u32>,
    pub(crate) corners: Vec<u32>,
    /// One per corner, or none at all.
    pub(crate) uvs: Vec<Vec2>,
    /// Normals that came with a file, one per corner, or none at all. Editing drops them.
    pub(crate) normals: Vec<Vec3>,
    pub(crate) materials: Vec<u16>,
    pub(crate) smooth: Vec<bool>,
    /// The edges where a texture map may come apart.
    pub(crate) seams: BTreeSet<EdgeKey>,
    /// The vertices whose points of the texture map hold still while others are relaxed.
    pub(crate) pins: BTreeSet<u32>,
}

impl Default for Mesh {
    fn default() -> Self {
        Mesh {
            positions: Vec::new(),
            starts: vec![0],
            corners: Vec::new(),
            uvs: Vec::new(),
            normals: Vec::new(),
            materials: Vec::new(),
            smooth: Vec::new(),
            seams: BTreeSet::new(),
            pins: BTreeSet::new(),
        }
    }
}

impl Mesh {
    /// An empty mesh.
    pub fn new() -> Mesh {
        Mesh::default()
    }

    /// A mesh from whole arrays, checked. `uvs` and `normals` have one entry per corner or none.
    pub fn from_parts(
        positions: Vec<Vec3>,
        starts: Vec<u32>,
        corners: Vec<u32>,
        uvs: Vec<Vec2>,
        normals: Vec<Vec3>,
        materials: Vec<u16>,
        smooth: Vec<bool>,
    ) -> Result<Mesh, MeshError> {
        let mesh = Mesh {
            positions,
            starts,
            corners,
            uvs,
            normals,
            materials,
            smooth,
            seams: BTreeSet::new(),
            pins: BTreeSet::new(),
        };
        mesh.check()?;
        Ok(mesh)
    }

    /// Checks every invariant.
    pub fn check(&self) -> Result<(), MeshError> {
        let broken = |t: String| Err(MeshError::Broken(t));
        if self.positions.len() > MAX_VERTICES || self.corners.len() > MAX_CORNERS {
            return Err(MeshError::TooBig);
        }
        if let Some(i) = self.positions.iter().position(|p| !p.is_finite()) {
            return broken(format!("vertex {i} is not a finite point"));
        }
        let faces = self.starts.len().wrapping_sub(1);
        if self.starts.first() != Some(&0)
            || self.starts.last().map(|e| *e as usize) != Some(self.corners.len())
            || self.materials.len() != faces
            || self.smooth.len() != faces
        {
            return broken("its face table does not match its corners".into());
        }
        if let Some((a, b)) = self.seams.iter().find(|(a, b)| a >= b) {
            return broken(format!("the seam {a}, {b} is not an edge"));
        }
        if self
            .seams
            .iter()
            .any(|(_, b)| *b as usize >= self.positions.len())
        {
            return broken("a seam names a vertex that does not exist".into());
        }
        if self
            .pins
            .last()
            .is_some_and(|v| *v as usize >= self.positions.len())
        {
            return broken("a pin names a vertex that does not exist".into());
        }
        for uv in [self.uvs.len(), self.normals.len()] {
            if uv != 0 && uv != self.corners.len() {
                return broken("a corner attribute has the wrong length".into());
            }
        }
        if self.uvs.iter().any(|u| !u.is_finite()) || self.normals.iter().any(|n| !n.is_finite()) {
            return broken("a corner attribute is not finite".into());
        }
        if self.starts.windows(2).any(|w| w[1] < w[0]) {
            return broken("its face table is not in order".into());
        }
        for f in 0..faces {
            let face = self.face(f);
            if face.iter().any(|v| *v as usize >= self.positions.len()) {
                return broken(format!("face {f} names a vertex that does not exist"));
            }
            if !valid_ring(face) {
                return broken(format!("face {f} has repeated or too few vertices"));
            }
        }
        Ok(())
    }

    /// The edges where a texture map may come apart.
    pub fn seams(&self) -> &BTreeSet<EdgeKey> {
        &self.seams
    }

    /// Marks edges as seams, or clears them. Pairs that are not edges of the mesh are left out.
    pub fn mark_seams(&mut self, edges: impl IntoIterator<Item = EdgeKey>, on: bool) {
        for (a, b) in edges {
            let key = edge_key(a, b);
            if on {
                self.seams.insert(key);
            } else {
                self.seams.remove(&key);
            }
        }
        self.drop_lost_seams();
    }

    /// The vertices whose points of the texture map hold still while others are relaxed.
    pub fn pins(&self) -> &BTreeSet<u32> {
        &self.pins
    }

    /// Pins vertices in the texture map, or lets them go. Those that do not exist are left out.
    pub fn pin(&mut self, verts: impl IntoIterator<Item = u32>, on: bool) {
        for v in verts {
            if on && (v as usize) < self.positions.len() {
                self.pins.insert(v);
            } else {
                self.pins.remove(&v);
            }
        }
    }

    /// Forgets the seams whose edge is gone.
    pub fn drop_lost_seams(&mut self) {
        if self.seams.is_empty() {
            return;
        }
        let mut left = BTreeSet::new();
        for f in 0..self.face_count() {
            for (a, b) in ring_edges(self.face(f)) {
                let key = edge_key(a, b);
                if self.seams.contains(&key) {
                    left.insert(key);
                }
            }
        }
        self.seams = left;
    }

    /// Takes the seams and pins of `from`, whose vertices are the first ones of this mesh. `cut` gives the
    /// new vertices along an edge that was cut, from its smaller vertex to the other.
    pub(crate) fn follow_marks(&mut self, from: &Mesh, cut: impl Fn(EdgeKey) -> Vec<u32>) {
        self.pins.extend(&from.pins);
        for key in &from.seams {
            let mut last = key.0;
            for v in cut(*key).into_iter().chain([key.1]) {
                self.seams.insert(edge_key(last, v));
                last = v;
            }
        }
    }

    fn move_marks(&mut self, to: impl Fn(u32) -> u32) {
        self.seams = std::mem::take(&mut self.seams)
            .into_iter()
            .map(|(a, b)| edge_key(to(a), to(b)))
            .filter(|(a, b)| a != b && *b != u32::MAX)
            .collect();
        self.pins = std::mem::take(&mut self.pins)
            .into_iter()
            .map(&to)
            .filter(|v| *v != u32::MAX)
            .collect();
    }

    /// Number of vertices.
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Number of faces.
    pub fn face_count(&self) -> usize {
        self.materials.len()
    }

    /// Number of face corners.
    pub fn corner_count(&self) -> usize {
        self.corners.len()
    }

    /// Whether it has no vertices.
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// The vertex positions.
    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    /// The vertices around face `f`, counter-clockwise seen from outside. Empty when out of range.
    pub fn face(&self, f: usize) -> &[u32] {
        self.corners.get(self.range(f)).unwrap_or(&[])
    }

    /// The corner indices of face `f`.
    pub fn range(&self, f: usize) -> std::ops::Range<usize> {
        match (self.starts.get(f), self.starts.get(f + 1)) {
            (Some(a), Some(b)) => *a as usize..*b as usize,
            _ => 0..0,
        }
    }

    /// Whether the corners have texture coordinates.
    pub fn has_uvs(&self) -> bool {
        !self.uvs.is_empty()
    }

    /// The texture coordinates, one per corner, or empty.
    pub fn uvs(&self) -> &[Vec2] {
        &self.uvs
    }

    /// The texture coordinates of face `f`, or empty.
    pub fn face_uvs(&self, f: usize) -> &[Vec2] {
        self.uvs.get(self.range(f)).unwrap_or(&[])
    }

    /// The normals that came with a file, one per corner, or empty.
    pub fn custom_normals(&self) -> &[Vec3] {
        &self.normals
    }

    /// The material slot of face `f`.
    pub fn material(&self, f: usize) -> u16 {
        self.materials.get(f).copied().unwrap_or(0)
    }

    /// Whether face `f` is shaded smooth.
    pub fn is_smooth(&self, f: usize) -> bool {
        self.smooth.get(f).copied().unwrap_or(false)
    }

    /// The raw face table (see [`Mesh::from_parts`]).
    pub fn starts(&self) -> &[u32] {
        &self.starts
    }

    /// The raw corners.
    pub fn corners(&self) -> &[u32] {
        &self.corners
    }

    /// Adds a vertex and returns its index. A point that is not finite becomes the origin.
    pub fn push_vertex(&mut self, p: Vec3) -> u32 {
        self.positions
            .push(if p.is_finite() { p } else { Vec3::ZERO });
        (self.positions.len() - 1) as u32
    }

    /// Adds a face. Refuses, returning false, one with fewer than three or repeated vertices or
    /// a vertex that does not exist. `uvs` is one per vertex or empty.
    pub fn push_face(&mut self, verts: &[u32], uvs: &[Vec2], material: u16, smooth: bool) -> bool {
        if !valid_ring(verts) || verts.iter().any(|v| *v as usize >= self.positions.len()) {
            return false;
        }
        self.normals.clear();
        if uvs.len() == verts.len() {
            if self.uvs.len() < self.corners.len() {
                self.uvs.resize(self.corners.len(), Vec2::ZERO);
            }
            self.uvs.extend(
                uvs.iter()
                    .map(|u| if u.is_finite() { *u } else { Vec2::ZERO }),
            );
        } else if !self.uvs.is_empty() {
            self.uvs
                .resize(self.corners.len() + verts.len(), Vec2::ZERO);
        }
        self.corners.extend_from_slice(verts);
        self.starts.push(self.corners.len() as u32);
        self.materials.push(material);
        self.smooth.push(smooth);
        true
    }

    /// Moves vertices: `f` gets each index and point. A result that is not finite is ignored.
    pub fn map_positions(&mut self, mut f: impl FnMut(usize, Vec3) -> Vec3) {
        self.normals.clear();
        for (i, p) in self.positions.iter_mut().enumerate() {
            let q = f(i, *p);
            if q.is_finite() {
                *p = q;
            }
        }
    }

    /// Applies `m` to every vertex. A mirroring transform also turns the faces, so that they keep
    /// facing outwards.
    pub fn transform(&mut self, m: Mat4) {
        self.map_positions(|_, p| m.transform_point3(p));
        if m.determinant() < 0.0 {
            self.flip_all();
        }
    }

    /// Sets the material slot of the faces `pick` accepts.
    pub fn set_material(&mut self, slot: u16, pick: impl Fn(usize) -> bool) {
        for (f, m) in self.materials.iter_mut().enumerate() {
            if pick(f) {
                *m = slot;
            }
        }
    }

    /// Shades the faces `pick` accepts smooth or flat.
    pub fn set_smooth(&mut self, smooth: bool, pick: impl Fn(usize) -> bool) {
        self.normals.clear();
        for (f, s) in self.smooth.iter_mut().enumerate() {
            if pick(f) {
                *s = smooth;
            }
        }
    }

    /// Replaces the texture coordinates; `uvs` must have one per corner, or be empty.
    pub fn set_uvs(&mut self, uvs: Vec<Vec2>) -> Result<(), MeshError> {
        if !uvs.is_empty() && uvs.len() != self.corners.len() {
            return Err(MeshError::Broken(
                "there must be one texture coordinate per corner".into(),
            ));
        }
        if uvs.iter().any(|u| !u.is_finite()) {
            return Err(MeshError::Broken(
                "a texture coordinate is not finite".into(),
            ));
        }
        self.uvs = uvs;
        Ok(())
    }

    /// Turns face `f` around, so it faces the other way.
    pub fn flip(&mut self, f: usize) {
        self.normals.clear();
        let r = self.range(f);
        if let Some(c) = self.corners.get_mut(r.clone()) {
            c.reverse();
        }
        if let Some(u) = self.uvs.get_mut(r) {
            u.reverse();
        }
    }

    /// Turns every face around.
    pub fn flip_all(&mut self) {
        for f in 0..self.face_count() {
            self.flip(f);
        }
    }

    /// Appends `other`, its material slots moved up by `slots`.
    pub fn append(&mut self, other: &Mesh, slots: u16) -> Result<(), MeshError> {
        if self.positions.len() + other.positions.len() > MAX_VERTICES
            || self.corners.len() + other.corners.len() > MAX_CORNERS
        {
            return Err(MeshError::TooBig);
        }
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        let mut verts = Vec::new();
        for f in 0..other.face_count() {
            verts.clear();
            verts.extend(other.face(f).iter().map(|v| v + base));
            self.push_face(
                &verts,
                other.face_uvs(f),
                other.material(f).saturating_add(slots),
                other.is_smooth(f),
            );
        }
        let moved = other.seams.iter().map(|(a, b)| (a + base, b + base));
        self.seams.extend(moved);
        self.pins.extend(other.pins.iter().map(|v| v + base));
        Ok(())
    }

    /// The faces `keep` accepts, over the same vertices.
    pub fn with_faces(&self, keep: impl Fn(usize) -> bool) -> Mesh {
        let mut out = Mesh {
            positions: self.positions.clone(),
            seams: self.seams.clone(),
            pins: self.pins.clone(),
            ..Mesh::default()
        };
        for f in (0..self.face_count()).filter(|f| keep(*f)) {
            out.push_face(
                self.face(f),
                self.face_uvs(f),
                self.material(f),
                self.is_smooth(f),
            );
        }
        out
    }

    /// Drops the vertices no face uses. Returns where each old vertex went (`u32::MAX`: dropped).
    pub fn compact(&mut self) -> Vec<u32> {
        let mut used = vec![false; self.positions.len()];
        for v in &self.corners {
            used[*v as usize] = true;
        }
        let mut map = vec![u32::MAX; used.len()];
        let mut next = 0;
        for (i, u) in used.iter().enumerate() {
            if *u {
                map[i] = next;
                self.positions[next as usize] = self.positions[i];
                next += 1;
            }
        }
        self.positions.truncate(next as usize);
        for v in &mut self.corners {
            *v = map[*v as usize];
        }
        self.move_marks(|v| map.get(v as usize).copied().unwrap_or(u32::MAX));
        map
    }

    /// Joins vertices: `map` gives the vertex each one becomes. Faces that collapse are dropped,
    /// repeated corners are removed, and unused vertices go. Returns where each vertex went.
    pub fn remap(&mut self, map: &[u32]) -> Vec<u32> {
        let mut out = Mesh {
            positions: std::mem::take(&mut self.positions),
            seams: std::mem::take(&mut self.seams),
            pins: std::mem::take(&mut self.pins),
            ..Mesh::default()
        };
        out.move_marks(|v| map.get(v as usize).copied().unwrap_or(v));
        let mut verts: Vec<u32> = Vec::new();
        let mut uvs: Vec<Vec2> = Vec::new();
        for f in 0..self.face_count() {
            verts.clear();
            uvs.clear();
            let own = self.face_uvs(f);
            for (i, v) in self.face(f).iter().enumerate() {
                let to = map.get(*v as usize).copied().unwrap_or(*v);
                if verts.contains(&to) {
                    continue;
                }
                verts.push(to);
                if let Some(u) = own.get(i) {
                    uvs.push(*u);
                }
            }
            out.push_face(&verts, &uvs, self.material(f), self.is_smooth(f));
        }
        let went = out.compact();
        *self = out;
        (0..went.len())
            .map(|v| {
                let to = map.get(v).copied().unwrap_or(v as u32);
                went.get(to as usize).copied().unwrap_or(u32::MAX)
            })
            .collect()
    }

    /// The point in the middle of face `f`.
    pub fn face_centre(&self, f: usize) -> Vec3 {
        let face = self.face(f);
        let sum: Vec3 = face.iter().map(|v| self.positions[*v as usize]).sum();
        sum / face.len().max(1) as f32
    }

    /// The normal of face `f` scaled by twice its area (Newell's sum), right for bent faces too.
    pub fn face_area_vector(&self, f: usize) -> Vec3 {
        let face = self.face(f);
        let Some(origin) = face.first().map(|v| self.positions[*v as usize]) else {
            return Vec3::ZERO;
        };
        let mut n = Vec3::ZERO;
        for i in 1..face.len().saturating_sub(1) {
            let a = self.positions[face[i] as usize] - origin;
            let b = self.positions[face[i + 1] as usize] - origin;
            n += a.cross(b);
        }
        n
    }

    /// The unit normal of face `f`, or zero for a face without area.
    pub fn face_normal(&self, f: usize) -> Vec3 {
        self.face_area_vector(f).normalize_or_zero()
    }

    /// One normal per vertex, averaged over its faces by area.
    pub fn vertex_normals(&self) -> Vec<Vec3> {
        let mut out = vec![Vec3::ZERO; self.positions.len()];
        for f in 0..self.face_count() {
            let n = self.face_area_vector(f);
            for v in self.face(f) {
                out[*v as usize] += n;
            }
        }
        for n in &mut out {
            *n = n.normalize_or_zero();
        }
        out
    }

    /// One normal per corner for shading: the file's own when it still has them, the face's on
    /// flat faces, and on smooth ones the average of the smooth faces around the vertex that turn
    /// less than `max_angle` (radians) from it.
    pub fn corner_normals(&self, max_angle: f32) -> Vec<Vec3> {
        if self.normals.len() == self.corners.len() && !self.normals.is_empty() {
            return self.normals.clone();
        }
        let areas: Vec<Vec3> = (0..self.face_count())
            .map(|f| self.face_area_vector(f))
            .collect();
        let mut out = Vec::with_capacity(self.corners.len());
        if self.smooth.iter().any(|s| *s) {
            let cos = max_angle.clamp(0.0, std::f32::consts::PI).cos();
            // The smooth faces around each vertex, packed.
            let mut count = vec![0u32; self.positions.len() + 1];
            for f in (0..self.face_count()).filter(|f| self.smooth[*f]) {
                for v in self.face(f) {
                    count[*v as usize + 1] += 1;
                }
            }
            for i in 1..count.len() {
                count[i] += count[i - 1];
            }
            let mut fill = count.clone();
            let mut around = vec![0u32; count.last().copied().unwrap_or(0) as usize];
            for f in (0..self.face_count()).filter(|f| self.smooth[*f]) {
                for v in self.face(f) {
                    let slot = &mut fill[*v as usize];
                    around[*slot as usize] = f as u32;
                    *slot += 1;
                }
            }
            for f in 0..self.face_count() {
                let own = areas[f].normalize_or_zero();
                for v in self.face(f) {
                    if !self.smooth[f] {
                        out.push(own);
                        continue;
                    }
                    let v = *v as usize;
                    let mut sum = Vec3::ZERO;
                    for g in &around[count[v] as usize..count[v + 1] as usize] {
                        let a = areas[*g as usize];
                        if a.normalize_or_zero().dot(own) >= cos - 1e-5 {
                            sum += a;
                        }
                    }
                    let n = sum.normalize_or_zero();
                    out.push(if n == Vec3::ZERO { own } else { n });
                }
            }
        } else {
            for (f, a) in areas.iter().enumerate() {
                let n = a.normalize_or_zero();
                out.extend(std::iter::repeat_n(n, self.face(f).len()));
            }
        }
        out
    }

    /// The box around the vertices, or `None` for an empty mesh.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = *self.positions.first()?;
        Some(
            self.positions
                .iter()
                .fold((first, first), |(a, b), p| (a.min(*p), b.max(*p))),
        )
    }

    /// The surface's area.
    pub fn area(&self) -> f64 {
        (0..self.face_count())
            .map(|f| f64::from(self.face_area_vector(f).length()) * 0.5)
            .sum()
    }

    /// The volume inside, positive when the faces of a closed mesh look outwards.
    pub fn volume(&self) -> f64 {
        // From a point of it, so that being far away costs no digits.
        let o = self
            .positions
            .first()
            .map_or(glam::DVec3::ZERO, |p| p.as_dvec3());
        let mut sum = 0.0;
        for f in 0..self.face_count() {
            let face = self.face(f);
            for i in 1..face.len().saturating_sub(1) {
                let [a, b, c] = [face[0], face[i], face[i + 1]]
                    .map(|v| self.positions[v as usize].as_dvec3() - o);
                sum += a.dot(b.cross(c));
            }
        }
        sum / 6.0
    }
}

/// Whether `face` can be a face: three or more vertices, none repeated.
pub(crate) fn valid_ring(face: &[u32]) -> bool {
    if face.len() < 3 {
        return false;
    }
    if face.len() <= 16 {
        return face
            .iter()
            .enumerate()
            .all(|(i, v)| !face[i + 1..].contains(v));
    }
    let mut sorted = face.to_vec();
    sorted.sort_unstable();
    sorted.windows(2).all(|w| w[0] != w[1])
}
