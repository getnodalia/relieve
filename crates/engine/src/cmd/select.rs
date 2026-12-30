// SPDX-License-Identifier: MIT OR Apache-2.0
//! What is selected, and going into a mesh and out of it.

use super::{edit, pick, Command, Needs};
use crate::params::Params;
use crate::session::Mode;
use crate::{Done, EngineError, Session};
use relieve_mesh::{edge_key, edge_loop, edge_ring, grow, linked, shrink, whole_pieces, EdgeKey};
use relieve_mesh::{Mesh, SelectMode, Selection, Topology};
use relieve_scene::{ObjectId, ObjectKind};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;

pub(super) const LIST: &[Command] = &[
    pick("select.all", "All", "A", Needs::Nothing, "", |s, _| {
        all(s, |_| true)
    }),
    pick(
        "select.none",
        "None",
        "Alt+A",
        Needs::Nothing,
        "",
        |s, _| all(s, |_| false),
    ),
    pick(
        "select.invert",
        "Invert",
        "Ctrl+I",
        Needs::Nothing,
        "",
        |s, _| all(s, |was| !was),
    ),
    pick(
        "select.objects",
        "Objects",
        "",
        Needs::ObjectMode,
        "objects: their numbers or names; add: keeps what was selected (false); \
         toggle: lets go of the active one (false)",
        objects,
    ),
    pick(
        "select.children",
        "With children",
        "",
        Needs::Objects,
        "",
        children,
    ),
    pick(
        "select.parts",
        "Parts",
        "",
        Needs::EditMode,
        "vertices: their numbers; edges: pairs of vertex numbers; faces: their numbers; \
         add: keeps what was selected (false); toggle: lets go of those that already were (false)",
        parts,
    ),
    pick(
        "select.loop",
        "Edge loop",
        "",
        Needs::EditMode,
        "edge: two vertex numbers; ring: across the faces instead (false); \
         add: keeps what was selected (false)",
        edge_loop_of,
    ),
    pick(
        "select.more",
        "More",
        "Ctrl+Plus",
        Needs::Parts,
        "",
        |s, _| reshape(s, grow),
    ),
    pick(
        "select.less",
        "Less",
        "Ctrl+Minus",
        Needs::Parts,
        "",
        |s, _| reshape(s, shrink),
    ),
    pick(
        "select.linked",
        "Linked",
        "Ctrl+L",
        Needs::Parts,
        "",
        |s, _| reshape(s, linked),
    ),
    pick(
        "select.mapPiece",
        "Piece of the texture map",
        "",
        Needs::EditMode,
        "face: takes the piece this face is in, instead of growing what is selected; add: keeps \
         what was selected (false); toggle: lets go of it if it was selected (false)",
        map_piece,
    ),
    pick(
        "select.border",
        "Open borders",
        "",
        Needs::EditMode,
        "",
        |s, _| {
            let (_, topo) = edited(s)?;
            let open = topo.edges.iter().filter(|e| e.faces.len() == 1);
            take_edges(s, open.map(|e| e.key).collect())
        },
    ),
    pick(
        "select.sharp",
        "Sharp edges",
        "",
        Needs::EditMode,
        "angle: edges that turn more than this many degrees (30)",
        |s, p| {
            let angle = p.f32("angle", 30.0)?.to_radians();
            let (mesh, _) = edited(s)?;
            take_edges(s, relieve_mesh::modifier::sharp_edges(&mesh, angle))
        },
    ),
    pick("select.seams", "Seams", "", Needs::EditMode, "", |s, _| {
        let (mesh, _) = edited(s)?;
        take_edges(s, mesh.seams().clone())
    }),
    pick(
        "select.pins",
        "Pinned in the map",
        "",
        Needs::EditMode,
        "",
        |s, _| {
            let (mesh, topo) = edited(s)?;
            let mode = s.parts().mode;
            let pins = mesh.pins().clone();
            let sel = Selection::from_verts(&mesh, &topo, SelectMode::Vertex, pins);
            s.set_parts(sel.in_mode(&mesh, &topo, mode));
            Ok(json!({ "vertices": s.parts().verts.len() }))
        },
    ),
    pick(
        "select.vertexMode",
        "Vertices",
        "1",
        Needs::EditMode,
        "",
        |s, _| mode(s, SelectMode::Vertex),
    ),
    pick(
        "select.edgeMode",
        "Edges",
        "2",
        Needs::EditMode,
        "",
        |s, _| mode(s, SelectMode::Edge),
    ),
    pick(
        "select.faceMode",
        "Faces",
        "3",
        Needs::EditMode,
        "",
        |s, _| mode(s, SelectMode::Face),
    ),
    edit(
        "mode.toggle",
        "Edit mode",
        "Edit",
        "Tab",
        Needs::Mesh,
        "edit: true to go in, false to come out (the other one)",
        toggle,
    )
    .quiet(),
];

