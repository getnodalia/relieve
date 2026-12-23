// SPDX-License-Identifier: MIT OR Apache-2.0
//! What is under the pointer.

use crate::eye::View;
use crate::marks::Marks;
use glam::{Mat4, Vec2, Vec3};
use relieve_mesh::{EdgeKey, Mesh, SelectMode, Topology};
use relieve_scene::{Evaluator, ObjectId, Scene};
use std::collections::BTreeSet;
use std::sync::Arc;

/// An object under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    /// Which.
    pub id: ObjectId,
    /// Where on it, in the world.
    pub at: Vec3,
}

/// A part of a mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Part {
    Vertex(u32),
    Edge(EdgeKey),
    Face(u32),
}

/// Where the ray from `o` along `d` first meets the mesh, in both sides of its faces: how far, in
/// lengths of `d`, and on which face.
fn meet(mesh: &Mesh, o: Vec3, d: Vec3) -> Option<(f32, u32)> {
    let mut best = None;
    // Against the box first.
    if crosses(mesh.bounds()?, o, d) {
        closest(mesh, 0..mesh.face_count(), o, d, &mut best);
    }
    best
}

/// Whether the line of a ray crosses a box.
fn crosses((lo, hi): (Vec3, Vec3), o: Vec3, d: Vec3) -> bool {
    // A little larger, so that flat things have a thickness.
    let pad = (hi - lo).max_element() * 1e-4 + 1e-6;
    let (a, b) = ((lo - pad - o) / d, (hi + pad - o) / d);
    let near = a.min(b).max_element();
    let far = a.max(b).min_element();
    // A NaN, from a ray along a side, must not count as a miss.
    near <= far || near.is_nan() || far.is_nan()
}

/// The nearest of some faces along a ray, if it is nearer than the best so far.
fn closest(
    mesh: &Mesh,
    faces: std::ops::Range<usize>,
    o: Vec3,
    d: Vec3,
    best: &mut Option<(f32, u32)>,
) {
    let p = mesh.positions();
    for f in faces {
        let face = mesh.face(f);
        mesh.triangles_of(f, |t| {
            let [a, b, c] = t.map(|i| p[face[i] as usize]);
            let (ab, ac) = (b - a, c - a);
            let h = d.cross(ac);
            let det = ab.dot(h);
            if det == 0.0 {
                return;
            }
            let s = o - a;
            let u = s.dot(h) / det;
            let q = s.cross(ab);
            let v = d.dot(q) / det;
            let t = ac.dot(q) / det;
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && best.is_none_or(|b| t < b.0) {
                *best = Some((t, f as u32));
            }
        });
    }
}

/// From the eye on: in a flat view the ray starts far behind it.
fn local(view: &View, at: Vec2, place: &Mat4) -> Option<(Vec3, Vec3)> {
    let (o, d) = view.ray(at);
    let back = place.inverse();
    let (o, d) = (back.transform_point3(o), back.transform_vector3(d));
    (o.is_finite() && d.is_finite() && d != Vec3::ZERO).then_some((o, d))
}

fn to_segment(p: Vec2, a: Vec2, b: Vec2) -> (f32, f32) {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0);
    (p.distance(a + d * t), t)
}

/// The object under a point of the view: the nearest surface, unless a line that stands for a
/// light or a camera is right there.
pub fn object_at(
    scene: &Scene,
    ev: &mut Evaluator,
    view: &View,
    marks: &Marks,
    at: Vec2,
) -> Option<Under> {
    let mut best = (7.0, None);
    for (id, a, b) in &marks.lines {
        let (Some(p), Some(q)) = (view.project(*a), view.project(*b)) else {
            continue;
        };
        let (d, t) = to_segment(at, p.0, q.0);
        if d < best.0 {
            let at = a.lerp(*b, t);
            best = (d, Some(Under { id: *id, at }));
        }
    }
    if best.1.is_some() {
        return best.1;
    }
    surface_at(scene, ev, view, at).map(|u| u.under)
}

/// A place on a surface, for a brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// Where, in the world.
    pub at: Vec3,
    /// The way the surface faces there, towards whoever looks.
    pub normal: Vec3,
}

/// How many faces in a row share a box.
const BLOCK: usize = 128;

