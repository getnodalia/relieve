// SPDX-License-Identifier: MIT OR Apache-2.0
//! Meshes after their modifiers, worked out once and kept.

use crate::object::{MeshData, ObjectId};
use relieve_mesh::modifier::{run, Entry};
use relieve_mesh::{Mesh, MeshError};
use std::collections::HashMap;
use std::sync::Arc;

/// A mesh after its modifiers.
#[derive(Clone, Debug)]
pub struct Evaluated {
    /// The result.
    pub mesh: Arc<Mesh>,
    /// Modifiers that could not be applied, by their place in the list, and why.
    pub failed: Vec<(usize, MeshError)>,
    from: Arc<Mesh>,
    list: Vec<Entry>,
}

/// Remembers the last result for each object.
#[derive(Clone, Debug, Default)]
pub struct Evaluator {
    kept: HashMap<ObjectId, Evaluated>,
}

impl Evaluator {
    /// The object's mesh after its modifiers.
    pub fn get(&mut self, id: ObjectId, data: &MeshData) -> &Evaluated {
        let stale = self
            .kept
            .get(&id)
            .is_none_or(|e| !Arc::ptr_eq(&e.from, &data.mesh) || e.list != data.modifiers);
        if stale {
            let (mesh, failed) = if data.modifiers.iter().any(|m| m.enabled) {
                let (m, f) = run(&data.mesh, &data.modifiers);
                (Arc::new(m), f)
            } else {
                (data.mesh.clone(), Vec::new())
            };
            self.kept.insert(
                id,
                Evaluated {
                    mesh,
                    failed,
                    from: data.mesh.clone(),
                    list: data.modifiers.clone(),
                },
            );
        }
        self.kept.entry(id).or_insert_with(|| Evaluated {
            mesh: data.mesh.clone(),
            failed: Vec::new(),
            from: data.mesh.clone(),
            list: Vec::new(),
        })
    }

    /// Forgets objects that are gone.
    pub fn keep(&mut self, there: impl Fn(ObjectId) -> bool) {
        self.kept.retain(|id, _| there(*id));
    }
}
