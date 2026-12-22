// SPDX-License-Identifier: MIT OR Apache-2.0
//! The modifiers of a mesh.

use super::{edit, Command, Needs};
use crate::params::{patched, Params};
use crate::session::Mode;
use crate::{Done, EngineError, Session};
use relieve_mesh::modifier::{run, Entry, Modifier};
use relieve_scene::MeshData;
use serde_json::{json, Value};
use std::sync::Arc;

/// Most modifiers on one object.
const MOST: usize = 64;

pub(super) const LIST: &[Command] = &[
    edit(
        "modifier.add",
        "Add modifier",
        "",
        "",
        Needs::Mesh,
        "type: subdivision, mirror, array, solidify, bevel, displace, deform, smooth, weld or \
         triangulate; and its settings",
        add,
    )
    .open(),
    edit(
        "modifier.set",
        "Set modifier",
        "",
        "",
        Needs::Mesh,
        "index: its place, from 0; name: what it is called; enabled: whether it works; \
         and its settings",
        set,
    )
    .open(),
    edit(
        "modifier.remove",
        "Remove modifier",
        "",
        "",
        Needs::Mesh,
        "index: its place, from 0",
        |s, p| {
            let i = place(s, p, "index")?;
            data(s)?.modifiers.remove(i);
            Ok(Value::Null)
        },
    ),
    edit(
        "modifier.move",
        "Move modifier",
        "",
        "",
        Needs::Mesh,
        "index: its place, from 0; to: its new place",
        |s, p| {
            let (from, to) = (place(s, p, "index")?, place(s, p, "to")?);
            let list = &mut data(s)?.modifiers;
            let m = list.remove(from);
            list.insert(to, m);
            Ok(Value::Null)
        },
    ),
    edit(
        "modifier.apply",
        "Apply modifiers",
        "Object",
        "",
        Needs::Mesh,
        "index: the last one to apply (all)",
        apply,
    ),
];

fn data(s: &mut Session) -> Result<&mut MeshData, EngineError> {
    let id = s.active().map(|o| o.id).ok_or("select a mesh first")?;
    s.scene_mut()
        .object_mut(id)
        .and_then(|o| o.mesh_mut())
        .ok_or_else(|| "the active object is not a mesh".into())
}

fn place(s: &Session, p: Params<'_>, name: &str) -> Result<usize, EngineError> {
    let n = s
        .active()
        .and_then(|o| o.mesh())
        .map_or(0, |m| m.modifiers.len());
    if n == 0 {
        return Err("the object has no modifiers".into());
    }
    if p.get(name).is_none() {
        return Err(EngineError(format!("give “{name}”")));
    }
    Ok(p.count(name, 0, 0, n as u32 - 1)? as usize)
}

fn add(s: &mut Session, p: Params<'_>) -> Done {
    let kind = p.need_text("type")?;
    let d = data(s)?;
    if d.modifiers.len() >= MOST {
        return Err(EngineError(format!(
            "an object can have at most {MOST} modifiers"
        )));
    }
    let size = d.mesh.bounds().map_or(1.0, |(a, b)| (b - a).length());
    let start = Modifier::starting(kind, size).ok_or_else(|| {
        EngineError(format!(
            "there is no modifier “{kind}”; there are {}",
            Modifier::KINDS.join(", ")
        ))
    })?;
    let modifier = patched(&start, p.0, &["type"])?;
    let mut name = kind.to_owned();
    if let Some(c) = name.get_mut(0..1) {
        c.make_ascii_uppercase();
    }
    let name = s.called(&name);
    let d = data(s)?;
    d.modifiers.push(Entry {
        name,
        enabled: true,
        modifier,
    });
    Ok(json!({ "index": d.modifiers.len() - 1 }))
}

fn set(s: &mut Session, p: Params<'_>) -> Done {
    let i = place(s, p, "index")?;
    let m = &mut data(s)?.modifiers[i];
    if let Some(n) = p.text("name")? {
        n.clone_into(&mut m.name);
    }
    m.enabled = p.flag("enabled", m.enabled)?;
    if p.get("type").is_some_and(|t| *t != m.modifier.kind()) {
        return Err("a modifier cannot become another kind; add a new one".into());
    }
    m.modifier = patched(&m.modifier, p.0, &["index", "name", "enabled"])?;
    Ok(Value::Null)
}

fn apply(s: &mut Session, p: Params<'_>) -> Done {
    if matches!(s.mode(), Mode::Edit(_)) {
        return Err("leave edit mode to apply modifiers".into());
    }
    let last = match p.get("index") {
        Some(_) => place(s, p, "index")?,
        None => data(s)?
            .modifiers
            .len()
            .checked_sub(1)
            .ok_or("the object has no modifiers")?,
    };
    let d = data(s)?;
    let (m, failed) = run(&d.mesh, &d.modifiers[..=last]);
    if let Some((i, e)) = failed.first() {
        return Err(EngineError(format!("{}: {e}", d.modifiers[*i].name)));
    }
    d.mesh = Arc::new(m);
    d.modifiers.drain(..=last);
    Ok(json!({ "faces": d.mesh.face_count() }))
}