/// The surface of one object, to look for many points of it. Its faces are looked at by blocks:
/// those that come one after another are mostly next to each other.
pub struct Surface {
    mesh: Arc<Mesh>,
    place: Mat4,
    boxes: Vec<(Vec3, Vec3)>,
}

impl Surface {
    pub fn new(scene: &Scene, ev: &mut Evaluator, id: ObjectId) -> Option<Surface> {
        let d = scene.object(id)?.mesh().filter(|_| scene.is_shown(id))?;
        let place = *scene.matrices().get(&id)?;
        let mesh = ev.get(scene, id, d).mesh.clone();
        let p = mesh.positions();
        let n = mesh.face_count();
        let boxes = (0..n)
            .step_by(BLOCK)
            .map(|from| {
                let corners = mesh.range(from).start..mesh.range((from + BLOCK).min(n) - 1).end;
                let all = mesh.corners()[corners].iter().map(|v| p[*v as usize]);
                all.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), q| {
                    (a.min(q), b.max(q))
                })
            })
            .collect();
        Some(Surface { mesh, place, boxes })
    }

    /// Where it is under a point, whatever is in front of it.
    pub fn touch(&self, view: &View, at: Vec2) -> Option<Touch> {
        let (from, along) = local(view, at, &self.place)?;
        let mut best = None;
        for (i, b) in self.boxes.iter().enumerate() {
            if crosses(*b, from, along) {
                let first = i * BLOCK;
                let faces = first..(first + BLOCK).min(self.mesh.face_count());
                closest(&self.mesh, faces, from, along, &mut best);
            }
        }
        let (t, face) = best.filter(|h| h.0 > 0.0)?;
        let normal = self.place.inverse().transpose();
        let normal = normal.transform_vector3(self.mesh.face_normal(face as usize));
        let normal = normal.normalize_or(-view.ahead());
        let away = normal.dot(self.place.transform_vector3(along)) > 0.0;
        Some(Touch {
            at: self.place.transform_point3(from + along * t),
            normal: if away { -normal } else { normal },
        })
    }
}

/// A surface under a point.
struct Hit {
    under: Under,
    /// In lengths of the ray's direction.
    far: f32,
    face: u32,
}

/// The nearest surface under a point.
fn surface_at(scene: &Scene, ev: &mut Evaluator, view: &View, at: Vec2) -> Option<Hit> {
    let places = scene.matrices();
    let mut best: Option<Hit> = None;
    for o in &scene.objects {
        let (Some(d), Some(m)) = (o.mesh(), places.get(&o.id)) else {
            continue;
        };
        if !scene.is_shown(o.id) {
            continue;
        }
        let Some((from, along)) = local(view, at, m) else {
            continue;
        };
        if let Some((t, face)) = meet(&ev.get(scene, o.id, d).mesh, from, along) {
            if t > 0.0 && best.as_ref().is_none_or(|b| t < b.far) {
                let at = m.transform_point3(from + along * t);
                let under = Under { id: o.id, at };
                best = Some(Hit {
                    under,
                    far: t,
                    face,
                });
            }
        }
    }
    best
}

/// What a point to measure from holds on to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snap {
    /// A vertex.
    Corner,
    /// The middle of an edge.
    Middle,
    /// Along an edge.
    Edge,
    /// A surface.
    Surface,
    /// The ground, at height zero.
    Ground,
}

/// A point to measure from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// Where, in the world.
    pub at: Vec3,
    /// What it holds on to.
    pub snap: Snap,
}

/// Larger meshes only offer the face under the pointer, so that it keeps up with the hand.
const MANY: usize = 200_000;

