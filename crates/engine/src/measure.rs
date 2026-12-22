// SPDX-License-Identifier: MIT OR Apache-2.0
//! How large, how far and at what angle things are, in the world and after the modifiers.

use crate::{Mode, Session};
use glam::{DVec3, Mat4, Vec3};
use relieve_mesh::{Mesh, Selection, Topology};
use relieve_scene::{Evaluator, ObjectId};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// How much there is of something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Amount {
    /// Metres.
    Length(f64),
    /// Metres along X, Y and Z.
    Along(DVec3),
    /// Square metres.
    Area(f64),
    /// Cubic metres.
    Volume(f64),
    /// Degrees.
    Angle(f64),
}

/// One thing measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// Its name for programs.
    pub key: &'static str,
    /// Its name for people, in English.
    pub label: &'static str,
    /// How much.
    pub amount: Amount,
}

fn one(key: &'static str, label: &'static str, amount: Amount) -> Reading {
    Reading { key, label, amount }
}

/// The readings as an object, in metres and degrees.
pub(crate) fn told(list: &[Reading]) -> Value {
    let fields = list.iter().map(|r| {
        let v = match r.amount {
            Amount::Length(v) | Amount::Area(v) | Amount::Volume(v) | Amount::Angle(v) => json!(v),
            Amount::Along(v) => json!(v.to_array()),
        };
        (r.key.to_owned(), v)
    });
    Value::Object(fields.collect::<Map<_, _>>())
}

/// The angle between two directions in degrees, or `None` if one has no length.
fn angle(a: DVec3, b: DVec3) -> Option<f64> {
    let (a, b) = (a.try_normalize()?, b.try_normalize()?);
    // Right for small angles too, where the arc cosine is not.
    Some(a.cross(b).length().atan2(a.dot(b)).to_degrees())
}

/// Distances along a path of points, and the angle at the middle one of three.
pub fn between(points: &[Vec3]) -> Vec<Reading> {
    let p: Vec<DVec3> = points.iter().map(|p| p.as_dvec3()).collect();
    let mut out = Vec::new();
    if let [a, b] = p[..] {
        out.push(one("distance", "Distance", Amount::Length(a.distance(b))));
        out.push(one("along", "Along the axes", Amount::Along((b - a).abs())));
    } else if p.len() > 2 {
        let sum = p.windows(2).map(|w| w[0].distance(w[1])).sum();
        out.push(one("length", "Length", Amount::Length(sum)));
        if let [a, b, c] = p[..] {
            if let Some(v) = angle(a - b, c - b) {
                out.push(one("angle", "Angle", Amount::Angle(v)));
            }
        }
    }
    out
}

fn span(points: impl Iterator<Item = Vec3>) -> Option<DVec3> {
    let (lo, hi) = points.fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
    lo.cmple(hi).all().then(|| hi.as_dvec3() - lo.as_dvec3())
}

/// A mesh's size along its own axes, as large as it is in the world.
pub(crate) fn own_size(mesh: &Mesh, at: Mat4) -> Vec3 {
    let (lo, hi) = mesh.bounds().unwrap_or_default();
    let k = Vec3::new(
        at.x_axis.truncate().length(),
        at.y_axis.truncate().length(),
        at.z_axis.truncate().length(),
    );
    (hi - lo) * k
}

