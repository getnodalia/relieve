// SPDX-License-Identifier: MIT OR Apache-2.0
//! Moving, turning and scaling, objects or parts of a mesh alike.

use super::{edit, Command, Needs};
use crate::params::Params;
use crate::session::Mode;
use crate::{Done, EngineError, Session};
use glam::{IVec3, Mat4, Quat, Vec3};
use relieve_scene::{Evaluator, ObjectId, Transform};
use serde_json::json;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

pub(super) const LIST: &[Command] = &[
    edit(
        "transform.move",
        "Move",
        "Transform",
        "G",
        Needs::Selection,
        "by: metres along X, Y and Z; local: along the active object's own axes (false); \
         proportional: in edit mode, takes what is within this many metres along (0)",
        shift,
    )
    .adjustable(),
    edit(
        "transform.rotate",
        "Rotate",
        "Transform",
        "R",
        Needs::Selection,
        "angle: degrees; axis: the direction to turn around ([0, 0, 1]); \
         local: the axis is the active object's own (false); \
         pivot: the point that stays (the middle of the selection); \
         proportional: in edit mode, takes what is within this many metres along (0)",
        rotate,
    )
    .adjustable(),
    edit(
        "transform.scale",
        "Scale",
        "Transform",
        "S",
        Needs::Selection,
        "by: factors along X, Y and Z, or one for all; \
         pivot: the point that stays (the middle of the selection); \
         proportional: in edit mode, takes what is within this many metres along (0)",
        scale,
    )
    .adjustable(),
    edit(
        "transform.set",
        "Set transform",
        "",
        "",
        Needs::Nothing,
        "object: its number or name (the active one); location: metres; rotation: degrees; \
         scale: factors",
        set,
    ),
    edit(
        "transform.size",
        "Set size",
        "",
        "",
        Needs::Nothing,
        "object: its number or name (the active one); \
         size: metres along its own X, Y and Z, by scaling it",
        size,
    ),
    edit(
        "transform.apply",
        "Apply transform",
        "Transform",
        "Ctrl+A",
        Needs::Objects,
        "location: takes it in (true); rotation: takes it in (true); scale: takes it in (true)",
        apply,
    ),
    edit(
        "transform.origin",
        "Origin to geometry",
        "Transform",
        "",
        Needs::Objects,
        "",
        origin,
    ),
];

impl Session {
    /// The middle of what is selected, in the world.
    pub fn pivot(&self) -> Option<Vec3> {
        let places = self.scene().matrices();
        let points: Vec<Vec3> = match self.mode() {
            Mode::Object => self
                .selected()
                .iter()
                .filter_map(|i| places.get(i))
                .map(|m| m.w_axis.truncate())
                .collect(),
            Mode::Edit(id) => {
                let (at, mesh) = (places.get(&id)?, &self.editing().ok()?.1.mesh);
                self.parts()
                    .verts
                    .iter()
                    .filter_map(|v| mesh.positions().get(*v as usize))
                    .map(|p| at.transform_point3(*p))
                    .collect()
            }
        };
        let n = points.len() as f32;
        (n > 0.0).then(|| points.into_iter().sum::<Vec3>() / n)
    }

    /// How the active object is turned in the world.
    pub fn turn(&self) -> Quat {
        self.active()
            .and_then(|o| self.scene().matrices().get(&o.id).copied())
            .map(|m| m.to_scale_rotation_translation().1)
            .filter(|q| q.is_finite() && q.is_normalized())
            .unwrap_or(Quat::IDENTITY)
    }

    /// The selected objects that do not hang from other selected ones.
    fn tops(&self) -> Vec<ObjectId> {
        let all: HashSet<ObjectId> = self.selected().iter().copied().collect();
        let parent = |id| self.scene().object(id).and_then(|o| o.parent);
        self.selected()
            .iter()
            .copied()
            .filter(|id| {
                let mut at = parent(*id);
                for _ in 0..=self.scene().objects.len() {
                    match at {
                        Some(p) if all.contains(&p) => return false,
                        Some(p) => at = parent(p),
                        None => break,
                    }
                }
                true
            })
            .collect()
    }
}

/// Changes the selected vertices, and those near them less and less, through `change` in the
/// world, which gets the point and how much of the change it takes.
fn parts(s: &mut Session, p: Params<'_>, change: impl Fn(Vec3, f32) -> Vec3) -> Done {
    let near = p.f32("proportional", 0.0)?.max(0.0);
    let (id, data) = s.editing()?;
    let at = s.scene().matrices().get(&id).copied().unwrap_or_default();
    let back = at.inverse();
    if !back.is_finite() {
        return Err(
            "the object is flat, so its mesh cannot be moved; reset its scale first".into(),
        );
    }
    let mut mesh = (*data.mesh).clone();
    let world: Vec<Vec3> = mesh
        .positions()
        .iter()
        .map(|p| at.transform_point3(*p))
        .collect();
    let share = share_of(&world, &s.parts().verts, near);
    mesh.map_positions(|i, p| {
        if share[i] <= 0.0 {
            return p;
        }
        back.transform_point3(change(world[i], share[i]))
    });
    if mesh.positions().iter().any(|p| !p.is_finite()) {
        return Err("that is too far".into());
    }
    s.put_mesh(mesh)?;
    Ok(json!({ "vertices": s.parts().verts.len() }))
}

