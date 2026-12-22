// SPDX-License-Identifier: MIT OR Apache-2.0
//! Working on a texture map by hand: its pieces, moving them, packing them and joining them.

use crate::flatten::map_borders;
use crate::mesh::{edge_key, EdgeKey, Mesh, MeshError};
use crate::select::{SelectMode, Selection};
use crate::topology::{ring_edges, Topology};
use crate::uv::{pack, Chart};
use glam::{Affine2, DVec2, Mat2, Vec2};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Corners of one vertex closer than this in the map are the same point of it.
const SAME: f32 = 1e-5;
/// Nothing goes farther from the picture than this.
const FAR: f32 = 1e5;

fn no_map() -> MeshError {
    MeshError::Selection("the mesh has no texture map; unwrap it first")
}

fn too_far() -> MeshError {
    MeshError::Parameter("that would send the map too far away")
}

/// Which piece of the map each face is in, numbered from 0 in the order of their first faces.
/// Without a map, no face is in any.
pub fn map_pieces(mesh: &Mesh) -> Vec<u32> {
    if !mesh.has_uvs() {
        return Vec::new();
    }
    let topo = Topology::new(mesh);
    let apart = map_borders(mesh);
    let mut piece = vec![u32::MAX; mesh.face_count()];
    let mut next = 0;
    for first in 0..piece.len() {
        if piece[first] != u32::MAX {
            continue;
        }
        piece[first] = next;
        let mut todo = vec![first];
        while let Some(f) = todo.pop() {
            for (a, b) in ring_edges(mesh.face(f)) {
                let e = edge_key(a, b);
                if apart.contains(&e) {
                    continue;
                }
                for g in topo.faces_of(e) {
                    if let Some(p) = piece.get_mut(*g as usize).filter(|p| **p == u32::MAX) {
                        *p = next;
                        todo.push(*g as usize);
                    }
                }
            }
        }
        next += 1;
    }
    piece
}

/// Every face in the pieces of the map that these faces are in.
pub fn whole_pieces(mesh: &Mesh, faces: &BTreeSet<u32>) -> BTreeSet<u32> {
    let piece = map_pieces(mesh);
    let want: BTreeSet<u32> = faces
        .iter()
        .filter_map(|f| piece.get(*f as usize).copied())
        .collect();
    (0..piece.len() as u32)
        .filter(|f| want.contains(&piece[*f as usize]))
        .collect()
}

/// The corners of the map that the selected parts are drawn with. What is joined to them in the
/// map comes along, so that moving them does not tear it. `only` keeps to the piece a face is in.
pub fn map_corners(mesh: &Mesh, parts: &Selection, only: Option<u32>) -> Vec<usize> {
    if !mesh.has_uvs() {
        return Vec::new();
    }
    let uv = mesh.uvs();
    let mut at: HashMap<u32, Vec<Vec2>> = HashMap::new();
    if parts.mode == SelectMode::Face {
        for f in &parts.faces {
            if *f as usize >= mesh.face_count() {
                continue;
            }
            for c in mesh.range(*f as usize) {
                let known = at.entry(mesh.corners()[c]).or_default();
                if !known.iter().any(|p| p.distance(uv[c]) <= SAME) {
                    known.push(uv[c]);
                }
            }
        }
    }
    let piece = only.map(|f| (f, map_pieces(mesh)));
    let mut out = Vec::new();
    for f in 0..mesh.face_count() {
        if let Some((only, piece)) = &piece {
            if piece.get(*only as usize) != piece.get(f) {
                continue;
            }
        }
        for c in mesh.range(f) {
            let v = mesh.corners()[c];
            let on = match parts.mode {
                SelectMode::Face => at
                    .get(&v)
                    .is_some_and(|k| k.iter().any(|p| p.distance(uv[c]) <= SAME)),
                _ => parts.verts.contains(&v),
            };
            if on {
                out.push(c);
            }
        }
    }
    out
}

