// SPDX-License-Identifier: MIT OR Apache-2.0
//! The document being worked on.

use crate::cmd::{command, Command, Needs};
use crate::params::Params;
use crate::{Done, EngineError};
use relieve_mesh::{Mesh, SelectMode, Selection, Topology};
use relieve_render::{Bake, Watch};
use relieve_scene::{MeshData, Object, ObjectId, ObjectKind, Scene};
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;

/// How far back the history goes.
const HISTORY: usize = 128;

/// What is being worked on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Whole objects.
    #[default]
    Object,
    /// The mesh of this object.
    Edit(ObjectId),
}

/// Everything the history brings back. Meshes and pictures are shared, so it is small.
#[derive(Clone, Debug, Default)]
struct State {
    scene: Scene,
    selected: Vec<ObjectId>,
    mode: Mode,
    parts: Selection,
    /// Of the document, not of the selection.
    revision: u64,
}

/// The last command that changed the document, to run again with other settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Last {
    /// Its id.
    pub id: &'static str,
    /// What it ran with.
    pub params: Value,
    /// What it answered.
    pub result: Value,
}

/// Making pictures for what is selected, which takes a while, away from the session.
#[derive(Debug)]
pub struct Baking {
    pub(crate) scene: Scene,
    pub(crate) chosen: Vec<ObjectId>,
    pub(crate) size: u32,
    /// What goes into them, if not only what nodes make.
    pub(crate) onto: Option<Bake>,
    id: &'static str,
    params: Value,
    revision: u64,
    /// How far along it is, and the way to stop it.
    pub watch: Arc<Watch>,
}

/// What came of a [`Baking`], for [`Session::take_baked`].
#[derive(Debug)]
pub struct Baked {
    pub(crate) scene: Scene,
    pub(crate) warnings: Vec<String>,
    id: &'static str,
    params: Value,
    revision: u64,
}

impl Baking {
    /// Does it.
    pub fn run(self) -> Result<Baked, EngineError> {
        let (scene, warnings) = match &self.onto {
            Some(how) => relieve_render::bake_onto(&self.scene, &self.chosen, how, &self.watch)?,
            None => {
                let stop = &self.watch.stop;
                let done =
                    relieve_render::bake(&self.scene, &self.chosen, self.size, stop, |a, b| {
                        self.watch.at(a, b)
                    })?;
                if done.0 == self.scene {
                    return Err("nothing selected has a material with nodes".into());
                }
                done
            }
        };
        Ok(Baked {
            scene,
            warnings,
            id: self.id,
            params: self.params,
            revision: self.revision,
        })
    }
}