/// The exact point meant by a point of the view: a corner, the middle of an edge or an edge if one
/// is near and not hidden, or else the surface or the ground.
pub fn spot_at(scene: &Scene, ev: &mut Evaluator, view: &View, at: Vec2) -> Option<Spot> {
    let (o, d) = view.ray(at);
    let hit = surface_at(scene, ev, view, at);
    // In lengths of `d`, which places do not change. A little more, for edges of what is hit.
    let far = hit
        .as_ref()
        .map_or(f32::MAX, |h| h.far + h.far.abs() * 1e-3);
    let mut best: [(f32, Option<Vec3>); 3] = [(12.0, None), (9.0, None), (7.0, None)];
    let mut offer = |kind: usize, p: Vec3, own: bool| {
        if !own && (p - o).dot(d) / d.length_squared() > far {
            return;
        }
        if let (Some((q, _)), Some(b)) = (view.project(p), best.get_mut(kind)) {
            let away = q.distance(at);
            if away < b.0 {
                *b = (away, Some(p));
            }
        }
    };
    let places = scene.matrices();
    for obj in scene.objects.iter().filter(|o| scene.is_shown(o.id)) {
        let (Some(data), Some(m)) = (obj.mesh(), places.get(&obj.id)) else {
            continue;
        };
        let mesh = &ev.get(scene, obj.id, data).mesh;
        let face = hit.as_ref().filter(|h| h.under.id == obj.id);
        let face = face.map(|h| h.face as usize);
        let of = match face {
            Some(f) if mesh.vertex_count() > MANY => f..f + 1,
            None if mesh.vertex_count() > MANY => continue,
            _ => 0..mesh.face_count(),
        };
        for f in of {
            let own = face == Some(f);
            let ring = mesh.face(f);
            let p = |v: u32| m.transform_point3(mesh.positions()[v as usize]);
            for (i, v) in ring.iter().enumerate() {
                let (a, b) = (p(*v), p(ring[(i + 1) % ring.len()]));
                offer(0, a, own);
                offer(1, (a + b) * 0.5, own);
                if let Some(c) = nearest(a, b, o, d) {
                    offer(2, c, own);
                }
            }
        }
    }
    let kinds = [Snap::Corner, Snap::Middle, Snap::Edge];
    if let Some((at, snap)) = best.iter().zip(kinds).find_map(|(b, k)| Some((b.1?, k))) {
        return Some(Spot { at, snap });
    }
    if let Some(h) = hit {
        let at = h.under.at;
        let snap = Snap::Surface;
        return Some(Spot { at, snap });
    }
    let t = -o.z / d.z;
    let p = (o + d * t).with_z(0.0);
    (t.is_finite() && t > 0.0 && p.abs().max_element() < 1e5).then_some(Spot {
        at: p,
        snap: Snap::Ground,
    })
}

/// The point from `a` to `b` nearest to the line through `o` along `d`.
fn nearest(a: Vec3, b: Vec3, o: Vec3, d: Vec3) -> Option<Vec3> {
    let (u, w) = (b - a, a - o);
    let (uu, ud, dd) = (u.length_squared(), u.dot(d), d.length_squared());
    let det = uu * dd - ud * ud;
    // An edge that points at the eye has its ends.
    if det <= 1e-9 * uu * dd {
        return None;
    }
    let t = (ud * d.dot(w) - dd * u.dot(w)) / det;
    Some(a + u * t.clamp(0.0, 1.0))
}

fn in_box(p: Vec2, lo: Vec2, hi: Vec2) -> bool {
    p.cmpge(lo).all() && p.cmple(hi).all()
}

/// The objects that show in a box of the view.
pub fn objects_in(
    scene: &Scene,
    ev: &mut Evaluator,
    view: &View,
    marks: &Marks,
    a: Vec2,
    b: Vec2,
) -> Vec<ObjectId> {
    let (lo, hi) = (a.min(b), a.max(b));
    let places = scene.matrices();
    let inside = |p: Vec3| view.project(p).is_some_and(|p| in_box(p.0, lo, hi));
    let mut out = Vec::new();
    for o in &scene.objects {
        if !scene.is_shown(o.id) {
            continue;
        }
        let hit = match (o.mesh(), places.get(&o.id)) {
            (Some(d), Some(m)) => {
                let mesh = &ev.get(scene, o.id, d).mesh;
                let mut ps = mesh.positions().iter();
                ps.any(|p| inside(m.transform_point3(*p)))
            }
            _ => marks
                .lines
                .iter()
                .any(|l| l.0 == o.id && (inside(l.1) || inside(l.2))),
        };
        if hit {
            out.push(o.id);
        }
    }
    out
}

/// Whether nothing of the mesh is before a point of it.
fn is_open(mesh: &Mesh, place: &Mat4, view: &View, p: Vec3) -> bool {
    let world = place.transform_point3(p);
    let Some((at, _)) = view.project(world) else {
        return false;
    };
    let Some((o, d)) = local(view, at, place) else {
        return true;
    };
    let far = (p - o).dot(d) / d.length_squared();
    meet(mesh, o, d).is_none_or(|(t, _)| t >= far * (1.0 - 2e-3) - 1e-5)
}

