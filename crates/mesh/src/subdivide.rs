// SPDX-License-Identifier: MIT OR Apache-2.0
//! Splitting faces, plain or towards a smooth surface.

use crate::mesh::{edge_key, Mesh, MeshError, MAX_CORNERS, MAX_VERTICES};
use crate::topology::{ring_edges, Topology};
use glam::{Vec2, Vec3};
use std::collections::{BTreeSet, HashMap};

/// Splits each picked face around its middle: triangles into four triangles, the others into
/// one four-sided face per corner. Faces beside them get the new vertices on their sides.
pub fn subdivide_faces(
    mesh: &Mesh,
    faces: &BTreeSet<u32>,
) -> Result<(Mesh, BTreeSet<u32>), MeshError> {
    let picked = |f: usize| faces.contains(&(f as u32));
    if !(0..mesh.face_count()).any(picked) {
        return Err(MeshError::Selection("select at least one face"));
    }
    if mesh.corner_count() * 4 > MAX_CORNERS || mesh.vertex_count() * 4 > MAX_VERTICES {
        return Err(MeshError::TooBig);
    }
    let mut out = Mesh {
        positions: mesh.positions().to_vec(),
        ..Mesh::default()
    };
    let mut mids: HashMap<(u32, u32), u32> = HashMap::new();
    for f in (0..mesh.face_count()).filter(|f| picked(*f)) {
        for (a, b) in ring_edges(mesh.face(f)) {
            let (p, q) = (mesh.positions()[a as usize], mesh.positions()[b as usize]);
            mids.entry(edge_key(a, b))
                .or_insert_with(|| out.push_vertex((p + q) * 0.5));
        }
    }
    let mut fresh = BTreeSet::new();
    for f in 0..mesh.face_count() {
        let (face, uvs) = (mesh.face(f), mesh.face_uvs(f));
        let n = face.len();
        let (slot, smooth) = (mesh.material(f), mesh.is_smooth(f));
        let mid = |i: usize| mids.get(&edge_key(face[i], face[(i + 1) % n])).copied();
        let muv = |i: usize| Some((*uvs.get(i)? + *uvs.get((i + 1) % n)?) * 0.5);
        let mut add = |verts: &[u32], uv: &[Option<Vec2>], new: bool| {
            let uv: Vec<Vec2> = uv.iter().filter_map(|u| *u).collect();
            if out.push_face(verts, &uv, slot, smooth) && new {
                fresh.insert(out.face_count() as u32 - 1);
            }
        };
        if !picked(f) {
            let mut verts = Vec::with_capacity(n);
            let mut uv = Vec::new();
            for (i, v) in face.iter().enumerate() {
                verts.push(*v);
                uv.push(uvs.get(i).copied());
                if let Some(m) = mid(i) {
                    verts.push(m);
                    uv.push(muv(i));
                }
            }
            add(&verts, &uv, false);
            continue;
        }
        let ms: Vec<u32> = (0..n).filter_map(mid).collect();
        if ms.len() != n {
            continue;
        }
        if n == 3 {
            for i in 0..3 {
                let j = (i + 2) % 3;
                add(
                    &[face[i], ms[i], ms[j]],
                    &[uvs.get(i).copied(), muv(i), muv(j)],
                    true,
                );
            }
            add(&ms, &[muv(0), muv(1), muv(2)], true);
        }
    }
    // Faces with more sides get a vertex in their middle.
    for f in (0..mesh.face_count()).filter(|f| picked(*f) && mesh.face(*f).len() != 3) {
        let (face, uvs) = (mesh.face(f), mesh.face_uvs(f));
        let n = face.len();
        let c = out.push_vertex(mesh.face_centre(f));
        let cuv = uvs.iter().copied().sum::<Vec2>() / n as f32;
        for i in 0..n {
            let j = (i + n - 1) % n;
            let (Some(m), Some(k)) = (
                mids.get(&edge_key(face[i], face[(i + 1) % n])),
                mids.get(&edge_key(face[j], face[i])),
            ) else {
                continue;
            };
            let uv: Vec<Vec2> = if uvs.is_empty() {
                Vec::new()
            } else {
                vec![
                    uvs[i],
                    (uvs[i] + uvs[(i + 1) % n]) * 0.5,
                    cuv,
                    (uvs[j] + uvs[i]) * 0.5,
                ]
            };
            if out.push_face(
                &[face[i], *m, c, *k],
                &uv,
                mesh.material(f),
                mesh.is_smooth(f),
            ) {
                fresh.insert(out.face_count() as u32 - 1);
            }
        }
    }
    out.follow_marks(mesh, |e| mids.get(&e).copied().into_iter().collect());
    out.check()?;
    Ok((out, fresh))
}

