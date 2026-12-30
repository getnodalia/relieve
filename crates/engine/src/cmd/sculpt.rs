// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sculpting the active mesh with brushes.

use super::{edit, Command, Needs};
use crate::params::Params;
use crate::session::Mode;
use crate::{Done, EngineError, Session};
use glam::{Mat4, Vec3};
use relieve_mesh::{remesh, Brush, Mesh, Sculptor, Selection, Stroke, MAX_REMESH};
use serde_json::json;
use std::sync::Arc;

pub(super) const LIST: &[Command] = &[
    edit(
        "sculpt.stroke",
        "Brush stroke",
        "",
        "",
        Needs::Mesh,
        "brush: draw, clay, inflate, smooth, flatten, pinch, crease or grab (draw); \
         points: where the brush goes, as [[x, y, z], …] in the world, on the surface, with null \
         where it is lifted; grab goes from the first to the last; radius: metres (0.25); \
         strength: from 0 to 1 (0.5); invert: does the opposite (false); \
         mirror: the axes of the object to do the same across, as “x” or “xy” (none)",
        stroke,
    ),
    edit(
        "mesh.remesh",
        "Remake with even faces",
        "Mesh",
        "",
        Needs::Mesh,
        "detail: how many faces along the longest side (96)",
        even,
    )
    .adjustable(),
];

/// The words for the brushes, in the order they are offered.
const BRUSHES: [(&str, Brush); 8] = [
    ("draw", Brush::Draw),
    ("clay", Brush::Clay),
    ("inflate", Brush::Inflate),
    ("smooth", Brush::Smooth),
    ("flatten", Brush::Flatten),
    ("pinch", Brush::Pinch),
    ("crease", Brush::Crease),
    ("grab", Brush::Grab),
];

/// Most points in a stroke.
const MAX_POINTS: usize = 200_000;

/// A stroke that may go on. A gesture sends the whole stroke each time, one point longer; what
/// was already done of it is kept here. It is also the start of the next stroke on the same mesh.
#[derive(Debug)]
pub(crate) struct Live {
    /// The mesh before the stroke, and after what is done of it.
    from: Arc<Mesh>,
    now: Arc<Mesh>,
    place: Mat4,
    how: Stroke,
    done: Vec<Option<Vec3>>,
    sculptor: Sculptor,
}

fn points(p: Params<'_>) -> Result<Vec<Option<Vec3>>, EngineError> {
    let says = "“points” must be a list of points, as [[x, y, z], …]";
    let list = p.get("points").and_then(|v| v.as_array());
    let list = list.filter(|l| l.iter().any(|v| !v.is_null()));
    let list = list.ok_or(says)?;
    if list.len() > MAX_POINTS {
        return Err("the stroke has too many points".into());
    }
    list.iter()
        .map(|v| {
            if v.is_null() {
                return Ok(None);
            }
            let at: Option<Vec<f32>> = v.as_array().filter(|a| a.len() == 3).and_then(|a| {
                a.iter()
                    .map(|n| n.as_f64().map(|n| n as f32).filter(|n| n.is_finite()))
                    .collect()
            });
            let at = at.and_then(|a| <[f32; 3]>::try_from(a).ok());
            at.map(|a| Some(Vec3::from(a))).ok_or_else(|| says.into())
        })
        .collect()
}

fn how(p: Params<'_>) -> Result<Stroke, EngineError> {
    let word = p.choice("brush", &BRUSHES.map(|b| b.0))?;
    let brush = BRUSHES.iter().find(|b| b.0 == word);
    let sides = p.text("mirror")?.unwrap_or("").to_lowercase();
    if let Some(c) = sides.chars().find(|c| !"xyz".contains(*c)) {
        return Err(EngineError(format!(
            "“mirror” is made of x, y and z, not “{c}”"
        )));
    }
    Ok(Stroke {
        brush: brush.map_or(Brush::Draw, |b| b.1),
        radius: p.size("radius", 0.25)?,
        strength: p.f32("strength", 0.5)?.clamp(0.0, 1.0),
        invert: p.flag("invert", false)?,
        mirror: ['x', 'y', 'z'].map(|c| sides.contains(c)),
    })
}

fn stroke(s: &mut Session, p: Params<'_>) -> Done {
    let (points, how) = (points(p)?, how(p)?);
    let o = s.active().ok_or("select a mesh first")?;
    let id = o.id;
    let mesh = o.mesh().ok_or("select a mesh first")?.mesh.clone();
    let place = s.scene().matrices().get(&id).copied().unwrap_or_default();
    // What is kept is taken out: a stroke that fails half way leaves nothing to go on from.
    let kept = s.live.take().filter(|l| l.place == place);
    let mut live = match kept {
        Some(l) if Arc::ptr_eq(&l.from, &mesh) && l.how == how && points.starts_with(&l.done) => l,
        Some(mut l) if Arc::ptr_eq(&l.now, &mesh) => {
            l.sculptor.again(how)?;
            (l.from, l.how) = (mesh.clone(), how);
            l.done.clear();
            l
        }
        _ => Live {
            from: mesh.clone(),
            now: mesh.clone(),
            place,
            how,
            done: Vec::new(),
            sculptor: Sculptor::new(&mesh, place, how)?,
        },
    };
    let left = points.get(live.done.len()..).unwrap_or(&[]);
    if !left.is_empty() {
        for to in left {
            live.sculptor.go(&mesh, *to)?;
        }
        live.done.extend_from_slice(left);
        live.now = Arc::new(live.sculptor.mesh(&mesh));
    }
    let moved = live.sculptor.moved();
    if let Some(d) = s.scene_mut().object_mut(id).and_then(|o| o.mesh_mut()) {
        d.mesh = live.now.clone();
    }
    s.live = Some(live);
    Ok(json!({ "moved": moved }))
}

fn even(s: &mut Session, p: Params<'_>) -> Done {
    let detail = p.count("detail", 96, 4, MAX_REMESH)?;
    let o = s.active().ok_or("select a mesh first")?;
    let id = o.id;
    let old = o.mesh().ok_or("select a mesh first")?.mesh.clone();
    let new = remesh(&old, detail)?;
    let faces = new.face_count();
    if let Some(d) = s.scene_mut().object_mut(id).and_then(|o| o.mesh_mut()) {
        d.mesh = Arc::new(new);
        d.smooth_angle = 180.0;
    }
    if old.has_uvs() {
        s.warnings
            .push("The new faces have no texture map; unwrap it again".into());
    }
    if matches!(s.mode(), Mode::Edit(_)) {
        let mode = s.select_mode();
        s.set_parts(Selection {
            mode,
            ..Selection::default()
        });
    }
    Ok(json!({ "faces": faces }))
}