fn state(s: &Session) -> Value {
    match s.mode() {
        Mode::Object => json!({ "selected": s.selected() }),
        Mode::Edit(_) => json!({
            "vertices": s.parts().verts.len(), "edges": s.parts().edges.len(),
            "faces": s.parts().faces.len()
        }),
    }
}

/// The mesh being edited and its edges.
fn edited(s: &mut Session) -> Result<(Arc<Mesh>, Arc<Topology>), EngineError> {
    let mesh = s.editing()?.1.mesh.clone();
    let topo = s.topology(&mesh);
    Ok((mesh, topo))
}

fn all(s: &mut Session, want: impl Fn(bool) -> bool) -> Done {
    if s.mode() == Mode::Object {
        let old = s.selected().to_vec();
        let mut ids: Vec<ObjectId> = s
            .scene()
            .objects
            .iter()
            .filter(|o| s.scene().is_shown(o.id) && want(old.contains(&o.id)))
            .map(|o| o.id)
            .collect();
        // The active one stays so.
        if let Some(i) = ids.iter().position(|i| old.last() == Some(i)) {
            let id = ids.remove(i);
            ids.push(id);
        }
        // An empty has nothing to work on: with a whole import selected, a mesh leads.
        let is = |id: &ObjectId, want: fn(&ObjectKind) -> bool| {
            s.scene().object(*id).is_some_and(|o| want(&o.kind))
        };
        if ids
            .last()
            .is_some_and(|i| is(i, |k| matches!(k, ObjectKind::Empty)))
        {
            if let Some(i) = ids
                .iter()
                .rposition(|i| is(i, |k| matches!(k, ObjectKind::Mesh(_))))
            {
                let id = ids.remove(i);
                ids.push(id);
            }
        }
        s.set_selected(ids);
        return Ok(state(s));
    }
    let (mesh, topo) = edited(s)?;
    let p = s.parts();
    let new = match p.mode {
        SelectMode::Vertex => {
            let v = (0..mesh.vertex_count() as u32).filter(|v| want(p.verts.contains(v)));
            Selection::from_verts(&mesh, &topo, p.mode, v.collect())
        }
        SelectMode::Edge => {
            let e = topo.edges.iter().map(|e| e.key);
            let e = e.filter(|e| want(p.edges.contains(e))).collect();
            Selection::from_edges(&mesh, &topo, p.mode, e)
        }
        SelectMode::Face => {
            let f = (0..mesh.face_count() as u32).filter(|f| want(p.faces.contains(f)));
            Selection::from_faces(&mesh, p.mode, f.collect())
        }
    };
    s.set_parts(new);
    Ok(state(s))
}

/// The object a value names, by number or by name.
pub(super) fn find(s: &Session, v: &Value) -> Result<ObjectId, EngineError> {
    let o = match v {
        Value::String(n) => s.scene().objects.iter().find(|o| o.name == *n),
        v => v
            .as_u64()
            .and_then(|i| u32::try_from(i).ok())
            .and_then(|i| s.scene().object(i)),
    };
    o.map(|o| o.id)
        .ok_or_else(|| EngineError(format!("there is no object {v}")))
}

