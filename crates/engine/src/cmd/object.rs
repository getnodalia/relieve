// SPDX-License-Identifier: MIT OR Apache-2.0
//! Whole objects: adding them, their tree, lights and cameras.

use super::select::{find, with_children};
use super::{edit, Command, Needs};
use crate::params::{patched, Params};
use crate::session::Mode;
use crate::{Done, EngineError, Session};
use glam::{Mat4, Vec3};
use relieve_mesh::{self as mesh, boolean, BooleanKind, Mesh};
use relieve_scene::{
    Camera, CameraKind, Evaluator, Light, LightKind, MaterialId, MeshData, ObjectId, ObjectKind,
    Transform, MAX_OBJECTS,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) const LIST: &[Command] = &[
    edit(
        "object.add",
        "Add mesh",
        "Add",
        "Shift+A",
        Needs::Nothing,
        "kind: cube, plane, grid, circle, cylinder, cone, sphere, icosphere, torus or monolith \
         (cube); size: metres across (2); height: of a cylinder or a cone (as size); \
         segments: around (32, a grid 10); rings: of a sphere (16), or around the tube of a torus \
         (12); inner: the tube of a torus, as a share of the whole (0.25); \
         location: where ([0, 0, 0]); name: what it is called",
        add,
    )
    .adjustable(),
    edit(
        "light.add",
        "Add light",
        "Add",
        "",
        Needs::ObjectMode,
        "kind: point, sun, spot or area (point); power: watts, or watts per square metre for a \
         sun; color: red, green and blue from 0 to 1 ([1, 1, 1]); location: where ([3, -3, 5]); \
         target: where it points ([0, 0, 0]); name: what it is called",
        add_light,
    )
    .adjustable(),
    edit(
        "camera.add",
        "Add camera",
        "Add",
        "",
        Needs::ObjectMode,
        "location: where ([7, -7, 5]); target: where it looks ([0, 0, 0]); name: what it is called",
        |s, p| {
            let kind = ObjectKind::Camera(Camera::default());
            put(s, p, "Camera", kind, Some(Vec3::new(7.0, -7.0, 5.0)))
        },
    )
    .adjustable(),
    edit(
        "empty.add",
        "Add empty",
        "Add",
        "",
        Needs::ObjectMode,
        "location: where ([0, 0, 0]); name: what it is called",
        |s, p| put(s, p, "Empty", ObjectKind::Empty, None),
    )
    .adjustable(),
    edit(
        "object.delete",
        "Delete",
        "Object",
        "X",
        Needs::Objects,
        "children: with everything that hangs from it (false)",
        delete,
    ),
    edit(
        "object.duplicate",
        "Duplicate",
        "Object",
        "Shift+D",
        Needs::Objects,
        "by: metres to move the copies ([0, 0, 0])",
        duplicate,
    )
    .adjustable(),
    edit(
        "object.join",
        "Join",
        "Object",
        "Ctrl+J",
        Needs::Objects,
        "",
        join,
    ),
    edit(
        "object.boolean",
        "Combine solids",
        "",
        "",
        Needs::Objects,
        "operation: union, difference or intersection (difference), of the active mesh with the \
         other selected ones; keep: whether the others stay (false)",
        combine,
    ),
    edit(
        "object.set",
        "Set object",
        "",
        "",
        Needs::Nothing,
        "object: its number or name (the active one); name: a new name; \
         visible: in the viewport; rendered: in pictures",
        set,
    ),
    edit(
        "object.hide",
        "Hide",
        "Object",
        "H",
        Needs::Objects,
        "",
        |s, _| {
            for id in s.selected().to_vec() {
                if let Some(o) = s.scene_mut().object_mut(id) {
                    o.visible = false;
                }
            }
            s.set_selected(Vec::new());
            Ok(Value::Null)
        },
    ),
    edit(
        "object.showAll",
        "Show all",
        "Object",
        "Alt+H",
        Needs::ObjectMode,
        "",
        |s, _| {
            for o in &mut s.scene_mut().objects {
                o.visible = true;
            }
            Ok(Value::Null)
        },
    ),
    edit(
        "object.parent",
        "Parent to active",
        "Object",
        "Ctrl+P",
        Needs::Objects,
        "to: the number or name of the parent (the active one), or false for none",
        parent,
    ),
    edit(
        "object.shade",
        "Shade smooth",
        "Object",
        "",
        Needs::Mesh,
        "smooth: or flat (true); angle: edges that turn more than this many degrees stay sharp \
         (180)",
        shade,
    )
    .adjustable(),
    edit(
        "object.bake",
        "Turn nodes into pictures",
        "Object",
        "",
        Needs::Objects,
        "size: how many pixels wide the pictures are (1024)",
        bake,
    ),
    edit(
        "light.set",
        "Set light",
        "",
        "",
        Needs::Nothing,
        "object: its number or name (the active one); type: sun, point, spot or area; \
         color: red, green and blue; power: watts; angle: of a sun or a spot, in degrees; \
         radius: of a point or a spot; blend: of a spot; width: of an area; height: of an area",
        set_light,
    )
    .open(),
    edit(
        "camera.set",
        "Set camera",
        "",
        "",
        Needs::Nothing,
        "object: its number or name (the active one); focal: millimetres over a 36 mm frame; \
         size: metres across, for one without perspective; near: metres; far: metres; \
         focus: metres; fStop: 0 for everything sharp",
        set_camera,
    ),
    edit(
        "camera.active",
        "Use this camera",
        "",
        "",
        Needs::Nothing,
        "object: its number or name (the active one)",
        |s, p| {
            let id = target(s, p)?;
            let kind = s.scene().object(id).map(|o| &o.kind);
            if !matches!(kind, Some(ObjectKind::Camera(_))) {
                return Err("that is not a camera".into());
            }
            s.scene_mut().camera = Some(id);
            Ok(json!({ "camera": id }))
        },
    ),
];

