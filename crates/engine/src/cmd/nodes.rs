// SPDX-License-Identifier: MIT OR Apache-2.0
//! The nodes of a material.

use super::look::{assign, bring, checked, drop_pictures, put, target};
use super::{edit, Command, Needs};
use crate::params::{patched, Params};
use crate::ready::{ready, READY};
use crate::{Done, EngineError, Session};
use glam::{Vec2, Vec3};
use relieve_scene::nodes::{kinds, surface_sockets, Kind, Link, NodeId, Socket, SocketKind};
use relieve_scene::{AlphaMode, Material};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) const LIST: &[Command] = &[
    edit(
        "material.ready",
        "New ready-made material",
        "",
        "",
        Needs::Nothing,
        "kind: which, one of those “node.list” names; size: how big its pattern is, in metres \
         (as the active object); assign: gives it to what is selected (true)",
        ready_made,
    ),
    edit(
        "node.add",
        "Add node",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); kind: what it does, one of \
         those “node.list” names; at: where it is drawn, as [x, y]; values: its inputs, as \
         {name: number or [x, y, z]}; and its settings",
        |s, p| {
            let mut m = of(s, p)?;
            let name = p.need_text("kind")?;
            let kind = Kind::named(name)
                .ok_or_else(|| EngineError(format!("there is no kind of node “{name}”")))?;
            let at = p.vec2("at")?.unwrap_or_default();
            let id = m.nodes.add(kind, at)?;
            change(&mut m, id, p, &["material", "kind", "at", "values"])?;
            done(s, m, json!({ "node": id }))
        },
    )
    .open(),
    edit(
        "node.set",
        "Set node",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); node: its number; \
         values: its inputs, as {name: number or [x, y, z]}, null to go back to how it starts; \
         and its settings",
        |s, p| {
            let mut m = of(s, p)?;
            let id = node(&m, p, "node")?;
            change(&mut m, id, p, &["material", "node", "values"])?;
            done(s, m, json!({ "node": id }))
        },
    )
    .open(),
    edit(
        "node.link",
        "Link nodes",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); from: the node it comes \
         from; out: which of its outputs (the first); to: the node it goes to (the surface); \
         input: which of its inputs (the first)",
        link,
    ),
    edit(
        "node.unlink",
        "Unlink nodes",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); to: the node (the surface); \
         input: which of its inputs",
        |s, p| {
            let mut m = of(s, p)?;
            let input = p.need_text("input")?;
            let links = match p.get("to") {
                None => &mut m.nodes.surface,
                Some(_) => {
                    let id = node(&m, p, "to")?;
                    match m.nodes.node_mut(id) {
                        Some(n) => &mut n.links,
                        None => return Err("there is no such node".into()),
                    }
                }
            };
            if links.remove(input).is_none() {
                return Err(EngineError(format!("nothing is linked to “{input}”")));
            }
            done(s, m, Value::Null)
        },
    ),
    edit(
        "node.remove",
        "Delete nodes",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); nodes: their numbers",
        |s, p| {
            let mut m = of(s, p)?;
            let ids = several(&m, p)?;
            m.nodes.remove(&ids);
            done(s, m, Value::Null)
        },
    ),
    edit(
        "node.duplicate",
        "Duplicate nodes",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); nodes: their numbers; \
         by: how far away, as [x, y]",
        duplicate,
    ),
    edit(
        "node.move",
        "Move nodes",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); nodes: their numbers; \
         surface: moves the surface too (false); by: how far, as [x, y]",
        |s, p| {
            let mut m = of(s, p)?;
            let by = p.vec2("by")?.ok_or("give “by”")?;
            let ids = match p.get("nodes") {
                None => Vec::new(),
                Some(_) => several(&m, p)?,
            };
            for n in m.nodes.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                n.at += by;
            }
            if p.flag("surface", false)? {
                m.nodes.at += by;
            }
            done(s, m, Value::Null)
        },
    ),
    edit(
        "node.relief",
        "Set relief",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); \
         depth: how many metres a relief of 1 stands out",
        |s, p| {
            let mut m = of(s, p)?;
            m.nodes.depth = p.number("depth")?.ok_or("give “depth”")?;
            done(s, m, Value::Null)
        },
    ),
    edit(
        "node.picture",
        "Set picture",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object); node: its number; \
         path: a png or jpg file, or false to take it off",
        |s, p| {
            let id = node(&of(s, p)?, p, "node")?;
            let new = bring(s, p, |i| i.decode().map(|_| ()))?;
            let mut m = of(s, p)?;
            match m.nodes.node_mut(id).map(|n| &mut n.kind) {
                Some(Kind::Picture { image, .. }) => *image = new,
                _ => return Err("only a picture node shows a picture".into()),
            }
            let result = done(s, m, json!({ "node": id, "image": new }));
            drop_pictures(s);
            result
        },
    ),
    edit(
        "node.clear",
        "Delete all nodes",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object)",
        |s, p| {
            let mut m = of(s, p)?;
            m.nodes = Default::default();
            let result = done(s, m, Value::Null);
            drop_pictures(s);
            result
        },
    ),
    edit(
        "node.list",
        "List nodes",
        "",
        "",
        Needs::Nothing,
        "material: its number or name (that of the active object, if it has one)",
        list,
    )
    .quiet(),
];