fn objects(s: &mut Session, p: Params<'_>) -> Done {
    let list = p
        .get("objects")
        .and_then(|v| v.as_array())
        .ok_or("“objects” must be a list of numbers or names")?;
    let (add, toggle) = (p.flag("add", false)?, p.flag("toggle", false)?);
    let was = s.selected().to_vec();
    let mut ids = if add || toggle {
        was.clone()
    } else {
        Vec::new()
    };
    for v in list {
        let id = find(s, v)?;
        ids.retain(|i| *i != id);
        // One that is selected becomes the active one first, and is let go of after that.
        if !toggle || was.last() != Some(&id) {
            ids.push(id);
        }
    }
    s.set_selected(ids);
    Ok(state(s))
}

/// The objects and everything that hangs from them.
pub(super) fn with_children(s: &Session, ids: &[ObjectId]) -> Vec<ObjectId> {
    let mut out = ids.to_vec();
    let mut have: BTreeSet<ObjectId> = ids.iter().copied().collect();
    loop {
        let more: Vec<ObjectId> = s
            .scene()
            .objects
            .iter()
            .filter(|o| !have.contains(&o.id) && o.parent.is_some_and(|p| have.contains(&p)))
            .map(|o| o.id)
            .collect();
        if more.is_empty() {
            return out;
        }
        have.extend(&more);
        out.extend(more);
    }
}

fn children(s: &mut Session, _: Params<'_>) -> Done {
    let active = s.selected().last().copied();
    let mut all = with_children(s, s.selected());
    all.retain(|i| Some(*i) != active);
    all.extend(active);
    s.set_selected(all);
    Ok(state(s))
}

fn pair(v: &Value) -> Option<EdgeKey> {
    let a = v.as_array().filter(|a| a.len() == 2)?;
    let n = |i: usize| a[i].as_u64().and_then(|n| u32::try_from(n).ok());
    Some(edge_key(n(0)?, n(1)?))
}

fn merge<T: Ord + Copy>(
    old: &BTreeSet<T>,
    new: &BTreeSet<T>,
    add: bool,
    toggle: bool,
) -> BTreeSet<T> {
    if toggle && new.iter().all(|n| old.contains(n)) {
        old.difference(new).copied().collect()
    } else if add || toggle {
        old.union(new).copied().collect()
    } else {
        new.clone()
    }
}

fn within(list: &BTreeSet<u32>, count: usize, what: &str) -> Result<(), EngineError> {
    match list.last() {
        Some(i) if *i as usize >= count => Err(EngineError(format!(
            "there is no {what} {i}; the mesh has {count}, from 0"
        ))),
        _ => Ok(()),
    }
}

fn parts(s: &mut Session, p: Params<'_>) -> Done {
    let (mesh, topo) = edited(s)?;
    let (add, toggle) = (p.flag("add", false)?, p.flag("toggle", false)?);
    let old = s.parts();
    let new = if p.get("vertices").is_some() {
        let v: BTreeSet<u32> = p.indices("vertices")?.into_iter().collect();
        within(&v, mesh.vertex_count(), "vertex")?;
        let v = merge(&old.verts, &v, add, toggle);
        Selection::from_verts(&mesh, &topo, SelectMode::Vertex, v)
    } else if let Some(list) = p.get("edges") {
        let e: Option<BTreeSet<EdgeKey>> =
            list.as_array().and_then(|a| a.iter().map(pair).collect());
        let e = e.ok_or("“edges” must be pairs of vertex numbers, as [[0, 1], [1, 2]]")?;
        if let Some(e) = e.iter().find(|e| topo.edge(**e).is_none()) {
            return Err(EngineError(format!(
                "there is no edge between vertices {} and {}",
                e.0, e.1
            )));
        }
        let e = merge(&old.edges, &e, add, toggle);
        Selection::from_edges(&mesh, &topo, SelectMode::Edge, e)
    } else if p.get("faces").is_some() {
        let f: BTreeSet<u32> = p.indices("faces")?.into_iter().collect();
        within(&f, mesh.face_count(), "face")?;
        let f = merge(&old.faces, &f, add, toggle);
        Selection::from_faces(&mesh, SelectMode::Face, f)
    } else {
        return Err("give “vertices”, “edges” or “faces”".into());
    };
    s.set_parts(new);
    Ok(state(s))
}

