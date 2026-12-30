// SPDX-License-Identifier: MIT OR Apache-2.0
//! Working on the texture map of the mesh being edited.

use super::{edit, Command, Needs};
use crate::params::Params;
use crate::{Done, Session};
use glam::{Affine2, Mat2, Vec2};
use relieve_mesh as mesh;
use serde_json::{json, Value};

pub(super) const LIST: &[Command] = &[
    edit(
        "uv.move",
        "Move in the map",
        "",
        "",
        Needs::Parts,
        "by: how far, as [u, v] ([0, 0]); only: a face, to leave other pieces alone; \
         follow: the rest of the piece gives way, but for what is pinned (false)",
        |s, p| {
            let by = p.vec2("by")?.unwrap_or_default();
            place(s, p, |_| Affine2::from_translation(by))
        },
    )
    .adjustable(),
    edit(
        "uv.rotate",
        "Rotate in the map",
        "",
        "",
        Needs::Parts,
        "angle: in degrees, counter-clockwise (0); pivot: a point of the map (the middle of what \
         is selected); only: a face, to leave other pieces alone; \
         follow: the rest of the piece gives way, but for what is pinned (false)",
        |s, p| {
            let angle = p.f32("angle", 0.0)?.to_radians();
            place(s, p, |at| around(at, Mat2::from_angle(angle)))
        },
    )
    .adjustable(),
    edit(
        "uv.scale",
        "Scale in the map",
        "",
        "",
        Needs::Parts,
        "by: how much, as [u, v] ([1, 1]); pivot: a point of the map (the middle of what is \
         selected); only: a face, to leave other pieces alone; \
         follow: the rest of the piece gives way, but for what is pinned (false)",
        |s, p| {
            let by = p.vec2("by")?.unwrap_or(Vec2::ONE);
            place(s, p, |at| around(at, Mat2::from_diagonal(by)))
        },
    )
    .adjustable(),
    edit(
        "uv.relax",
        "Relax the map",
        "Mesh",
        "",
        Needs::Parts,
        "rounds: at most how many times (100); outline: holds the outline of each piece (false); \
         only: a face, to leave other pieces alone",
        |s, p| {
            let rounds = p.count("rounds", 100, 1, 1000)?;
            let outline = p.flag("outline", false)?;
            let mut m = (*s.editing()?.1.mesh).clone();
            let corners = mesh::map_corners(&m, s.parts(), only(p)?);
            let pieces = mesh::relax_map(&mut m, &corners, rounds, outline)?;
            s.put_mesh(m)?;
            Ok(json!({ "pieces": pieces }))
        },
    )
    .adjustable(),
    edit(
        "uv.pin",
        "Pin in the map",
        "Mesh",
        "",
        Needs::Parts,
        "clear: lets them go instead (false)",
        |s, p| {
            let on = !p.flag("clear", false)?;
            let mut m = (*s.editing()?.1.mesh).clone();
            m.pin(s.parts().verts.iter().copied(), on);
            let pins = m.pins().len();
            s.put_mesh(m)?;
            Ok(json!({ "pins": pins }))
        },
    ),
    edit(
        "uv.join",
        "Join in the map",
        "Mesh",
        "",
        Needs::Parts,
        "",
        |s, _| {
            let mut m = (*s.editing()?.1.mesh).clone();
            let joined = mesh::join_map(&mut m, &s.parts().edges)?;
            s.put_mesh(m)?;
            Ok(json!({ "joined": joined }))
        },
    ),
    edit(
        "uv.pack",
        "Pack the map",
        "Mesh",
        "",
        Needs::EditMode,
        "margin: between pieces, as a share of the picture (0.01); turn: lays each the way it \
         takes the least room (true); even: gives all the same detail for their real size (true)",
        |s, p| {
            let margin = p.f32("margin", 0.01)?.clamp(0.0, 0.2);
            let (turn, even) = (p.flag("turn", true)?, p.flag("even", true)?);
            let mut m = (*s.editing()?.1.mesh).clone();
            let pieces = mesh::pack_map(&mut m, margin, turn, even)?;
            s.put_mesh(m)?;
            Ok(json!({ "pieces": pieces }))
        },
    )
    .adjustable(),
];

/// How many rounds the rest of a piece gets to give way in: fewer for large meshes, since it has to
/// keep up with the hand.
fn follow(corners: usize) -> u32 {
    (400_000 / corners.max(1)).clamp(5, 30) as u32
}

fn around(at: Vec2, m: Mat2) -> Affine2 {
    Affine2::from_mat2_translation(m, at - m * at)
}

/// The face whose piece of the map is the only one to work on.
fn only(p: Params<'_>) -> Result<Option<u32>, crate::EngineError> {
    p.get("only")
        .map(|_| p.count("only", 0, 0, u32::MAX))
        .transpose()
}

/// Moves what is selected, as `how` says from the pivot.
fn place(s: &mut Session, p: Params<'_>, how: impl Fn(Vec2) -> Affine2) -> Done {
    let mut m = (*s.editing()?.1.mesh).clone();
    let only = only(p)?;
    if !m.has_uvs() {
        return Err("the mesh has no texture map; unwrap it first".into());
    }
    let corners = mesh::map_corners(&m, s.parts(), only);
    let Some(middle) = mesh::map_middle(&m, &corners) else {
        return Err("nothing selected is in that piece of the map".into());
    };
    let at = p.vec2("pivot")?.unwrap_or(middle);
    mesh::map_transform(&mut m, &corners, how(at))?;
    if p.flag("follow", false)? {
        let rest = mesh::map_rest(&m, &corners);
        let rounds = follow(m.corner_count());
        mesh::relax_map(&mut m, &rest, rounds, false)?;
    }
    s.put_mesh(m)?;
    Ok(Value::Null)
}
