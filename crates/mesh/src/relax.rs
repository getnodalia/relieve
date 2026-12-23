// SPDX-License-Identifier: MIT OR Apache-2.0
//! Relaxing a texture map: its points give way until lengths are as even as they can be, around
//! those that hold still.

use crate::flatten::{map_borders, Net, Sheet};
use crate::map::map_pieces;
use crate::mesh::{Mesh, MeshError};
use crate::topology::Topology;
use glam::{DVec2, Vec2};
use rayon::prelude::*;
use std::collections::BTreeSet;

/// Relaxes the pieces of the map that some of these corners are in, for at most `rounds`. Only
/// those corners move, but not the pinned ones, nor with `outline` those on the outline of a
/// piece. Pieces keep their size, and one with nothing to hold it, its place. Says how many
/// pieces there were.
pub fn relax_map(
    mesh: &mut Mesh,
    free: &[usize],
    rounds: u32,
    outline: bool,
) -> Result<usize, MeshError> {
    if !mesh.has_uvs() {
        return Err(MeshError::Selection(
            "the mesh has no texture map; unwrap it first",
        ));
    }
    let mut moves = vec![false; mesh.corner_count()];
    for c in free {
        if let Some(m) = moves.get_mut(*c) {
            *m = !mesh.pins().contains(&mesh.corners()[*c]);
        }
    }
    let topo = Topology::new(mesh);
    let apart = map_borders(mesh);
    let joined: Vec<bool> = topo
        .edges
        .iter()
        .map(|e| e.faces.len() == 2 && !apart.contains(&e.key))
        .collect();
    let sheet = Sheet::new(mesh, &topo, &joined);
    let piece = map_pieces(mesh);
    let mut pieces = vec![Vec::new(); piece.iter().max().map_or(0, |m| *m as usize + 1)];
    for (f, p) in piece.iter().enumerate() {
        pieces[*p as usize].push(f);
    }
    pieces.retain(|faces| faces.iter().any(|f| mesh.range(*f).any(|c| moves[c])));
    let done: Vec<Vec<(usize, Vec2)>> = pieces
        .par_iter()
        .map(|faces| relaxed(mesh, &sheet, faces, &moves, rounds, outline))
        .collect();
    let mut uvs = mesh.uvs().to_vec();
    for (c, p) in done.into_iter().flatten() {
        uvs[c] = p;
    }
    mesh.set_uvs(uvs)?;
    Ok(pieces.len())
}

/// The corners of a piece that go somewhere else, and where.
fn relaxed(
    mesh: &Mesh,
    sheet: &Sheet,
    faces: &[usize],
    moves: &[bool],
    rounds: u32,
    outline: bool,
) -> Vec<(usize, Vec2)> {
    let net = Net::new(mesh, sheet, faces);
    let corners: Vec<usize> = faces.iter().flat_map(|f| mesh.range(*f)).collect();
    let mut x = vec![DVec2::ZERO; net.len()];
    let mut held = vec![false; net.len()];
    for (c, i) in corners.iter().zip(&net.corners) {
        x[*i] = mesh.uvs()[*c].as_dvec2();
        held[*i] |= !moves[*c];
    }
    if outline {
        for (a, b) in &net.rim {
            held[*a] = true;
            held[*b] = true;
        }
    }
    // At the size the triangles have, and seen from the front.
    let (whole, covers) = net.areas(&x);
    let size = (whole / covers.abs()).sqrt();
    if !size.is_normal() || held.iter().all(|h| *h) {
        return Vec::new();
    }
    let middle = x.iter().sum::<DVec2>() / x.len() as f64;
    let by = DVec2::new(size * covers.signum(), size);
    x.iter_mut().for_each(|p| *p = (*p - middle) * by);
    // Triangles that lie turned over may get right again, but no more of them may.
    net.even(&mut x, &held, None, (rounds, 1e-4), |now, was| now <= was);
    corners
        .iter()
        .zip(&net.corners)
        .filter(|(_, i)| !held[**i])
        .map(|(c, i)| (*c, (x[*i] / by + middle).as_vec2()))
        .filter(|(_, p)| p.is_finite())
        .collect()
}

/// The corners of the pieces that these are in, without them: what gives way when they are moved.
pub fn map_rest(mesh: &Mesh, corners: &[usize]) -> Vec<usize> {
    let piece = map_pieces(mesh);
    let moved: BTreeSet<usize> = corners.iter().copied().collect();
    let of = |f: usize| mesh.range(f);
    let near: BTreeSet<u32> = (0..piece.len())
        .filter(|f| of(*f).any(|c| moved.contains(&c)))
        .map(|f| piece[f])
        .collect();
    (0..piece.len())
        .filter(|f| near.contains(&piece[*f]))
        .flat_map(of)
        .filter(|c| !moved.contains(c))
        .collect()
}