fn of(s: &Session, p: Params<'_>) -> Result<Material, EngineError> {
    let id = target(s, p)?;
    Ok(s.scene().material(id).cloned().unwrap_or_default())
}

/// Leaves the material as `m` if its nodes can be worked out.
fn done(s: &mut Session, m: Material, says: Value) -> Done {
    let m = checked(s, m)?;
    put(s, m);
    Ok(says)
}

fn node(m: &Material, p: Params<'_>, name: &str) -> Result<NodeId, EngineError> {
    let v = p
        .get(name)
        .ok_or_else(|| EngineError(format!("give “{name}”")))?;
    v.as_u64()
        .and_then(|i| NodeId::try_from(i).ok())
        .filter(|i| m.nodes.node(*i).is_some())
        .ok_or_else(|| EngineError(format!("the material has no node {v}")))
}

fn several(m: &Material, p: Params<'_>) -> Result<Vec<NodeId>, EngineError> {
    let ids = p.indices("nodes")?;
    match ids.iter().find(|i| m.nodes.node(**i).is_none()) {
        Some(i) => Err(EngineError(format!("the material has no node {i}"))),
        None => Ok(ids),
    }
}

/// Changes the settings and the inputs of a node by what the parameters say.
fn change(m: &mut Material, id: NodeId, p: Params<'_>, skip: &[&str]) -> Result<(), EngineError> {
    if p.get("links").is_some() {
        return Err("“node.link” links nodes".into());
    }
    let n = m.nodes.node_mut(id).ok_or("there is no such node")?;
    *n = patched(n, p.0, skip)?;
    let inputs = n.kind.info().inputs;
    let Some(new) = p.get("values") else {
        return Ok(());
    };
    let new = new.as_object().ok_or("“values” must be {name: number}")?;
    for (name, v) in new {
        let Some(socket) = inputs.iter().find(|i| i.id == name) else {
            let all: Vec<_> = inputs.iter().map(|i| i.id).collect();
            return Err(EngineError(format!(
                "the node has no input “{name}”; it has {}",
                all.join(", ")
            )));
        };
        if v.is_null() {
            n.values.remove(name);
            continue;
        }
        let v = match v.as_f64() {
            Some(x) => Vec3::splat(x as f32),
            None => serde_json::from_value(v.clone()).map_err(|_| {
                EngineError(format!("“{name}” must be a number or [x, y, z], not {v}"))
            })?,
        };
        if !v.is_finite() {
            return Err(EngineError(format!("“{name}” must be a finite number")));
        }
        n.values.insert(name.clone(), socket.tidy(v));
    }
    Ok(())
}