/// The middle of the room some corners take in the map.
pub fn map_middle(mesh: &Mesh, corners: &[usize]) -> Option<Vec2> {
    let at = || corners.iter().filter_map(|c| mesh.uvs().get(*c)).copied();
    Some((at().reduce(Vec2::min)? + at().reduce(Vec2::max)?) * 0.5)
}

/// Moves some corners of the map.
pub fn map_transform(mesh: &mut Mesh, corners: &[usize], by: Affine2) -> Result<(), MeshError> {
    if !mesh.has_uvs() {
        return Err(no_map());
    }
    let mut uvs = mesh.uvs().to_vec();
    for c in corners {
        if let Some(u) = uvs.get_mut(*c) {
            *u = by.transform_point2(*u);
            if !u.is_finite() || u.abs().max_element() > FAR {
                return Err(too_far());
            }
        }
    }
    mesh.set_uvs(uvs)
}

/// The corners of each piece.
fn corners_of(mesh: &Mesh, piece: &[u32]) -> Vec<Vec<usize>> {
    let count = piece.iter().max().map_or(0, |m| *m as usize + 1);
    let mut out = vec![Vec::new(); count];
    for (f, p) in piece.iter().enumerate() {
        out[*p as usize].extend(mesh.range(f));
    }
    out
}

/// Twice the area faces take in the map, negative when they are seen from behind.
fn area(mesh: &Mesh, faces: impl Iterator<Item = usize>) -> f64 {
    faces
        .map(|f| {
            let uv = mesh.face_uvs(f);
            let Some(o) = uv.first() else { return 0.0 };
            uv.windows(2)
                .map(|w| f64::from((w[0] - *o).perp_dot(w[1] - *o)))
                .sum()
        })
        .sum()
}

/// Puts the pieces of the map side by side in the picture, `margin` apart. `turn` lays each the
/// way it takes the least room; `even` gives all of them the same detail for their real size.
/// Says how many there are.
pub fn pack_map(mesh: &mut Mesh, margin: f32, turn: bool, even: bool) -> Result<usize, MeshError> {
    if !mesh.has_uvs() {
        return Err(no_map());
    }
    let piece = map_pieces(mesh);
    let mut uvs = mesh.uvs().to_vec();
    let groups = corners_of(mesh, &piece);
    if even {
        let mut real = vec![0.0f64; groups.len()];
        let mut drawn = vec![0.0f64; groups.len()];
        for (f, p) in piece.iter().enumerate() {
            real[*p as usize] += f64::from(mesh.face_area_vector(f).length());
            drawn[*p as usize] += area(mesh, std::iter::once(f)).abs() * 0.5;
        }
        for (i, g) in groups.iter().enumerate() {
            if real[i] > 1e-18 && drawn[i] > 1e-18 {
                let k = (real[i] / drawn[i]).sqrt() as f32;
                for c in g {
                    uvs[*c] *= k;
                }
            }
        }
    }
    let count = groups.len();
    let charts: Vec<Chart> = groups
        .into_iter()
        .map(|g| {
            if turn {
                Chart::upright(g, &mut uvs)
            } else {
                Chart::new(g, &mut uvs)
            }
        })
        .collect();
    pack(&mut uvs, &charts, margin);
    mesh.set_uvs(uvs)?;
    Ok(count)
}

/// How to turn, scale and move points so that they come closest to others.
fn fit(pairs: &[(Vec2, Vec2)]) -> Option<Affine2> {
    let n = pairs.len().max(1) as f64;
    let sum = pairs.iter().fold((DVec2::ZERO, DVec2::ZERO), |s, p| {
        (s.0 + p.0.as_dvec2(), s.1 + p.1.as_dvec2())
    });
    let (from, to) = (sum.0 / n, sum.1 / n);
    let (mut dot, mut cross, mut size) = (0.0, 0.0, 0.0);
    for (a, b) in pairs {
        let (a, b) = (a.as_dvec2() - from, b.as_dvec2() - to);
        dot += a.dot(b);
        cross += a.perp_dot(b);
        size += a.length_squared();
    }
    if size < 1e-18 || dot.hypot(cross) < 1e-18 {
        return None;
    }
    let along = (DVec2::new(dot, cross) / size).as_vec2();
    let m = Mat2::from_cols(along, along.perp());
    Some(Affine2::from_mat2_translation(
        m,
        to.as_vec2() - m * from.as_vec2(),
    ))
}