fn parts(mesh: &Mesh, topo: &Topology, s: &Selection, at: Mat4) -> Vec<Reading> {
    let p = |v: u32| {
        let v = mesh.positions().get(v as usize).copied();
        at.transform_point3(v.unwrap_or_default())
    };
    let d = |v: u32| p(v).as_dvec3();
    let mut out = Vec::new();
    if !s.faces.is_empty() {
        // Twice the area, along the normal.
        let wide = |f: u32| {
            let face = mesh.face(f as usize);
            let o = face.first().map_or(DVec3::ZERO, |v| d(*v));
            face.windows(2)
                .map(|w| (d(w[0]) - o).cross(d(w[1]) - o))
                .sum::<DVec3>()
        };
        let faces: Vec<u32> = s
            .faces
            .iter()
            .copied()
            .filter(|f| (*f as usize) < mesh.face_count())
            .collect();
        let area = faces.iter().map(|f| wide(*f).length() * 0.5).sum();
        out.push(one("area", "Area", Amount::Area(area)));
        let round = topo
            .edges
            .iter()
            .filter(|e| e.faces.iter().filter(|f| s.faces.contains(f)).count() == 1)
            .map(|e| d(e.key.0).distance(d(e.key.1)))
            .sum();
        out.push(one("perimeter", "Perimeter", Amount::Length(round)));
        if let [a, b] = faces[..] {
            let (n, m) = (wide(a), wide(b));
            if let Some(v) = angle(n, m) {
                out.push(one("angle", "Angle", Amount::Angle(v)));
                // Side by side, or face to face, they have a distance.
                if !(0.01..=179.99).contains(&v) {
                    let first = |f: u32| mesh.face(f as usize).first().map(|v| d(*v));
                    if let (Some(a), Some(b)) = (first(a), first(b)) {
                        let far = (b - a).dot(n.normalize_or_zero()).abs();
                        out.push(one("distance", "Distance", Amount::Length(far)));
                    }
                }
            }
        }
    } else if !s.edges.is_empty() {
        let edges: Vec<_> = s.edges.iter().copied().collect();
        let sum = edges.iter().map(|e| d(e.0).distance(d(e.1))).sum();
        out.push(one("length", "Length", Amount::Length(sum)));
        if let [a, b] = edges[..] {
            let ends = |e: (u32, u32), from: u32| {
                let to = if e.0 == from { e.1 } else { e.0 };
                d(to) - d(from)
            };
            let shared = [a.0, a.1].into_iter().find(|v| *v == b.0 || *v == b.1);
            let v = match shared {
                Some(v) => angle(ends(a, v), ends(b, v)),
                // Lines apart have no ends to turn from: the smaller angle.
                None => angle(d(a.1) - d(a.0), d(b.1) - d(b.0)).map(|v| v.min(180.0 - v)),
            };
            if let Some(v) = v {
                out.push(one("angle", "Angle", Amount::Angle(v)));
            }
        }
    }
    let all: Vec<u32> = s.verts.iter().copied().collect();
    match all[..] {
        [] => {}
        [v] => out.push(one("position", "Position", Amount::Along(d(v)))),
        [a, b] => {
            // An edge between them has said how long it is.
            let list = between(&[p(a), p(b)]);
            out.extend(list.into_iter().skip(usize::from(!s.edges.is_empty())));
        }
        _ => {
            if let Some(v) = span(all.iter().map(|v| p(*v))) {
                out.push(one("size", "Size", Amount::Along(v)));
            }
        }
    }
    out
}

fn objects(s: &Session, ev: &mut Evaluator, places: &HashMap<ObjectId, Mat4>) -> Vec<Reading> {
    let scene = s.scene();
    let mut out = Vec::new();
    if let [a, b] = s.selected() {
        if let (Some(a), Some(b)) = (places.get(a), places.get(b)) {
            let ends = [a.w_axis.truncate(), b.w_axis.truncate()];
            out.extend(between(&ends));
        }
    }
    let (mut area, mut volume, mut any) = (0.0, Some(0.0), false);
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for id in s.selected() {
        let (Some(d), Some(at)) = (scene.object(*id).and_then(|o| o.mesh()), places.get(id)) else {
            continue;
        };
        let mut mesh = (*ev.get(scene, *id, d).mesh).clone();
        let Some(_) = mesh.bounds() else { continue };
        mesh.transform(*at);
        if let Some((a, b)) = mesh.bounds() {
            (lo, hi) = (lo.min(a), hi.max(b));
        }
        any = true;
        area += mesh.area();
        // What is open holds nothing.
        volume = volume
            .filter(|_| Topology::new(&mesh).is_closed())
            .map(|v| v + mesh.volume().abs());
    }
    if any {
        let size = hi.as_dvec3() - lo.as_dvec3();
        out.push(one("size", "Total size", Amount::Along(size)));
        out.push(one("area", "Area", Amount::Area(area)));
        if let Some(v) = volume {
            out.push(one("volume", "Volume", Amount::Volume(v)));
        }
    }
    out
}

impl Session {
    /// What can be measured of what is selected: objects as they look, or parts of the mesh that is
    /// edited. Slow for large meshes: the window keeps the answer until something changes.
    pub fn measure(&self, ev: &mut Evaluator) -> Vec<Reading> {
        let places = self.scene().matrices();
        match (self.mode(), self.editing()) {
            (Mode::Edit(_), Ok((id, d))) => {
                let at = places.get(&id).copied().unwrap_or_default();
                parts(&d.mesh, &Topology::new(&d.mesh), self.parts(), at)
            }
            _ => objects(self, ev, &places),
        }
    }

    /// How large an object's mesh is along its own axes, after its modifiers.
    pub fn size_of(&self, ev: &mut Evaluator, id: ObjectId) -> Option<Vec3> {
        let d = self.scene().object(id)?.mesh()?;
        let mesh = &ev.get(self.scene(), id, d).mesh;
        Some(own_size(mesh, self.scene().matrix(id)))
    }
}