/// The object the parameters name, or the active one.
pub(super) fn target(s: &Session, p: Params<'_>) -> Result<ObjectId, EngineError> {
    match p.get("object") {
        Some(v) => find(s, v),
        None => s
            .active()
            .map(|o| o.id)
            .ok_or_else(|| "select an object, or name one in “object”".into()),
    }
}

/// Adds an object and selects it. With `from`, it is there by default and looks at the target.
fn put(s: &mut Session, p: Params<'_>, name: &str, kind: ObjectKind, from: Option<Vec3>) -> Done {
    if s.scene().objects.len() >= MAX_OBJECTS {
        return Err("the scene is full".into());
    }
    let at = p.vec3("location")?;
    let t = match from {
        Some(f) => Transform::looking(at.unwrap_or(f), p.vec3("target")?.unwrap_or_default()),
        None => Transform::at(at.unwrap_or_default()),
    };
    let name = match p.text("name")?.filter(|n| !n.is_empty()) {
        Some(n) => n.to_owned(),
        None => s.called(name),
    };
    let id = s.scene_mut().add(&name, kind, t, None);
    s.set_selected(vec![id]);
    Ok(json!({ "object": id }))
}

const SHAPES: [&str; 10] = [
    "cube",
    "plane",
    "grid",
    "circle",
    "cylinder",
    "cone",
    "sphere",
    "icosphere",
    "torus",
    "monolith",
];

