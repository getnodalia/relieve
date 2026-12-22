// SPDX-License-Identifier: MIT OR Apache-2.0
//! Meshes after their modifiers, worked out once and kept.

use crate::object::{MeshData, ObjectId};
use crate::scene::Scene;
use glam::Mat4;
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
    others: Vec<Other>,
}

/// Another object that a modifier works with: its mesh after its own modifiers, and where it is
/// as the first one sees it.
#[derive(Clone, Debug)]
struct Other {
    id: ObjectId,
    seen: Result<(Arc<Mesh>, Mat4), MeshError>,
}

impl Other {
    fn same(&self, o: &Other) -> bool {
        self.id == o.id
            && match (&self.seen, &o.seen) {
                (Ok(a), Ok(b)) => Arc::ptr_eq(&a.0, &b.0) && a.1 == b.1,
                (Err(_), Err(_)) => true,
                _ => false,
            }
    }
}

/// Most objects that may work on each other in a row.
const DEEPEST: usize = 64;

/// Remembers the last result for each object.
#[derive(Clone, Debug, Default)]
pub struct Evaluator {
    kept: HashMap<ObjectId, Evaluated>,
    /// How many objects that need each other in a row are being worked out.
    depth: usize,
}

impl Evaluator {
    /// The object's mesh after its modifiers.
    pub fn get(&mut self, scene: &Scene, id: ObjectId, data: &MeshData) -> &Evaluated {
        self.depth += 1;
        let others = self.others(scene, id, &data.modifiers);
        self.depth -= 1;
        let stale = self.kept.get(&id).is_none_or(|e| {
            !Arc::ptr_eq(&e.from, &data.mesh)
                || e.list != data.modifiers
                || e.others.len() != others.len()
                || !e.others.iter().zip(&others).all(|(a, b)| a.same(b))
        });
        if stale {
            let (mesh, failed) = if data.modifiers.iter().any(|m| m.enabled) {
                let (m, f) = run(&data.mesh, &data.modifiers, &mut |id| {
                    let gone = MeshError::Selection("the other object is gone");
                    let o = others.iter().find(|o| o.id == id).ok_or(gone)?;
                    let (mesh, at) = o.seen.clone()?;
                    let mut mesh = (*mesh).clone();
                    mesh.transform(at);
                    Ok(mesh)
                });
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
                    others,
                },
            );
        }
        self.kept.entry(id).or_insert_with(|| Evaluated {
            mesh: data.mesh.clone(),
            failed: Vec::new(),
            from: data.mesh.clone(),
            list: Vec::new(),
            others: Vec::new(),
        })
    }

    /// What the modifiers of `id` need of other objects.
    fn others(&mut self, scene: &Scene, id: ObjectId, list: &[Entry]) -> Vec<Other> {
        let mut out: Vec<Other> = Vec::new();
        for with in list
            .iter()
            .filter(|e| e.enabled)
            .filter_map(|e| e.modifier.other())
        {
            if !out.iter().any(|o| o.id == with) {
                let seen = self.seen(scene, id, with);
                out.push(Other { id: with, seen });
            }
        }
        out
    }

    fn seen(
        &mut self,
        scene: &Scene,
        id: ObjectId,
        with: ObjectId,
    ) -> Result<(Arc<Mesh>, Mat4), MeshError> {
        if self.depth > DEEPEST || with == id || scene.needs(with, id) {
            return Err(MeshError::Selection("the two objects need each other"));
        }
        let data = scene.object(with).and_then(|o| o.mesh());
        let data = data.ok_or(MeshError::Selection("the other object is gone"))?;
        let at = scene.matrix(id).inverse() * scene.matrix(with);
        if !at.is_finite() {
            return Err(MeshError::Selection("one of the objects has no size"));
        }
        Ok((self.get(scene, with, data).mesh.clone(), at))
    }

    /// Forgets objects that are gone.
    pub fn keep(&mut self, there: impl Fn(ObjectId) -> bool) {
        self.kept.retain(|id, _| there(*id));
    }
}
