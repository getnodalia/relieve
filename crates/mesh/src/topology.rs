// SPDX-License-Identifier: MIT OR Apache-2.0
//! Who touches whom: edges with their faces, and the facts about a mesh that follow from them.

use crate::mesh::{edge_key, EdgeKey, Mesh};
use std::collections::HashMap;

/// An edge and the faces on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    /// Its vertices, the smaller index first.
    pub key: EdgeKey,
    /// The faces that use it. One: a border. Two: the usual. More: not a surface there.
    pub faces: Vec<u32>,
}

/// The edges of a mesh.
#[derive(Clone, Debug, Default)]
pub struct Topology {
    /// Every edge once, sorted by key.
    pub edges: Vec<Edge>,
    index: HashMap<EdgeKey, u32>,
    /// The face whose ring goes from the first vertex straight to the second.
    directed: HashMap<(u32, u32), u32>,
    /// Whether some direction is used twice: faces that disagree about which way is out.
    clash: bool,
}

impl Topology {
    /// Reads the edges of `mesh`.
    pub fn new(mesh: &Mesh) -> Topology {
        let mut uses: Vec<(EdgeKey, u32)> = Vec::with_capacity(mesh.corner_count());
        let mut directed = HashMap::with_capacity(mesh.corner_count());
        let mut clash = false;
        for f in 0..mesh.face_count() {
            for (a, b) in ring_edges(mesh.face(f)) {
                uses.push((edge_key(a, b), f as u32));
                clash |= directed.insert((a, b), f as u32).is_some();
            }
        }
        uses.sort_unstable();
        let mut edges: Vec<Edge> = Vec::with_capacity(uses.len() / 2 + 1);
        for (key, f) in uses {
            match edges.last_mut() {
                Some(e) if e.key == key => e.faces.push(f),
                _ => edges.push(Edge {
                    key,
                    faces: vec![f],
                }),
            }
        }
        let index = edges
            .iter()
            .enumerate()
            .map(|(i, e)| (e.key, i as u32))
            .collect();
        Topology {
            edges,
            index,
            directed,
            clash,
        }
    }

    /// The edge between two vertices, if there is one.
    pub fn edge(&self, key: EdgeKey) -> Option<&Edge> {
        self.edges.get(*self.index.get(&key)? as usize)
    }

    /// Where an edge is in [`Topology::edges`].
    pub fn edge_index(&self, key: EdgeKey) -> Option<usize> {
        self.index.get(&key).map(|i| *i as usize)
    }

    /// The faces on an edge; none when there is no such edge.
    pub fn faces_of(&self, key: EdgeKey) -> &[u32] {
        self.edge(key).map_or(&[], |e| &e.faces)
    }

    /// The face whose ring goes from `a` straight to `b`.
    pub fn face_from(&self, a: u32, b: u32) -> Option<u32> {
        self.directed.get(&(a, b)).copied()
    }

    /// Whether every edge has two faces that agree about which way is out: a closed solid.
    pub fn is_closed(&self) -> bool {
        !self.clash && !self.edges.is_empty() && self.edges.iter().all(|e| e.faces.len() == 2)
    }

    /// Whether no edge has more than two faces and neighbours agree about which way is out.
    pub fn is_manifold(&self) -> bool {
        !self.clash && self.edges.iter().all(|e| e.faces.len() <= 2)
    }

    /// Edges with one face.
    pub fn border_count(&self) -> usize {
        self.edges.iter().filter(|e| e.faces.len() == 1).count()
    }

    /// Edges with more than two faces.
    pub fn branching_count(&self) -> usize {
        self.edges.iter().filter(|e| e.faces.len() > 2).count()
    }
}

/// The directed edges around a face.
pub(crate) fn ring_edges(face: &[u32]) -> impl Iterator<Item = (u32, u32)> + '_ {
    face.iter()
        .copied()
        .zip(face.iter().copied().cycle().skip(1))
}