/// Subdivides the whole mesh `levels` times by Catmull and Clark's rules, or without moving
/// anything when `simple`. Borders become smooth curves of their own.
pub fn catmull_clark(mesh: &Mesh, levels: u32, simple: bool) -> Result<Mesh, MeshError> {
    let mut out = mesh.clone();
    for _ in 0..levels.min(8) {
        if out.corner_count().saturating_mul(4) > MAX_CORNERS / 4 {
            return Err(MeshError::TooBig);
        }
        out = refine(&out, simple);
    }
    if levels > 0 && !simple {
        out.set_smooth(true, |_| true);
    }
    Ok(out)
}

fn refine(mesh: &Mesh, simple: bool) -> Mesh {
    let topo = Topology::new(mesh);
    let (nv, ne, nf) = (mesh.vertex_count(), topo.edges.len(), mesh.face_count());
    let p = mesh.positions();
    let centres: Vec<Vec3> = (0..nf).map(|f| mesh.face_centre(f)).collect();
    let mut positions: Vec<Vec3> = Vec::with_capacity(nv + ne + nf);

    // Per vertex: faces around and the sum of their centres, edges around and the sum of their
    // middles; and the same for the sharp edges alone.
    let mut faces = vec![(0u32, Vec3::ZERO); nv];
    for f in 0..nf {
        for v in mesh.face(f) {
            let s = &mut faces[*v as usize];
            s.0 += 1;
            s.1 += centres[f];
        }
    }
    let mut edges = vec![(0u32, Vec3::ZERO); nv];
    let mut sharp = vec![(0u32, Vec3::ZERO); nv];
    for e in &topo.edges {
        let mid = (p[e.key.0 as usize] + p[e.key.1 as usize]) * 0.5;
        for v in [e.key.0, e.key.1] {
            let s = &mut edges[v as usize];
            s.0 += 1;
            s.1 += mid;
            if e.faces.len() != 2 {
                let s = &mut sharp[v as usize];
                s.0 += 1;
                s.1 += mid;
            }
        }
    }
    for v in 0..nv {
        let (n, sum) = faces[v];
        positions.push(if simple || n == 0 {
            p[v]
        } else if sharp[v].0 == 2 {
            p[v] * 0.5 + sharp[v].1 * 0.25
        } else if sharp[v].0 > 0 {
            p[v]
        } else {
            let k = n as f32;
            let (en, es) = edges[v];
            (sum / k + es / en.max(1) as f32 * 2.0 + p[v] * (k - 3.0)) / k
        });
    }
    for e in &topo.edges {
        let mid = (p[e.key.0 as usize] + p[e.key.1 as usize]) * 0.5;
        positions.push(match e.faces[..] {
            [a, b] if !simple => mid * 0.5 + (centres[a as usize] + centres[b as usize]) * 0.25,
            _ => mid,
        });
    }
    positions.extend_from_slice(&centres);

    let nc = mesh.corner_count();
    let mut out = Mesh {
        positions,
        starts: (0..=nc as u32).map(|i| i * 4).collect(),
        corners: Vec::with_capacity(nc * 4),
        uvs: Vec::with_capacity(if mesh.has_uvs() { nc * 4 } else { 0 }),
        normals: Vec::new(),
        materials: Vec::with_capacity(nc),
        smooth: Vec::with_capacity(nc),
        seams: Default::default(),
        pins: Default::default(),
    };
    out.follow_marks(mesh, |e| {
        topo.edge_index(e)
            .map(|i| (nv + i) as u32)
            .into_iter()
            .collect()
    });
    for f in 0..nf {
        let (face, uvs) = (mesh.face(f), mesh.face_uvs(f));
        let n = face.len();
        let mids: Vec<u32> = ring_edges(face)
            .map(|(a, b)| (nv + topo.edge_index(edge_key(a, b)).unwrap_or(0)) as u32)
            .collect();
        let cuv = uvs.iter().copied().sum::<Vec2>() / n as f32;
        for i in 0..n {
            let j = (i + n - 1) % n;
            out.corners
                .extend([face[i], mids[i], (nv + ne + f) as u32, mids[j]]);
            if !uvs.is_empty() {
                out.uvs.extend([
                    uvs[i],
                    (uvs[i] + uvs[(i + 1) % n]) * 0.5,
                    cuv,
                    (uvs[i] + uvs[j]) * 0.5,
                ]);
            }
            out.materials.push(mesh.material(f));
            out.smooth.push(mesh.is_smooth(f));
        }
    }
    out
}