/// An edge with the face on each side of it.
type Between = (EdgeKey, usize, usize);

/// Joins the pieces of the map on both sides of some edges: the smaller one is turned, scaled and
/// moved to fit the larger. Says how many times it joined two.
pub fn join_map(mesh: &mut Mesh, edges: &BTreeSet<EdgeKey>) -> Result<usize, MeshError> {
    if !mesh.has_uvs() {
        return Err(no_map());
    }
    let topo = Topology::new(mesh);
    let mut piece = map_pieces(mesh);
    let mut faces: Vec<Vec<usize>> = Vec::new();
    for (f, p) in piece.iter().enumerate() {
        let p = *p as usize;
        if faces.len() <= p {
            faces.resize(p + 1, Vec::new());
        }
        faces[p].push(f);
    }
    // The edges between each two pieces.
    let mut between: BTreeMap<(u32, u32), Vec<Between>> = BTreeMap::new();
    for e in edges {
        if let [f, g] = topo.faces_of(*e) {
            let (f, g) = (*f as usize, *g as usize);
            let (p, q) = (piece[f], piece[g]);
            if p != q {
                let (key, sides) = if p < q {
                    ((p, q), (f, g))
                } else {
                    ((q, p), (g, f))
                };
                between.entry(key).or_default().push((*e, sides.0, sides.1));
            }
        }
    }
    let mut uvs = mesh.uvs().to_vec();
    let corner = |m: &Mesh, f: usize, v: u32| m.range(f).find(|c| m.corners()[*c] == v);
    let mut joined = 0;
    for list in between.into_values() {
        // Joining others may have put these two together by now.
        let Some((_, f, g)) = list.first().copied() else {
            continue;
        };
        let (p, q) = (piece[f] as usize, piece[g] as usize);
        if p == q {
            continue;
        }
        let first_stays = faces[p].len() >= faces[q].len();
        let (stay, go) = if first_stays { (p, q) } else { (q, p) };
        let mut ends = BTreeMap::new();
        for (e, f, g) in &list {
            let (kept, moved) = if first_stays { (*f, *g) } else { (*g, *f) };
            for v in [e.0, e.1] {
                if let (Some(a), Some(b)) = (corner(mesh, moved, v), corner(mesh, kept, v)) {
                    ends.insert(v, (uvs[a], uvs[b]));
                }
            }
        }
        mesh.set_uvs(uvs.clone())?;
        let behind = |p: usize| area(mesh, faces[p].iter().copied()) < 0.0;
        let mirror = if behind(stay) == behind(go) {
            Affine2::IDENTITY
        } else {
            Affine2::from_scale(Vec2::new(-1.0, 1.0))
        };
        let pairs: Vec<(Vec2, Vec2)> = ends
            .values()
            .map(|(a, b)| (mirror.transform_point2(*a), *b))
            .collect();
        let Some(by) = fit(&pairs) else { continue };
        let by = by * mirror;
        for f in &faces[go] {
            for c in mesh.range(*f) {
                let v = mesh.corners()[c];
                uvs[c] = match ends.get(&v) {
                    Some((a, b)) if a.distance(uvs[c]) <= SAME => *b,
                    _ => by.transform_point2(uvs[c]),
                };
            }
        }
        let gone = std::mem::take(&mut faces[go]);
        for f in &gone {
            piece[*f] = stay as u32;
        }
        faces[stay].extend(gone);
        joined += 1;
    }
    if joined == 0 {
        return Err(MeshError::Selection(
            "select edges with a different piece of the map on each side",
        ));
    }
    if uvs
        .iter()
        .any(|u| !u.is_finite() || u.abs().max_element() > FAR)
    {
        return Err(too_far());
    }
    mesh.set_uvs(uvs)?;
    mesh.mark_seams(edges.iter().copied(), false);
    Ok(joined)
}