/// How much each point takes of a change: all if picked, less with the distance to the nearest
/// picked one, none past `near`.
fn share_of(at: &[Vec3], picked: &BTreeSet<u32>, near: f32) -> Vec<f32> {
    let mut share = vec![0.0; at.len()];
    for v in picked {
        if let Some(s) = share.get_mut(*v as usize) {
            *s = 1.0;
        }
    }
    if near <= 0.0 {
        return share;
    }
    // Picked points in cells as wide as the reach, so that only neighbours are looked at.
    let cell = |p: Vec3| (p / near).floor().as_ivec3();
    let mut cells: HashMap<IVec3, Vec<Vec3>> = HashMap::new();
    for p in picked.iter().filter_map(|v| at.get(*v as usize)) {
        cells.entry(cell(*p)).or_default().push(*p);
    }
    for (s, p) in share.iter_mut().zip(at).filter(|(s, _)| **s == 0.0) {
        let c = cell(*p);
        let mut best = near * near;
        for i in 0..27 {
            let d = IVec3::new(i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1);
            for q in cells.get(&c.saturating_add(d)).into_iter().flatten() {
                best = best.min(q.distance_squared(*p));
            }
        }
        let t = 1.0 - best.sqrt() / near;
        *s = t * t * (3.0 - 2.0 * t);
    }
    share
}

/// Changes the place of the selected objects in the world.
fn objects(s: &mut Session, change: impl Fn(Mat4) -> Mat4) -> Done {
    let places = s.scene().matrices();
    let tops = s.tops();
    for id in &tops {
        let (Some(at), Some(o)) = (places.get(id).copied(), s.scene().object(*id)) else {
            continue;
        };
        let base = base_of(&places, o.parent);
        let (t, _) = Transform::from_matrix(base.inverse() * change(at));
        put(s, *id, t)?;
    }
    Ok(json!({ "objects": tops }))
}

fn base_of(places: &HashMap<ObjectId, Mat4>, parent: Option<ObjectId>) -> Mat4 {
    parent
        .and_then(|p| places.get(&p).copied())
        .unwrap_or_default()
}

fn put(s: &mut Session, id: ObjectId, t: Transform) -> Result<(), EngineError> {
    let small = |v: Vec3| v.abs().max_element() < 1e9;
    if !t.is_finite() || !small(t.location) || !small(t.scale) {
        return Err("that is too far".into());
    }
    if let Some(o) = s.scene_mut().object_mut(id) {
        o.transform = t;
    }
    Ok(())
}

fn shift(s: &mut Session, p: Params<'_>) -> Done {
    let mut by = p.vec3("by")?.unwrap_or_default();
    if p.flag("local", false)? {
        by = s.turn() * by;
    }
    match s.mode() {
        Mode::Edit(_) => parts(s, p, |v, k| v + by * k),
        Mode::Object => objects(s, |m| Mat4::from_translation(by) * m),
    }
}

fn pivot(s: &Session, p: Params<'_>) -> Result<Vec3, EngineError> {
    Ok(p.vec3("pivot")?.or_else(|| s.pivot()).unwrap_or_default())
}

fn rotate(s: &mut Session, p: Params<'_>) -> Done {
    let angle = p.f32("angle", 0.0)?.to_radians();
    let mut axis = p
        .vec3("axis")?
        .unwrap_or(Vec3::Z)
        .try_normalize()
        .ok_or("“axis” must point somewhere, as [0, 0, 1]")?;
    if p.flag("local", false)? {
        axis = s.turn() * axis;
    }
    let mid = pivot(s, p)?;
    match s.mode() {
        Mode::Edit(_) => parts(s, p, |v, k| {
            mid + Quat::from_axis_angle(axis, angle * k) * (v - mid)
        }),
        Mode::Object => {
            let turn = Mat4::from_translation(mid)
                * Mat4::from_axis_angle(axis, angle)
                * Mat4::from_translation(-mid);
            objects(s, |m| turn * m)
        }
    }
}