fn add(s: &mut Session, p: Params<'_>) -> Done {
    let kind = p.choice("kind", &SHAPES)?;
    let size = p.size("size", 2.0)?;
    let (r, height) = (size * 0.5, p.size("height", size)?);
    let seg = p.count("segments", if kind == "grid" { 10 } else { 32 }, 1, 1024)?;
    let rings = p.count("rings", if kind == "torus" { 12 } else { 16 }, 2, 512)?;
    let around = seg.max(3);
    let (name, m) = match kind {
        "plane" => ("Plane", mesh::plane(size)),
        "grid" => ("Grid", mesh::grid(size, size, seg, seg)),
        "circle" => ("Circle", mesh::circle(r, around)),
        "cylinder" => ("Cylinder", mesh::cylinder(r, height, around)),
        "cone" => ("Cone", mesh::cone(r, 0.0, height, around)),
        "sphere" => ("Sphere", mesh::uv_sphere(r, around, rings)),
        "icosphere" => ("Icosphere", mesh::ico_sphere(r, 3)),
        "torus" => {
            let tube = r * p.f32("inner", 0.25)?.clamp(0.01, 0.5);
            ("Torus", mesh::torus(r - tube, tube, around, rings.max(3)))
        }
        "monolith" => ("Monolith", mesh::monolith(size)),
        _ => ("Cube", mesh::cube(size)),
    };
    if let Mode::Edit(id) = s.mode() {
        return add_inside(s, p, id, m);
    }
    put(s, p, name, ObjectKind::Mesh(MeshData::new(m)), None)
}

/// In edit mode a new shape becomes part of the mesh, at a place in the world.
fn add_inside(s: &mut Session, p: Params<'_>, id: ObjectId, mut m: Mesh) -> Done {
    let at = p.vec3("location")?.unwrap_or_default();
    let back = s
        .scene()
        .matrices()
        .get(&id)
        .copied()
        .unwrap_or_default()
        .inverse();
    if !back.is_finite() {
        return Err("the object is flat; reset its scale first".into());
    }
    m.transform(back * Mat4::from_translation(at));
    let mut all = (*s.editing()?.1.mesh).clone();
    let first = all.face_count() as u32;
    all.append(&m, 0)?;
    let new = (first..all.face_count() as u32).collect();
    super::parts::finish_faces(s, all, new)
}

fn starting_light(kind: &str) -> Light {
    let (kind, power) = match kind {
        "sun" => (LightKind::Sun { angle: 0.53 }, 3.0),
        "spot" => {
            let kind = LightKind::Spot {
                radius: 0.1,
                angle: 45.0,
                blend: 0.15,
            };
            (kind, 600.0)
        }
        "area" => {
            let kind = LightKind::Area {
                width: 1.0,
                height: 1.0,
            };
            (kind, 300.0)
        }
        _ => (LightKind::Point { radius: 0.1 }, 600.0),
    };
    Light {
        kind,
        color: Vec3::ONE,
        power,
    }
}

const LIGHTS: [&str; 4] = ["point", "sun", "spot", "area"];

fn add_light(s: &mut Session, p: Params<'_>) -> Done {
    let kind = p.choice("kind", &LIGHTS)?;
    let mut l = starting_light(kind);
    l.power = p.f32("power", l.power)?.max(0.0);
    l.color = p
        .vec3("color")?
        .unwrap_or(l.color)
        .clamp(Vec3::ZERO, Vec3::ONE);
    let name = match kind {
        "sun" => "Sun",
        "spot" => "Spot",
        "area" => "Area light",
        _ => "Light",
    };
    let from = Some(Vec3::new(3.0, -3.0, 5.0));
    put(s, p, name, ObjectKind::Light(l), from)
}

fn delete(s: &mut Session, p: Params<'_>) -> Done {
    let ids = if p.flag("children", false)? {
        with_children(s, s.selected())
    } else {
        s.selected().to_vec()
    };
    let gone: HashSet<ObjectId> = ids.into_iter().collect();
    s.scene_mut().remove(&gone);
    s.set_selected(Vec::new());
    Ok(json!({ "deleted": gone.len() }))
}

