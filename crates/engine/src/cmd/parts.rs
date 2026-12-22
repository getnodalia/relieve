// SPDX-License-Identifier: MIT OR Apache-2.0
//! Work inside a mesh.

use super::{edit, Command, Needs};
use crate::params::Params;
use crate::session::Mode;
use crate::{Done, EngineError, Session};
use glam::Vec3;
use relieve_mesh::{self as mesh, edge_key, Mesh, MeshError, SelectMode, Selection};
use relieve_scene::{MeshData, ObjectKind};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;

pub(super) const LIST: &[Command] = &[
    edit(
        "mesh.extrude",
        "Extrude faces",
        "Mesh",
        "E",
        Needs::Parts,
        "distance: metres along the faces' normals (0); by: metres along X, Y and Z of the object \
         ([0, 0, 0]); individual: each face on its own (false)",
        |s, p| {
            let (d, by) = (p.f32("distance", 0.0)?, p.vec3("by")?.unwrap_or_default());
            let i = p.flag("individual", false)?;
            by_faces(s, |m, f| mesh::extrude_faces(m, f, d, by, i))
        },
    )
    .adjustable(),
    edit(
        "mesh.inset",
        "Inset faces",
        "Mesh",
        "I",
        Needs::Parts,
        "amount: metres from the edges (0.1); depth: metres in or out (0); \
         individual: each face on its own (false)",
        |s, p| {
            let (a, d) = (p.f32("amount", 0.1)?, p.f32("depth", 0.0)?);
            let i = p.flag("individual", false)?;
            by_faces(s, |m, f| mesh::inset_faces(m, f, a, d, i))
        },
    )
    .adjustable(),
    edit(
        "mesh.bevel",
        "Bevel edges",
        "Mesh",
        "Ctrl+B",
        Needs::Parts,
        "width: metres (0.1); segments: faces across (1)",
        |s, p| {
            let (w, n) = (p.size("width", 0.1)?, p.count("segments", 1, 1, 32)?);
            if s.parts().edges.is_empty() {
                return Err("select at least one edge to bevel".into());
            }
            let m = s.editing()?.1.mesh.clone();
            let (out, faces) = mesh::bevel_edges(&m, &s.parts().edges, w, n)?;
            finish_faces(s, out, faces)
        },
    )
    .adjustable(),
    edit(
        "mesh.loopCut",
        "Loop cut",
        "Mesh",
        "Ctrl+R",
        Needs::EditMode,
        "edge: two vertex numbers of an edge it crosses (the only one selected); \
         cuts: how many (1); slide: towards one side or the other, from -1 to 1 (0)",
        cut,
    )
    .adjustable(),
    edit(
        "mesh.subdivide",
        "Subdivide",
        "Mesh",
        "",
        Needs::Parts,
        "",
        |s, _| by_faces(s, mesh::subdivide_faces),
    ),
    edit(
        "mesh.fill",
        "Fill",
        "Mesh",
        "F",
        Needs::Parts,
        "",
        |s, _| by_verts(s, mesh::fill),
    ),
    edit(
        "mesh.bridge",
        "Bridge edge loops",
        "Mesh",
        "",
        Needs::Parts,
        "",
        |s, _| by_verts(s, mesh::bridge),
    ),
    edit(
        "mesh.merge",
        "Merge",
        "Mesh",
        "M",
        Needs::Parts,
        "distance: joins those this near, in metres; without it all become one, at their centre",
        merge,
    ),
    edit(
        "mesh.delete",
        "Delete",
        "Mesh",
        "X",
        Needs::Parts,
        "what: vertices, edges or faces (what is being selected)",
        delete,
    ),
    edit(
        "mesh.dissolve",
        "Dissolve edges",
        "Mesh",
        "Ctrl+X",
        Needs::Parts,
        "",
        |s, _| {
            let m = s.editing()?.1.mesh.clone();
            let (out, faces) = mesh::dissolve_edges(&m, &s.parts().edges)?;
            finish_faces(s, out, faces)
        },
    ),
    edit(
        "mesh.duplicate",
        "Duplicate",
        "Mesh",
        "Shift+D",
        Needs::Parts,
        "by: metres to move the copy, along X, Y and Z of the object ([0, 0, 0])",
        duplicate,
    )
    .adjustable(),
    edit(
        "mesh.separate",
        "Separate",
        "Mesh",
        "P",
        Needs::Parts,
        "",
        separate,
    ),
    edit(
        "mesh.smooth",
        "Smooth vertices",
        "Mesh",
        "",
        Needs::Parts,
        "factor: how far, from 0 to 1 (0.5); times: how often (1)",
        |s, p| {
            let f = p.f32("factor", 0.5)?.clamp(0.0, 1.0);
            let t = p.count("times", 1, 1, 1000)?;
            let m = mesh::smooth_vertices(&s.editing()?.1.mesh, f, t, Some(&s.parts().verts));
            s.put_mesh(m)?;
            Ok(Value::Null)
        },
    )
    .adjustable(),
    edit(
        "mesh.flip",
        "Flip normals",
        "Mesh",
        "",
        Needs::Parts,
        "",
        |s, _| {
            let mut m = (*s.editing()?.1.mesh).clone();
            for f in &s.parts().faces {
                m.flip(*f as usize);
            }
            s.put_mesh(m)?;
            Ok(Value::Null)
        },
    ),
    edit(
        "mesh.outside",
        "Recalculate normals",
        "Mesh",
        "Shift+N",
        Needs::EditMode,
        "",
        |s, _| {
            let mut m = (*s.editing()?.1.mesh).clone();
            mesh::orient_outwards(&mut m);
            s.put_mesh(m)?;
            Ok(Value::Null)
        },
    ),
    edit(
        "uv.markSeam",
        "Mark seam",
        "Mesh",
        "",
        Needs::EditMode,
        "clear: takes the mark off instead (false); from: selection, or map for every edge the \
         texture map comes apart at (selection)",
        seam,
    ),
    edit(
        "uv.unwrap",
        "Unwrap",
        "Mesh",
        "U",
        Needs::Mesh,
        "method: seams, charts, box, planar or sphere (seams where there are any, else charts); \
         even: rounds that even out the sizes between seams, 0 to keep the angles instead (10); \
         angle: where charts split, in degrees (66); margin: between charts, as a share of the \
         picture (0.01); scale: of a box, in pictures per metre (1); direction: of a planar one \
         ([0, 0, 1])",
        unwrap,
    )
    .adjustable(),
];

