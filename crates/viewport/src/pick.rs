// SPDX-License-Identifier: MIT OR Apache-2.0
//! What is under the pointer.

use crate::eye::View;
use crate::marks::Marks;
use glam::{Mat4, Vec2, Vec3};
use relieve_mesh::{EdgeKey, Mesh, SelectMode, Topology};
use relieve_scene::{Evaluator, ObjectId, Scene};
use std::collections::BTreeSet;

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
    let (lo, hi) = mesh.bounds()?;
    // Against the box first. A little larger, so that flat things have a thickness.
    let pad = (hi - lo).max_element() * 1e-4 + 1e-6;
    let (a, b) = ((lo - pad - o) / d, (hi + pad - o) / d);
    let near = a.min(b).max_element();
    let far = a.max(b).min_element();
    // A NaN, from a ray along a side, must not count as a miss.
    if near > far {
        return None;
    }
    let p = mesh.positions();
    let mut best: Option<(f32, u32)> = None;
    for f in 0..mesh.face_count() {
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
                best = Some((t, f as u32));
            }
        });
    }
    best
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
    surface_at(scene, ev, view, at, None).map(|u| u.0)
}

/// The nearest surface under a point, and how far.
fn surface_at(
    scene: &Scene,
    ev: &mut Evaluator,
    view: &View,
    at: Vec2,
    skip: Option<ObjectId>,
) -> Option<(Under, f32)> {
    let places = scene.matrices();
    let mut best: Option<(Under, f32)> = None;
    for o in &scene.objects {
        let (Some(d), Some(m)) = (o.mesh(), places.get(&o.id)) else {
            continue;
        };
        if skip == Some(o.id) || !scene.is_shown(o.id) {
            continue;
        }
        let Some((from, along)) = local(view, at, m) else {
            continue;
        };
        if let Some((t, _)) = meet(&ev.get(scene, o.id, d).mesh, from, along) {
            if t > 0.0 && best.is_none_or(|b| t < b.1) {
                let at = m.transform_point3(from + along * t);
                best = Some((Under { id: o.id, at }, t));
            }
        }
    }
    best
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