/// The part of a mesh nearest to a point of the view, among those a click can select. Hidden parts
/// only count with `through`.
pub fn part_at(
    mesh: &Mesh,
    topo: &Topology,
    place: &Mat4,
    view: &View,
    mode: SelectMode,
    at: Vec2,
    through: bool,
) -> Option<Part> {
    const REACH: f32 = 18.0;
    let face = || {
        let (o, d) = local(view, at, place)?;
        meet(mesh, o, d)
            .filter(|h| h.0 > 0.0)
            .map(|h| Part::Face(h.1))
    };
    if mode == SelectMode::Face {
        return face();
    }
    let flat: Vec<Option<Vec2>> = mesh
        .positions()
        .iter()
        .map(|p| view.project(place.transform_point3(*p)).map(|p| p.0))
        .collect();
    let on = |v: u32| flat.get(v as usize).copied().flatten();
    let mut near: Vec<(f32, Part, Vec3)> = Vec::new();
    if mode == SelectMode::Vertex {
        for (i, p) in flat.iter().enumerate() {
            if let Some(d) = p.map(|p| p.distance(at)).filter(|d| *d < REACH) {
                near.push((d, Part::Vertex(i as u32), mesh.positions()[i]));
            }
        }
    } else {
        for e in &topo.edges {
            let (Some(a), Some(b)) = (on(e.key.0), on(e.key.1)) else {
                continue;
            };
            let (d, t) = to_segment(at, a, b);
            if d < REACH {
                let p = |v: u32| mesh.positions()[v as usize];
                near.push((d, Part::Edge(e.key), p(e.key.0).lerp(p(e.key.1), t)));
            }
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Each look costs a pass over the mesh, so only the nearest few get one.
    near.iter()
        .take(12)
        .find(|n| through || is_open(mesh, place, view, n.2))
        .map(|n| n.1)
}

/// The parts of a mesh in a box of the view: vertices, the edges with both ends in it, or the faces
/// with their middle in it.
pub fn parts_in(
    mesh: &Mesh,
    topo: &Topology,
    place: &Mat4,
    view: &View,
    mode: SelectMode,
    a: Vec2,
    b: Vec2,
    through: bool,
) -> Vec<Part> {
    let (lo, hi) = (a.min(b), a.max(b));
    let inside = |p: Vec3| {
        view.project(place.transform_point3(p))
            .is_some_and(|p| in_box(p.0, lo, hi))
    };
    // Looking at each of very many would take too long; those turned away are left out at least.
    let few = mesh.vertex_count() < 3000;
    let ahead = place.inverse().transform_vector3(view.ahead());
    let eye = place
        .inverse()
        .transform_point3(view.place.w_axis.truncate());
    let faces_us = |f: usize| {
        let to = if view.flat {
            ahead
        } else {
            mesh.face_centre(f) - eye
        };
        mesh.face_normal(f).dot(to) < 0.0
    };
    let turned: BTreeSet<u32> = if through {
        BTreeSet::new()
    } else {
        let all = (0..mesh.face_count()).filter(|f| faces_us(*f));
        all.flat_map(|f| mesh.face(f).iter().copied()).collect()
    };
    let shown = |v: u32| {
        let p = mesh.positions()[v as usize];
        through || (turned.contains(&v) && (!few || is_open(mesh, place, view, p)))
    };
    match mode {
        SelectMode::Face => (0..mesh.face_count())
            .filter(|f| inside(mesh.face_centre(*f)))
            .filter(|f| {
                let c = mesh.face_centre(*f);
                through || (faces_us(*f) && (!few || is_open(mesh, place, view, c)))
            })
            .map(|f| Part::Face(f as u32))
            .collect(),
        _ => {
            let vs: BTreeSet<u32> = (0..mesh.vertex_count() as u32)
                .filter(|v| inside(mesh.positions()[*v as usize]) && shown(*v))
                .collect();
            if mode == SelectMode::Vertex {
                return vs.into_iter().map(Part::Vertex).collect();
            }
            let both = topo.edges.iter().map(|e| e.key);
            both.filter(|e| vs.contains(&e.0) && vs.contains(&e.1))
                .map(Part::Edge)
                .collect()
        }
    }
}