/// Puts the mesh in, with these faces selected.
pub(super) fn finish_faces(s: &mut Session, m: Mesh, faces: BTreeSet<u32>) -> Done {
    let m = s.put_mesh(m)?;
    let mode = s.parts().mode;
    let topo = s.topology(&m);
    let sel = Selection::from_faces(&m, SelectMode::Face, faces).in_mode(&m, &topo, mode);
    s.set_parts(sel);
    Ok(json!({ "faces": s.parts().faces.len() }))
}

type Edited = Result<(Mesh, BTreeSet<u32>), MeshError>;

fn by_faces(s: &mut Session, how: impl Fn(&Mesh, &BTreeSet<u32>) -> Edited) -> Done {
    let (out, faces) = how(&s.editing()?.1.mesh, &s.parts().faces)?;
    finish_faces(s, out, faces)
}

fn by_verts(s: &mut Session, how: impl Fn(&Mesh, &BTreeSet<u32>) -> Edited) -> Done {
    let (out, faces) = how(&s.editing()?.1.mesh, &s.parts().verts)?;
    finish_faces(s, out, faces)
}

fn cut(s: &mut Session, p: Params<'_>) -> Done {
    let e = if p.get("edge").is_some() {
        match p.indices("edge")?[..] {
            [a, b] => edge_key(a, b),
            _ => return Err("“edge” must be two vertex numbers".into()),
        }
    } else {
        let mut e = s.parts().edges.iter();
        match (e.next(), e.next()) {
            (Some(e), None) => *e,
            _ => return Err("select one edge the cut should cross, or give “edge”".into()),
        }
    };
    let (cuts, slide) = (p.count("cuts", 1, 1, 256)?, p.f32("slide", 0.0)?);
    let (out, edges) = mesh::loop_cut(&s.editing()?.1.mesh, e, cuts, slide)?;
    let m = s.put_mesh(out)?;
    let topo = s.topology(&m);
    // A cut has no faces of its own to select.
    let mode = match s.parts().mode {
        SelectMode::Face => SelectMode::Edge,
        m => m,
    };
    let sel = Selection::from_edges(&m, &topo, SelectMode::Edge, edges).in_mode(&m, &topo, mode);
    s.set_parts(sel);
    Ok(json!({ "edges": s.parts().edges.len() }))
}

fn merge(s: &mut Session, p: Params<'_>) -> Done {
    let m = s.editing()?.1.mesh.clone();
    let picked = &s.parts().verts;
    let (out, verts) = match p.number("distance")? {
        Some(d) => (
            mesh::merge_by_distance(&m, d.max(0.0), Some(picked)).0,
            BTreeSet::new(),
        ),
        None => mesh::merge_at_centre(&m, picked)?,
    };
    let new = s.put_mesh(out)?;
    let topo = s.topology(&new);
    let mode = s.parts().mode;
    s.set_parts(Selection::from_verts(&new, &topo, mode, verts));
    Ok(json!({ "merged": m.vertex_count().saturating_sub(new.vertex_count()) }))
}