fn duplicate(s: &mut Session, p: Params<'_>) -> Done {
    let by = p.vec3("by")?.unwrap_or_default();
    let ids = s.selected().to_vec();
    if s.scene().objects.len() + ids.len() > MAX_OBJECTS {
        return Err("the scene is full".into());
    }
    let places = s.scene().matrices();
    let mut new: HashMap<ObjectId, ObjectId> = HashMap::new();
    for o in ids
        .iter()
        .filter_map(|i| s.scene().object(*i))
        .cloned()
        .collect::<Vec<_>>()
    {
        let copy = s.scene_mut().add(&o.name, o.kind, o.transform, o.parent);
        if let Some(c) = s.scene_mut().object_mut(copy) {
            c.rendered = o.rendered;
        }
        new.insert(o.id, copy);
    }
    for copy in new.values() {
        let Some(o) = s.scene_mut().object_mut(*copy) else {
            continue;
        };
        // A copy hangs from the copy of its parent, which moves already.
        if let Some(p) = o.parent.and_then(|p| new.get(&p)) {
            o.parent = Some(*p);
            continue;
        }
        let base = o
            .parent
            .and_then(|p| places.get(&p).copied())
            .unwrap_or_default();
        let to = o.transform.location + base.inverse().transform_vector3(by);
        if !to.is_finite() {
            return Err("that is too far".into());
        }
        o.transform.location = to;
    }
    let out: Vec<ObjectId> = ids.iter().filter_map(|i| new.get(i).copied()).collect();
    s.set_selected(out.clone());
    Ok(json!({ "objects": out }))
}

/// The active mesh as edited with its slots, and the other selected ones as it sees them with
/// all their modifiers. Each has a slot at least.
struct Together {
    id: ObjectId,
    main: (Mesh, Vec<Option<MaterialId>>),
    others: Vec<(ObjectId, Mesh, Vec<Option<MaterialId>>)>,
}

fn together(s: &Session) -> Result<Together, EngineError> {
    let id = s.active().map(|o| o.id).ok_or("select meshes first")?;
    let main = s
        .scene()
        .object(id)
        .and_then(|o| o.mesh())
        .ok_or("the active object is not a mesh")?;
    let into = s.scene().matrix(id).inverse();
    if !into.is_finite() {
        return Err("the active object has no size".into());
    }
    let slots = |of: &[Option<MaterialId>]| match of {
        [] => vec![None],
        all => all.to_vec(),
    };
    let mut ev = Evaluator::default();
    let mut others = Vec::new();
    for o in s.selected().iter().copied().filter(|i| *i != id) {
        let Some(d) = s.scene().object(o).and_then(|o| o.mesh()) else {
            continue;
        };
        let mut m: Mesh = (*ev.get(s.scene(), o, d).mesh).clone();
        m.transform(into * s.scene().matrix(o));
        others.push((o, m, slots(&d.slots)));
    }
    if others.is_empty() {
        return Err("select two or more meshes".into());
    }
    let main = ((*main.mesh).clone(), slots(&main.slots));
    Ok(Together { id, main, others })
}

/// Gives the selected objects ordinary materials that look as their nodes make them.
fn bake(s: &mut Session, p: Params<'_>) -> Done {
    let size = super::file::pictures(p, "size", 1)?;
    let baked = match s.baked.take() {
        Some(b) => b,
        None => s.baking(size).run()?,
    };
    let before = s.scene().images.len();
    let pictures = baked.scene.images.len().saturating_sub(before);
    *s.scene_mut() = baked.scene;
    s.warnings = baked.warnings;
    Ok(json!({ "pictures": pictures, "warnings": s.warnings }))
}

fn join(s: &mut Session, _: Params<'_>) -> Done {
    let t = together(s)?;
    let (mut all, mut slots) = t.main;
    for (_, m, its) in &t.others {
        let first = u16::try_from(slots.len()).map_err(|_| "that is too many materials")?;
        all.append(m, first)?;
        slots.extend(its);
    }
    all.check()?;
    tidy_slots(&mut all, &mut slots);
    if let Some(d) = s.scene_mut().object_mut(t.id).and_then(|o| o.mesh_mut()) {
        d.mesh = Arc::new(all);
        d.slots = slots;
    }
    let others = t.others.iter().map(|o| o.0).collect();
    s.scene_mut().remove(&others);
    s.set_selected(vec![t.id]);
    Ok(json!({ "object": t.id }))
}