fn map_piece(s: &mut Session, p: Params<'_>) -> Done {
    let (mesh, topo) = edited(s)?;
    let old = s.parts();
    let faces = if p.get("face").is_some() {
        let f = p.count("face", 0, 0, u32::MAX)?;
        let one = BTreeSet::from([f]);
        within(&one, mesh.face_count(), "face")?;
        let (add, toggle) = (p.flag("add", false)?, p.flag("toggle", false)?);
        merge(&old.faces, &whole_pieces(&mesh, &one), add, toggle)
    } else {
        whole_pieces(&mesh, &touched(&mesh, old))
    };
    let mode = old.mode;
    let new = Selection::from_faces(&mesh, SelectMode::Face, faces);
    s.set_parts(new.in_mode(&mesh, &topo, mode));
    Ok(state(s))
}

/// The faces that touch what is selected.
fn touched(mesh: &Mesh, parts: &Selection) -> BTreeSet<u32> {
    if parts.mode == SelectMode::Face {
        return parts.faces.clone();
    }
    (0..mesh.face_count() as u32)
        .filter(|f| {
            let ring = mesh.face(*f as usize);
            ring.iter().any(|v| parts.verts.contains(v))
        })
        .collect()
}

fn edge_loop_of(s: &mut Session, p: Params<'_>) -> Done {
    let (mesh, topo) = edited(s)?;
    let e = p
        .get("edge")
        .and_then(pair)
        .ok_or("“edge” must be two vertex numbers")?;
    if topo.edge(e).is_none() {
        return Err("there is no such edge".into());
    }
    let mut edges = if p.flag("ring", false)? {
        edge_ring(&mesh, e)
    } else {
        edge_loop(&mesh, e)
    };
    if p.flag("add", false)? {
        edges.extend(&s.parts().edges);
    }
    let mode = s.parts().mode;
    let new = Selection::from_edges(&mesh, &topo, SelectMode::Edge, edges);
    s.set_parts(new.in_mode(&mesh, &topo, mode));
    Ok(state(s))
}

fn reshape(s: &mut Session, how: fn(&Mesh, &Topology, &Selection) -> Selection) -> Done {
    let (mesh, topo) = edited(s)?;
    let new = how(&mesh, &topo, s.parts());
    s.set_parts(new);
    Ok(state(s))
}

fn take_edges(s: &mut Session, edges: BTreeSet<EdgeKey>) -> Done {
    let (mesh, topo) = edited(s)?;
    s.set_parts(Selection::from_edges(&mesh, &topo, SelectMode::Edge, edges));
    Ok(state(s))
}

fn mode(s: &mut Session, mode: SelectMode) -> Done {
    let (mesh, topo) = edited(s)?;
    let new = s.parts().clone().in_mode(&mesh, &topo, mode);
    s.set_parts(new);
    Ok(state(s))
}

fn toggle(s: &mut Session, p: Params<'_>) -> Done {
    let inside = matches!(s.mode(), Mode::Edit(_));
    let want = p.flag("edit", !inside)?;
    if want == inside {
        return Ok(state(s));
    }
    let mode = s.parts().mode;
    s.set_parts(Selection::none(mode));
    if !want {
        s.set_mode(Mode::Object);
        return Ok(state(s));
    }
    let id = s.active().map(|o| o.id).ok_or("select a mesh first")?;
    s.set_mode(Mode::Edit(id));
    all(s, |_| true)
}