fn delete(s: &mut Session, p: Params<'_>) -> Done {
    let m = &s.editing()?.1.mesh;
    let sel = s.parts();
    let what = match (p.get("what"), sel.mode) {
        (Some(_), _) => p.choice("what", &["vertices", "edges", "faces"])?,
        (None, SelectMode::Vertex) => "vertices",
        (None, SelectMode::Edge) => "edges",
        (None, SelectMode::Face) => "faces",
    };
    let out = match what {
        "vertices" => mesh::delete_vertices(m, &sel.verts),
        "edges" => mesh::delete_edges(m, &sel.edges),
        _ => mesh::delete_faces(m, &sel.faces),
    };
    let mode = sel.mode;
    s.put_mesh(out)?;
    s.set_parts(Selection::none(mode));
    Ok(Value::Null)
}

/// Some faces of a mesh as one of their own.
fn cut_out(m: &Mesh, keep: impl Fn(u32) -> bool) -> Mesh {
    let mut out = m.with_faces(|f| keep(f as u32));
    out.compact();
    out
}

const PICK: &str = "select at least one face";

fn duplicate(s: &mut Session, p: Params<'_>) -> Done {
    let by = p.vec3("by")?.unwrap_or_default();
    let faces = &s.parts().faces;
    if faces.is_empty() {
        return Err(PICK.into());
    }
    let mut all = (*s.editing()?.1.mesh).clone();
    let mut copy = cut_out(&all, |f| faces.contains(&f));
    copy.map_positions(|_, p| p + by);
    let first = all.face_count() as u32;
    all.append(&copy, 0)?;
    let new = (first..all.face_count() as u32).collect();
    finish_faces(s, all, new)
}

fn separate(s: &mut Session, _: Params<'_>) -> Done {
    let (id, data) = s.editing()?;
    let faces = &s.parts().faces;
    if faces.is_empty() {
        return Err(PICK.into());
    }
    let rest = cut_out(&data.mesh, |f| !faces.contains(&f));
    if rest.is_empty() {
        return Err("select only some of the faces".into());
    }
    let new = MeshData {
        mesh: Arc::new(cut_out(&data.mesh, |f| faces.contains(&f))),
        ..data.clone()
    };
    let o = s
        .scene()
        .object(id)
        .cloned()
        .ok_or(EngineError::from("the object being edited is gone"))?;
    let new = s
        .scene_mut()
        .add(&o.name, ObjectKind::Mesh(new), o.transform, o.parent);
    let mode = s.parts().mode;
    s.put_mesh(rest)?;
    s.set_parts(Selection::none(mode));
    Ok(json!({ "object": new }))
}

fn seam(s: &mut Session, p: Params<'_>) -> Done {
    let on = !p.flag("clear", false)?;
    let mut m = (*s.editing()?.1.mesh).clone();
    let edges = match p.choice("from", &["selection", "map"])? {
        "map" => mesh::map_borders(&m),
        _ => s.parts().edges.clone(),
    };
    if edges.is_empty() {
        return Err("select the edges to mark".into());
    }
    m.mark_seams(edges, on);
    let seams = m.seams().len();
    s.put_mesh(m)?;
    Ok(json!({ "seams": seams }))
}

fn unwrap(s: &mut Session, p: Params<'_>) -> Done {
    let method = match p.get("method") {
        Some(_) => p.choice("method", &["seams", "charts", "box", "planar", "sphere"])?,
        None => "",
    };
    let even = p.count("even", 10, 0, 100)?;
    let angle = p.f32("angle", 66.0)?.clamp(1.0, 180.0).to_radians();
    let margin = p.f32("margin", 0.01)?.clamp(0.0, 0.2);
    let scale = p.size("scale", 1.0)?;
    let dir = p.vec3("direction")?.unwrap_or(Vec3::Z);
    let ids = match s.mode() {
        Mode::Edit(id) => vec![id],
        Mode::Object => s.selected().to_vec(),
    };
    let mut flat = mesh::Flat::default();
    for id in ids {
        if let Some(d) = s.scene_mut().object_mut(id).and_then(|o| o.mesh_mut()) {
            let mut m = (*d.mesh).clone();
            let how = match method {
                "" if m.seams().is_empty() => "charts",
                "" => "seams",
                m => m,
            };
            match how {
                "seams" => {
                    let one = mesh::unwrap_seams(&mut m, even, margin)?;
                    flat.charts += one.charts;
                    flat.cuts += one.cuts;
                    flat.stretch = flat.stretch.max(one.stretch);
                }
                "box" => mesh::unwrap_box(&mut m, scale),
                "planar" => mesh::unwrap_planar(&mut m, dir),
                "sphere" => mesh::unwrap_sphere(&mut m),
                _ => mesh::unwrap_charts(&mut m, angle, margin),
            }
            m.check()?;
            d.mesh = Arc::new(m);
        }
    }
    if flat.charts == 0 {
        return Ok(Value::Null);
    }
    Ok(json!({ "charts": flat.charts, "cuts": flat.cuts, "stretch": flat.stretch }))
}