fn combine(s: &mut Session, p: Params<'_>) -> Done {
    let kind = match p.choice("operation", &["difference", "union", "intersection"])? {
        "union" => BooleanKind::Union,
        "intersection" => BooleanKind::Intersection,
        _ => BooleanKind::Difference,
    };
    let keep = p.flag("keep", false)?;
    let t = together(s)?;
    // The active one counts as it looks: its modifiers are applied first.
    let mut ev = Evaluator::default();
    let shown = s.scene().object(t.id).and_then(|o| o.mesh());
    let shown = shown.map(|d| ev.get(s.scene(), t.id, d));
    if shown.is_some_and(|e| !e.failed.is_empty()) {
        return Err("one of its modifiers does not work; take it off first".into());
    }
    let (first, mut slots) = t.main;
    let mut all = shown.map_or(first, |e| (*e.mesh).clone());
    for (_, mut m, its) in t.others.iter().cloned() {
        let from = slots.len();
        if from + its.len() > usize::from(u16::MAX) {
            return Err("that is too many materials".into());
        }
        let to: Vec<u16> = (0..m.face_count())
            .map(|f| (from + usize::from(m.material(f)).min(its.len() - 1)) as u16)
            .collect();
        for (i, _) in its.iter().enumerate() {
            let slot = (from + i) as u16;
            m.set_material(slot, |f| to[f] == slot);
        }
        slots.extend(its);
        all = boolean(&all, &m, kind)?;
    }
    if all.is_empty() {
        return Err("nothing would be left".into());
    }
    tidy_slots(&mut all, &mut slots);
    let faces = all.face_count();
    if let Some(d) = s.scene_mut().object_mut(t.id).and_then(|o| o.mesh_mut()) {
        d.mesh = Arc::new(all);
        d.slots = slots;
        d.modifiers.clear();
        d.show_edges();
    }
    if !keep {
        let others = t.others.iter().map(|o| o.0).collect();
        s.scene_mut().remove(&others);
    }
    s.set_selected(vec![t.id]);
    Ok(json!({ "object": t.id, "faces": faces }))
}

/// Puts faces with the same material in the same slot.
fn tidy_slots(m: &mut Mesh, slots: &mut Vec<Option<MaterialId>>) {
    let mut kept: Vec<Option<MaterialId>> = Vec::new();
    let mut to: Vec<u16> = Vec::new();
    for s in slots.iter() {
        let i = kept.iter().position(|k| k == s).unwrap_or(kept.len());
        if i == kept.len() {
            kept.push(*s);
        }
        to.push(i as u16);
    }
    let was: Vec<u16> = (0..m.face_count()).map(|f| m.material(f)).collect();
    for slot in 0..kept.len() as u16 {
        m.set_material(slot, |f| {
            to.get(was[f] as usize).or(to.last()) == Some(&slot)
        });
    }
    *slots = kept;
}

fn set(s: &mut Session, p: Params<'_>) -> Done {
    let id = target(s, p)?;
    if let Some(n) = p.text("name")?.map(str::trim) {
        if n.is_empty() || n.len() > 200 {
            return Err("a name must have from 1 to 200 letters".into());
        }
        if s.scene().object(id).is_some_and(|o| o.name != n) {
            let free = s.scene().free_name(n);
            if let Some(o) = s.scene_mut().object_mut(id) {
                o.name = free;
            }
        }
    }
    if let Some(o) = s.scene_mut().object_mut(id) {
        o.visible = p.flag("visible", o.visible)?;
        o.rendered = p.flag("rendered", o.rendered)?;
    }
    Ok(json!({ "object": id }))
}

fn parent(s: &mut Session, p: Params<'_>) -> Done {
    let to = match p.get("to") {
        Some(Value::Bool(false)) => None,
        Some(v) => Some(find(s, v)?),
        None if s.selected().len() < 2 => {
            return Err("select the children first and the parent last".into())
        }
        None => s.selected().last().copied(),
    };
    for id in s.selected().to_vec() {
        if Some(id) != to {
            s.scene_mut().set_parent(id, to)?;
        }
    }
    Ok(json!({ "parent": to }))
}