fn link(s: &mut Session, p: Params<'_>) -> Done {
    let mut m = of(s, p)?;
    let first = |l: &[Socket]| l.first().map_or("", |s| s.id);
    let from = node(&m, p, "from")?;
    let source = m
        .nodes
        .node(from)
        .map_or(&[][..], |n| n.kind.info().outputs);
    let out = p.text("out")?.unwrap_or(first(source)).to_owned();
    let to = match p.get("to") {
        None => None,
        Some(_) => Some(node(&m, p, "to")?),
    };
    let inputs = to
        .and_then(|to| m.nodes.node(to))
        .map_or(surface_sockets(), |n| n.kind.info().inputs);
    let input = p.text("input")?.unwrap_or(first(inputs)).to_owned();
    m.nodes.link(Link { node: from, out }, to, &input)?;
    // Opacity would do nothing in a material that is told to ignore it.
    if to.is_none() && input == "alpha" && m.alpha_mode == AlphaMode::Opaque {
        m.alpha_mode = AlphaMode::Blend;
    }
    done(s, m, Value::Null)
}

fn duplicate(s: &mut Session, p: Params<'_>) -> Done {
    let mut m = of(s, p)?;
    let by = p.vec2("by")?.unwrap_or(Vec2::splat(30.0));
    let mut ids = several(&m, p)?;
    ids.sort_unstable();
    ids.dedup();
    let mut new = BTreeMap::new();
    for id in &ids {
        let Some(old) = m.nodes.node(*id).cloned() else {
            continue;
        };
        new.insert(*id, m.nodes.add(old.kind, old.at + by)?);
    }
    for (old, copy) in &new {
        let Some(old) = m.nodes.node(*old).cloned() else {
            continue;
        };
        if let Some(n) = m.nodes.node_mut(*copy) {
            n.values = old.values;
            n.links = old.links;
            for l in n.links.values_mut() {
                l.node = new.get(&l.node).copied().unwrap_or(l.node);
            }
        }
    }
    let made: Vec<NodeId> = new.into_values().collect();
    done(s, m, json!({ "nodes": made }))
}

fn list(s: &mut Session, p: Params<'_>) -> Done {
    let m = match p.get("material") {
        None => s.material().cloned(),
        Some(_) => Some(of(s, p)?),
    };
    let sockets = |l: &[Socket]| -> Vec<Value> {
        l.iter()
            .map(|s| {
                let v = match s.kind {
                    SocketKind::Number => json!(s.value.x),
                    _ => json!(s.value),
                };
                json!({ "input": s.id, "label": s.label, "value": v, "from": s.range[0], "to": s.range[1] })
            })
            .collect()
    };
    let kinds: Vec<Value> = kinds()
        .iter()
        .map(|k| {
            let outs: Vec<_> = k.outputs.iter().map(|o| o.id).collect();
            json!({ "kind": k.id, "label": k.label, "inputs": sockets(k.inputs), "outputs": outs,
                    "settings": Kind::named(k.id) })
        })
        .collect();
    let made: Vec<_> = READY.iter().map(|r| r.id).collect();
    Ok(json!({
        "nodes": m.map(|m| m.nodes), "kinds": kinds, "surface": sockets(surface_sockets()),
        "ready": made
    }))
}

fn ready_made(s: &mut Session, p: Params<'_>) -> Done {
    let kinds: Vec<_> = READY.iter().map(|r| r.id).collect();
    let kind = p.choice("kind", &kinds)?;
    let shown = s.active().and_then(|o| {
        let (low, high) = o.mesh()?.mesh.bounds()?;
        Some(((high - low).abs() * o.transform.scale.abs()).max_element())
    });
    let own = shown.filter(|n| n.is_finite() && *n > 1e-4).unwrap_or(1.0);
    let size = p.size("size", own.min(1e5))?;
    let label = READY.iter().find(|r| r.id == kind).map_or("", |r| r.label);
    let m = ready(kind, size)?;
    let m = Material {
        name: s.called(label),
        ..m
    };
    let m = checked(s, m)?;
    let id = s.scene_mut().add_material(m);
    if p.flag("assign", true)? && s.active().is_some_and(|o| o.mesh().is_some()) {
        assign(s, Some(id))?;
    }
    Ok(json!({ "material": id }))
}
