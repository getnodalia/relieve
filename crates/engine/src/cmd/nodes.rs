// SPDX-License-Identifier: MIT OR Apache-2.0
//! The nodes of a material.

use super::look::{assign, bring, checked, drop_pictures, put, target};
use super::{edit, Command, Needs};
use crate::params::{patched, Params};
use crate::ready::{ready, READY};
use crate::{Done, EngineError, Session};
use glam::{Vec2, Vec3};
use relieve_scene::nodes::{
    fitting, kinds, surface_sockets, Kind, Link, NodeId, Socket, SocketKind,
};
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
         (as the active object); name: what it is called (as its kind); assign: gives it to what is selected (true)",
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
         {name: number or [x, y, z]}; from: an output to link to it, as [node, output]; \
         feeds: an input to link it to, as [node, input], with null for the surface; \
         and its settings",
        |s, p| {
            let mut m = of(s, p)?;
            let name = p.need_text("kind")?;
            let kind = Kind::named(name)
                .ok_or_else(|| EngineError(format!("there is no kind of node “{name}”")))?;
            let at = p.vec2("at")?.unwrap_or_default();
            let id = m.nodes.add(kind, at)?;
            let own = ["material", "kind", "at", "values", "from", "feeds"];
            change(&mut m, id, p, &own)?;
            join(&mut m, id, p)?;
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
         input: which of its inputs (the first); off: an input to unlink with it, as [node, \
         input], with null for the surface",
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
            let to = match p.get("to") {
                None => None,
                Some(_) => Some(node(&m, p, "to")?),
            };
            unlink(&mut m, to, input)?;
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

type Ends = Option<(Option<NodeId>, String)>;

/// A node, or null for the surface, and one of its sockets.
fn ends(p: Params<'_>, name: &str) -> Result<Ends, EngineError> {
    let wrong = |_| EngineError(format!("“{name}” must be [node, name]"));
    let v = p.get(name).cloned();
    v.map(serde_json::from_value).transpose().map_err(wrong)
}

fn unlink(m: &mut Material, to: Option<NodeId>, input: &str) -> Result<(), EngineError> {
    let links = match to {
        None => &mut m.nodes.surface,
        Some(id) => &mut m.nodes.node_mut(id).ok_or("there is no such node")?.links,
    };
    match links.remove(input) {
        Some(_) => Ok(()),
        None => Err(EngineError(format!("nothing is linked to “{input}”"))),
    }
}

/// Links a new node to what the parameters say it comes from and goes to.
fn join(m: &mut Material, id: NodeId, p: Params<'_>) -> Result<(), EngineError> {
    let info = m.nodes.node(id).ok_or("there is no such node")?.kind.info();
    if let Some((from, out)) = ends(p, "from")? {
        let node = from.ok_or("nothing comes out of the surface")?;
        let source = m
            .nodes
            .node(node)
            .map_or(&[][..], |n| n.kind.info().outputs);
        let what = source.iter().find(|o| o.id == out).map(|o| o.kind);
        let what = what.ok_or("there is no such output")?;
        if let Some(i) = fitting(info.inputs, what) {
            m.nodes.link(Link { node, out }, Some(id), i.id)?;
        }
    }
    if let Some((to, input)) = ends(p, "feeds")? {
        let out = info.outputs.first().map_or("", |o| o.id).to_owned();
        feed(m, Link { node: id, out }, to, &input)?;
    }
    Ok(())
}

fn feed(m: &mut Material, from: Link, to: Option<NodeId>, input: &str) -> Result<(), EngineError> {
    m.nodes.link(from, to, input)?;
    // Opacity would do nothing in a material that is told to ignore it.
    if to.is_none() && input == "alpha" && m.alpha_mode == AlphaMode::Opaque {
        m.alpha_mode = AlphaMode::Blend;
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
    if let Some((node, name)) = ends(p, "off")? {
        unlink(&mut m, node, &name)?;
    }
    feed(&mut m, Link { node: from, out }, to, &input)?;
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
        name: s.called(
            p.text("name")?
                .filter(|n| !n.trim().is_empty())
                .unwrap_or(label),
        ),
        ..m
    };
    let m = checked(s, m)?;
    let id = s.scene_mut().add_material(m);
    if p.flag("assign", true)? && s.active().is_some_and(|o| o.mesh().is_some()) {
        assign(s, Some(id))?;
    }
    Ok(json!({ "material": id }))
}