fn shade(s: &mut Session, p: Params<'_>) -> Done {
    let smooth = p.flag("smooth", true)?;
    let angle = p.f32("angle", 180.0)?.clamp(0.0, 180.0);
    let (ids, only) = match s.mode() {
        Mode::Edit(id) => (vec![id], Some(s.parts().faces.clone())),
        Mode::Object => (s.selected().to_vec(), None),
    };
    for id in ids {
        if let Some(d) = s.scene_mut().object_mut(id).and_then(|o| o.mesh_mut()) {
            let mut m = (*d.mesh).clone();
            m.set_smooth(smooth, |f| {
                only.as_ref().is_none_or(|o| o.contains(&(f as u32)))
            });
            d.mesh = Arc::new(m);
            if only.is_none() || p.get("angle").is_some() {
                d.smooth_angle = angle;
            }
        }
    }
    Ok(Value::Null)
}

fn set_light(s: &mut Session, p: Params<'_>) -> Done {
    let id = target(s, p)?;
    let Some(ObjectKind::Light(old)) = s.scene().object(id).map(|o| &o.kind) else {
        return Err("that is not a light".into());
    };
    let mut from = *old;
    if p.get("type").is_some() {
        let new = starting_light(p.choice("type", &LIGHTS)?);
        let sun = |l: &Light| matches!(l.kind, LightKind::Sun { .. });
        if std::mem::discriminant(&new.kind) != std::mem::discriminant(&from.kind) {
            // The power of a sun is measured another way.
            if sun(&new) != sun(&from) {
                from.power = new.power;
            }
            from.kind = new.kind;
        }
    }
    let mut l: Light = patched(&from, p.0, &["object"])?;
    if !l.color.is_finite() || !l.power.is_finite() {
        return Err("a light needs finite numbers".into());
    }
    l.color = l.color.clamp(Vec3::ZERO, Vec3::ONE);
    l.power = l.power.clamp(0.0, 1e12);
    let fit = |v: &mut f32, lo: f32, hi: f32| *v = v.clamp(lo, hi);
    match &mut l.kind {
        LightKind::Sun { angle } => fit(angle, 0.0, 180.0),
        LightKind::Point { radius } => fit(radius, 0.0, 1e4),
        LightKind::Spot {
            radius,
            angle,
            blend,
        } => {
            fit(radius, 0.0, 1e4);
            fit(angle, 1.0, 180.0);
            fit(blend, 0.0, 1.0);
        }
        LightKind::Area { width, height } => {
            fit(width, 0.001, 1e4);
            fit(height, 0.001, 1e4);
        }
    }
    if let Some(o) = s.scene_mut().object_mut(id) {
        o.kind = ObjectKind::Light(l);
    }
    Ok(json!({ "object": id }))
}

fn set_camera(s: &mut Session, p: Params<'_>) -> Done {
    let id = target(s, p)?;
    let Some(ObjectKind::Camera(c)) = s.scene().object(id).map(|o| &o.kind) else {
        return Err("that is not a camera".into());
    };
    let mut c = *c;
    if let Some(f) = p.number("focal")? {
        c.kind = CameraKind::Perspective {
            focal: f.clamp(1.0, 5000.0),
        };
    }
    if let Some(f) = p.number("size")? {
        c.kind = CameraKind::Orthographic {
            size: f.clamp(0.001, 1e6),
        };
    }
    c.near = p.f32("near", c.near)?.clamp(0.0, 1e6);
    c.far = p.f32("far", c.far)?.max(c.near + 0.001);
    c.focus = p.f32("focus", c.focus)?.clamp(0.001, 1e6);
    c.f_stop = p.f32("fStop", c.f_stop)?.clamp(0.0, 128.0);
    if let Some(o) = s.scene_mut().object_mut(id) {
        o.kind = ObjectKind::Camera(c);
    }
    Ok(json!({ "object": id }))
}
