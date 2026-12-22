// SPDX-License-Identifier: MIT OR Apache-2.0
//! What is selected in a mesh, kept the same for vertices, edges and faces.

use crate::mesh::{edge_key, EdgeKey, Mesh};
use crate::topology::{ring_edges, Topology};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// What a click selects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelectMode {
    /// Vertices.
    #[default]
    Vertex,
    /// Edges.
    Edge,
    /// Faces.
    Face,
}

/// The selected parts of a mesh. The set of the mode is the one that counts; the other two
/// follow from it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Which set counts.
    pub mode: SelectMode,
    /// Selected vertices.
    pub verts: BTreeSet<u32>,
    /// Selected edges.
    pub edges: BTreeSet<EdgeKey>,
    /// Selected faces.
    pub faces: BTreeSet<u32>,
}

impl Selection {
    /// Nothing, in the given mode.
    pub fn none(mode: SelectMode) -> Selection {
        Selection {
            mode,
            ..Selection::default()
        }
    }

    /// Everything.
    pub fn all(mesh: &Mesh, topo: &Topology, mode: SelectMode) -> Selection {
        let mut s = Selection::none(mode);
        s.verts = (0..mesh.vertex_count() as u32).collect();
        s.edges = topo.edges.iter().map(|e| e.key).collect();
        s.faces = (0..mesh.face_count() as u32).collect();
        s
    }

    /// The vertices, and the edges and faces that have all of theirs in it.
    pub fn from_verts(mesh: &Mesh, topo: &Topology, mode: SelectMode, v: BTreeSet<u32>) -> Self {
        let verts: BTreeSet<u32> = v
            .into_iter()
            .filter(|v| (*v as usize) < mesh.vertex_count())
            .collect();
        let edges = topo
            .edges
            .iter()
            .map(|e| e.key)
            .filter(|(a, b)| verts.contains(a) && verts.contains(b))
            .collect();
        let faces = (0..mesh.face_count())
            .filter(|f| mesh.face(*f).iter().all(|v| verts.contains(v)))
            .map(|f| f as u32)
            .collect();
        Selection {
            mode,
            verts,
            edges,
            faces,
        }
    }

    /// The edges, their ends, and the faces that have all of theirs in it.
    pub fn from_edges(
        mesh: &Mesh,
        topo: &Topology,
        mode: SelectMode,
        e: BTreeSet<EdgeKey>,
    ) -> Self {
        let edges: BTreeSet<EdgeKey> = e.into_iter().filter(|e| topo.edge(*e).is_some()).collect();
        let faces = (0..mesh.face_count())
            .filter(|f| ring_edges(mesh.face(*f)).all(|(a, b)| edges.contains(&edge_key(a, b))))
            .map(|f| f as u32)
            .collect();
        Selection {
            mode,
            verts: edges.iter().flat_map(|(a, b)| [*a, *b]).collect(),
            edges,
            faces,
        }
    }

    /// The faces with their edges and vertices.
    pub fn from_faces(mesh: &Mesh, mode: SelectMode, f: BTreeSet<u32>) -> Selection {
        let faces: BTreeSet<u32> = f
            .into_iter()
            .filter(|f| (*f as usize) < mesh.face_count())
            .collect();
        let mut s = Selection::none(mode);
        for f in &faces {
            let ring = mesh.face(*f as usize);
            s.verts.extend(ring);
            s.edges
                .extend(ring_edges(ring).map(|(a, b)| edge_key(a, b)));
        }
        s.faces = faces;
        s
    }

    /// Works the other sets out again from the one the mode names.
    pub fn settle(&mut self, mesh: &Mesh, topo: &Topology) {
        *self = match self.mode {
            SelectMode::Vertex => {
                Selection::from_verts(mesh, topo, self.mode, std::mem::take(&mut self.verts))
            }
            SelectMode::Edge => {
                Selection::from_edges(mesh, topo, self.mode, std::mem::take(&mut self.edges))
            }
            SelectMode::Face => {
                Selection::from_faces(mesh, self.mode, std::mem::take(&mut self.faces))
            }
        };
    }

    /// The same parts, in another mode.
    pub fn in_mode(mut self, mesh: &Mesh, topo: &Topology, mode: SelectMode) -> Selection {
        self.mode = mode;
        self.settle(mesh, topo);
        self
    }

    /// Whether nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.verts.is_empty()
    }
}

/// Adds everything that touches the selection.
pub fn grow(mesh: &Mesh, topo: &Topology, s: &Selection) -> Selection {
    let mut verts = s.verts.clone();
    for f in 0..mesh.face_count() {
        let ring = mesh.face(f);
        if ring.iter().any(|v| s.verts.contains(v)) {
            verts.extend(ring);
        }
    }
    Selection::from_verts(mesh, topo, s.mode, verts)
}

/// Takes the outermost parts out of the selection.
pub fn shrink(mesh: &Mesh, topo: &Topology, s: &Selection) -> Selection {
    let mut verts = s.verts.clone();
    for f in 0..mesh.face_count() {
        let ring = mesh.face(f);
        if ring.iter().any(|v| !s.verts.contains(v)) {
            for v in ring {
                verts.remove(v);
            }
        }
    }
    Selection::from_verts(mesh, topo, s.mode, verts)
}

/// Everything joined to the given vertices.
pub fn linked(mesh: &Mesh, topo: &Topology, s: &Selection) -> Selection {
    let mut near: Vec<Vec<u32>> = vec![Vec::new(); mesh.vertex_count()];
    for e in &topo.edges {
        near[e.key.0 as usize].push(e.key.1);
        near[e.key.1 as usize].push(e.key.0);
    }
    let mut verts = s.verts.clone();
    let mut stack: Vec<u32> = verts.iter().copied().collect();
    while let Some(v) = stack.pop() {
        for w in near.get(v as usize).into_iter().flatten() {
            if verts.insert(*w) {
                stack.push(*w);
            }
        }
    }
    Selection::from_verts(mesh, topo, s.mode, verts)
}