fn scale(s: &mut Session, p: Params<'_>) -> Done {
    let by = match p.get("by") {
        Some(v) if v.is_number() => Vec3::splat(p.f32("by", 1.0)?),
        _ => p.vec3("by")?.unwrap_or(Vec3::ONE),
    };
    let mid = pivot(s, p)?;
    if matches!(s.mode(), Mode::Edit(_)) {
        return parts(s, p, |v, k| mid + (v - mid) * Vec3::ONE.lerp(by, k));
    }
    // An object is scaled along its own axes: along others it would have to be skewed.
    let places = s.scene().matrices();
    let tops = s.tops();
    for id in &tops {
        let (Some(at), Some(o)) = (places.get(id), s.scene().object(*id)) else {
            continue;
        };
        let mut t = o.transform;
        let to = mid + (at.w_axis.truncate() - mid) * by;
        t.location = base_of(&places, o.parent).inverse().transform_point3(to);
        t.scale *= by;
        put(s, *id, t)?;
    }
    Ok(json!({ "objects": tops }))
}

fn set(s: &mut Session, p: Params<'_>) -> Done {
    let id = super::object::target(s, p)?;
    let mut t = s
        .scene()
        .object(id)
        .map(|o| o.transform)
        .unwrap_or_default();
    if let Some(v) = p.vec3("location")? {
        t.location = v;
    }
    if let Some(v) = p.vec3("rotation")? {
        t.rotation = v * (std::f32::consts::PI / 180.0);
    }
    if let Some(v) = p.vec3("scale")? {
        t.scale = v;
    }
    put(s, id, t)?;
    Ok(json!({ "object": id }))
}

fn size(s: &mut Session, p: Params<'_>) -> Done {
    let id = super::object::target(s, p)?;
    let to = p.vec3("size")?.ok_or("give “size”")?;
    if to.min_element() < 0.0 {
        return Err("a size cannot be below zero".into());
    }
    let now = s
        .size_of(&mut Evaluator::default(), id)
        .ok_or("only meshes have a size")?;
    let mut t = s
        .scene()
        .object(id)
        .map(|o| o.transform)
        .unwrap_or_default();
    for i in 0..3 {
        if (to[i] - now[i]).abs() <= now[i] * 1e-6 {
            continue;
        }
        if now[i] <= 1e-9 || to[i] <= 1e-9 {
            return Err("what is flat cannot be made thicker, nor the other way".into());
        }
        t.scale[i] *= to[i] / now[i];
    }
    put(s, id, t)?;
    Ok(json!({ "object": id, "scale": t.scale }))
}

/// Gives an object another transform and moves its mesh and children so that nothing seems to
/// change.
fn rebase(s: &mut Session, id: ObjectId, t: Transform) -> Result<(), EngineError> {
    let Some(o) = s.scene().object(id) else {
        return Ok(());
    };
    let m = t.matrix().inverse() * o.transform.matrix();
    if !m.is_finite() || m.determinant() == 0.0 {
        return Err(EngineError(format!("“{}” has no size", o.name)));
    }
    if let Some(d) = s.scene_mut().object_mut(id).and_then(|o| o.mesh_mut()) {
        let mut mesh = (*d.mesh).clone();
        mesh.transform(m);
        d.mesh = Arc::new(mesh);
    }
    for o in &mut s.scene_mut().objects {
        if o.id == id {
            o.transform = t;
        } else if o.parent == Some(id) {
            o.transform = Transform::from_matrix(m * o.transform.matrix()).0;
        }
    }
    Ok(())
}

fn meshes(s: &Session) -> Result<Vec<ObjectId>, EngineError> {
    let ids: Vec<ObjectId> = s
        .selected()
        .iter()
        .copied()
        .filter(|i| s.scene().object(*i).is_some_and(|o| o.mesh().is_some()))
        .collect();
    if ids.is_empty() {
        return Err("this only works on meshes; select one".into());
    }
    Ok(ids)
}

fn apply(s: &mut Session, p: Params<'_>) -> Done {
    let flags = [
        p.flag("location", true)?,
        p.flag("rotation", true)?,
        p.flag("scale", true)?,
    ];
    let ids = meshes(s)?;
    for id in &ids {
        let Some(mut t) = s.scene().object(*id).map(|o| o.transform) else {
            continue;
        };
        if flags[0] {
            t.location = Vec3::ZERO;
        }
        if flags[1] {
            t.rotation = Vec3::ZERO;
        }
        if flags[2] {
            t.scale = Vec3::ONE;
        }
        rebase(s, *id, t)?;
    }
    Ok(json!({ "objects": ids }))
}

fn origin(s: &mut Session, _: Params<'_>) -> Done {
    let ids = meshes(s)?;
    for id in &ids {
        let Some(o) = s.scene().object(*id) else {
            continue;
        };
        let Some((lo, hi)) = o.mesh().and_then(|m| m.mesh.bounds()) else {
            continue;
        };
        let mut t = o.transform;
        t.location = t.matrix().transform_point3((lo + hi) * 0.5);
        rebase(s, *id, t)?;
    }
    Ok(json!({ "objects": ids }))
}