/// A document and its history.
#[derive(Debug, Default)]
pub struct Session {
    now: State,
    undo: Vec<(&'static str, State)>,
    redo: Vec<(&'static str, State)>,
    /// Where the document is on disk.
    pub path: Option<PathBuf>,
    saved: u64,
    count: u64,
    /// The state before a gesture that is still going on.
    base: Option<State>,
    last: Option<Last>,
    topology: Option<(Arc<Mesh>, Arc<Topology>)>,
    /// What a command that makes pictures is to use instead of doing it again.
    pub(crate) baked: Option<Baked>,
    /// The brush stroke that is going on, or the last one.
    pub(crate) live: Option<crate::cmd::Live>,
    /// What the last command left out or could not do in full.
    pub warnings: Vec<String>,
    /// Puts the names that commands give into the language of whoever uses them.
    pub names: Option<fn(&str) -> String>,
}

impl Session {
    /// Works on a scene.
    pub fn new(scene: Scene) -> Session {
        let mut s = Session::default();
        s.replace(scene, None);
        s
    }

    /// The name to give to something new.
    pub(crate) fn called(&self, name: &str) -> String {
        self.names.map_or_else(|| name.to_owned(), |f| f(name))
    }

    /// Works on a scene that was never saved as it is, as a safety copy.
    pub fn recovered(scene: Scene) -> Session {
        let mut s = Session::new(scene);
        s.saved = 0;
        s
    }

    /// Works on another scene, with no history.
    pub(crate) fn replace(&mut self, scene: Scene, path: Option<PathBuf>) {
        self.count += 1;
        self.now = State {
            scene,
            revision: self.count,
            ..State::default()
        };
        self.saved = self.count;
        self.undo.clear();
        self.redo.clear();
        self.base = None;
        self.last = None;
        self.path = path;
    }

    /// The scene.
    pub fn scene(&self) -> &Scene {
        &self.now.scene
    }

    pub(crate) fn scene_mut(&mut self) -> &mut Scene {
        &mut self.now.scene
    }

    /// Whether objects or a mesh are being worked on.
    pub fn mode(&self) -> Mode {
        self.now.mode
    }

    /// The selected objects; the last is the active one.
    pub fn selected(&self) -> &[ObjectId] {
        &self.now.selected
    }

    /// The object that commands work on when only one can be.
    pub fn active(&self) -> Option<&Object> {
        let id = match self.now.mode {
            Mode::Edit(id) => id,
            Mode::Object => *self.now.selected.last()?,
        };
        self.now.scene.object(id)
    }

    /// The parts selected in the mesh being edited.
    pub fn parts(&self) -> &Selection {
        &self.now.parts
    }

    /// Changes with every change to the document, and comes back with undo.
    pub fn revision(&self) -> u64 {
        self.now.revision
    }

    /// Whether there is something to save.
    pub fn is_unsaved(&self) -> bool {
        self.saved != self.base.as_ref().unwrap_or(&self.now).revision
    }

    pub(crate) fn mark_saved(&mut self, path: PathBuf) {
        self.saved = self.now.revision;
        self.path = Some(path);
    }

    /// The names of what undo and redo would do.
    pub fn history(&self) -> (Option<&'static str>, Option<&'static str>) {
        (self.undo.last().map(|u| u.0), self.redo.last().map(|r| r.0))
    }

    /// The last command, while it can still be run again with other settings.
    pub fn last(&self) -> Option<&Last> {
        self.last.as_ref()
    }

    /// The edges of a mesh, kept until another one is asked for.
    pub fn topology(&mut self, mesh: &Arc<Mesh>) -> Arc<Topology> {
        match &self.topology {
            Some((m, t)) if Arc::ptr_eq(m, mesh) => t.clone(),
            // Only its vertices moved, as under a brush.
            Some((m, t)) if m.same_but_moved(mesh) => {
                let t = t.clone();
                self.topology = Some((mesh.clone(), t.clone()));
                t
            }
            _ => {
                let t = Arc::new(Topology::new(mesh));
                self.topology = Some((mesh.clone(), t.clone()));
                t
            }
        }
    }

    /// Whether the command can run now, and if not, why.
    pub fn can(&self, id: &str) -> Result<&'static Command, EngineError> {
        let c = command(id).ok_or_else(|| EngineError(format!("there is no command “{id}”")))?;
        let sel = !self.now.selected.is_empty();
        let mesh = self.active().is_some_and(|o| o.mesh().is_some());
        let editing = matches!(self.now.mode, Mode::Edit(_));
        let parts = editing && !self.now.parts.is_empty();
        let (ok, why) = match c.needs {
            Needs::Nothing => (true, ""),
            Needs::ObjectMode => (!editing, "works on whole objects; leave edit mode first"),
            Needs::Objects => (
                !editing && sel,
                "needs a selected object, outside edit mode",
            ),
            Needs::Mesh => (mesh, "needs a selected mesh"),
            Needs::EditMode => (editing, "works inside a mesh; enter edit mode first"),
            Needs::Parts => (
                parts,
                "needs selected vertices, edges or faces in edit mode",
            ),
            Needs::Selection => (
                if editing { parts } else { sel },
                "needs something selected",
            ),
            Needs::Undo => (!self.undo.is_empty(), "has nothing to work on"),
            Needs::Redo => (!self.redo.is_empty(), "has nothing to work on"),
        };
        if ok {
            Ok(c)
        } else {
            Err(EngineError(format!("“{}” {why}", c.label)))
        }
    }

    /// Runs a command. If it fails, or even breaks, the document stays as it was.
    pub fn execute(&mut self, id: &str, params: &Value) -> Done {
        self.cancel();
        let before = self.now.clone();
        let (c, out) = self.attempt(id, params)?;
        if c.changes {
            self.undo.push((c.label, before));
            if self.undo.len() > HISTORY {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        // Choosing something else ends the chance to adjust, as it would act on that.
        if c.changes || c.selects {
            self.last = c.adjustable.then(|| Last {
                id: c.id,
                params: params.clone(),
                result: out.clone(),
            });
        }
        Ok(out)
    }

    fn attempt(
        &mut self,
        id: &str,
        params: &Value,
    ) -> Result<(&'static Command, Value), EngineError> {
        let c = self.can(id)?;
        if !params.is_null() && !params.is_object() {
            return Err("the parameters must be an object, as {\"name\": value}".into());
        }
        for k in params.as_object().into_iter().flat_map(|o| o.keys()) {
            if !c.open && !c.param_names().any(|p| p == k) {
                let list: Vec<_> = c.param_names().collect();
                return Err(EngineError(if list.is_empty() {
                    format!("“{id}” takes no parameters")
                } else {
                    format!("“{id}” has no parameter “{k}”; it has {}", list.join(", "))
                }));
            }
        }
        self.warnings.clear();
        let before = self.now.clone();
        match catch_unwind(AssertUnwindSafe(|| (c.run)(self, Params(params)))) {
            Ok(Ok(v)) => {
                if c.changes {
                    self.count += 1;
                    self.now.revision = self.count;
                }
                Ok((c, v))
            }
            Ok(Err(e)) => {
                self.now = before;
                Err(e)
            }
            Err(_) => {
                self.now = before;
                Err(EngineError(format!(
                    "“{}” broke inside. Nothing was changed; please report it",
                    c.label
                )))
            }
        }
    }

    /// What one of the commands that make pictures would do now, to be done on another thread.
    pub fn baking(&self, id: &str, params: &Value) -> Result<Baking, EngineError> {
        let c = self.can(id)?;
        let mut b = Baking {
            scene: self.now.scene.clone(),
            chosen: self.now.selected.clone(),
            size: 0,
            onto: None,
            id: c.id,
            params: params.clone(),
            revision: self.now.revision,
            watch: Arc::default(),
        };
        crate::cmd::prepare(self, &mut b, c, params)?;
        Ok(b)
    }

    /// Runs the command with what was made elsewhere, if the document is still the same.
    pub fn take_baked(&mut self, baked: Baked) -> Done {
        self.cancel();
        if baked.revision != self.now.revision {
            return Err("the scene changed while the pictures were made; do it again".into());
        }
        let (id, params) = (baked.id, baked.params.clone());
        self.baked = Some(baked);
        let done = self.execute(id, &params);
        self.baked = None;
        done
    }

    /// Runs a command as part of a gesture: each call starts over from where the gesture began.
    pub fn preview(&mut self, id: &str, params: &Value) -> Done {
        match &self.base {
            Some(b) => self.now = b.clone(),
            None => self.base = Some(self.now.clone()),
        }
        self.attempt(id, params).map(|d| d.1)
    }

    /// Ends a gesture with a command, as one step in the history.
    pub fn commit(&mut self, id: &str, params: &Value) -> Done {
        self.execute(id, params)
    }

    /// Ends a gesture without a trace.
    pub fn cancel(&mut self) {
        if let Some(b) = self.base.take() {
            self.now = b;
        }
    }

    /// Whether a gesture is going on.
    pub fn is_previewing(&self) -> bool {
        self.base.is_some()
    }

    /// Runs the last command again from before it, with other settings.
    pub fn adjust(&mut self, params: &Value) -> Done {
        self.cancel();
        let (Some(last), Some((_, before))) = (self.last.clone(), self.undo.last().cloned()) else {
            return Err("there is nothing to adjust".into());
        };
        let after = std::mem::replace(&mut self.now, before);
        match self.attempt(last.id, params) {
            Ok((_, v)) => {
                self.last = Some(Last {
                    id: last.id,
                    params: params.clone(),
                    result: v.clone(),
                });
                Ok(v)
            }
            Err(e) => {
                self.now = after;
                Err(e)
            }
        }
    }

    pub(crate) fn step(&mut self, back: bool) -> Done {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some((label, state)) = from.pop() else {
            return Err("there is nothing left".into());
        };
        to.push((label, std::mem::replace(&mut self.now, state)));
        self.last = None;
        Ok(json!({ "step": label }))
    }

    pub(crate) fn set_selected(&mut self, ids: Vec<ObjectId>) {
        self.now.selected = ids;
    }

    pub(crate) fn set_parts(&mut self, parts: Selection) {
        self.now.parts = parts;
    }

    pub(crate) fn set_mode(&mut self, mode: Mode) {
        self.now.mode = mode;
    }

    /// The mesh being edited.
    pub fn editing(&self) -> Result<(ObjectId, &MeshData), EngineError> {
        let Mode::Edit(id) = self.now.mode else {
            return Err("enter edit mode first".into());
        };
        self.now
            .scene
            .object(id)
            .and_then(|o| o.mesh())
            .map(|m| (id, m))
            .ok_or_else(|| "the object being edited is gone".into())
    }

    /// Puts a new mesh in the object being edited.
    pub(crate) fn put_mesh(&mut self, mut mesh: Mesh) -> Result<Arc<Mesh>, EngineError> {
        mesh.drop_lost_seams();
        mesh.check()?;
        let (id, _) = self.editing()?;
        let mesh = Arc::new(mesh);
        if let Some(d) = self.now.scene.object_mut(id).and_then(|o| o.mesh_mut()) {
            d.mesh = mesh.clone();
        }
        Ok(mesh)
    }

    /// Which parts a click selects in edit mode.
    pub fn select_mode(&self) -> SelectMode {
        self.now.parts.mode
    }

    /// What there is to know about the document, for whoever cannot see it.
    pub fn describe(&self) -> Value {
        let scene = &self.now.scene;
        let places = scene.matrices();
        let objects: Vec<Value> = scene
            .objects
            .iter()
            .map(|o| {
                let mut v = json!({
                    "id": o.id, "name": o.name, "parent": o.parent,
                    "location": places.get(&o.id).map(|m| m.w_axis.truncate().to_array()),
                    "type": kind_name(o), "visible": o.visible, "rendered": o.rendered,
                });
                if let Some(d) = o.mesh() {
                    let list: Vec<_> = d.modifiers.iter().map(|m| m.modifier.kind()).collect();
                    v["vertices"] = json!(d.mesh.vertex_count());
                    v["faces"] = json!(d.mesh.face_count());
                    v["modifiers"] = json!(list);
                    v["materials"] = json!(d.slots);
                }
                v
            })
            .collect();
        let materials: Vec<Value> = scene
            .materials
            .iter()
            .map(|m| json!({ "id": m.id, "name": m.name }))
            .collect();
        let parts = &self.now.parts;
        json!({
            "objects": objects, "materials": materials, "camera": scene.camera,
            "selected": self.now.selected, "unsaved": self.is_unsaved(), "path": self.path,
            "mode": match self.now.mode { Mode::Object => "object", Mode::Edit(_) => "edit" },
            "parts": {
                "vertices": parts.verts.len(), "edges": parts.edges.len(),
                "faces": parts.faces.len()
            },
            "render": scene.render, "world": scene.world,
        })
    }
}

/// The word for what an object is.
fn kind_name(o: &Object) -> &'static str {
    match o.kind {
        ObjectKind::Mesh(_) => "mesh",
        ObjectKind::Light(_) => "light",
        ObjectKind::Camera(_) => "camera",
        ObjectKind::Empty => "empty",
    }
}
