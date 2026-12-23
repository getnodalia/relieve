// SPDX-License-Identifier: MIT OR Apache-2.0
//! The scene itself.

use crate::material::{Image, ImageId, Material, MaterialId};
use crate::object::{Object, ObjectId, ObjectKind, Transform};
use crate::units::Unit;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Most objects a scene may have.
pub const MAX_OBJECTS: usize = 200_000;

/// What surrounds the scene.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorldKind {
    /// One colour.
    Flat,
    /// From the ground through the horizon to the zenith.
    #[default]
    Sky,
    /// A picture of a real place, all around.
    Picture,
}

/// The light from all around.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct World {
    /// One colour, a sky or a picture.
    pub kind: WorldKind,
    /// Colour at the horizon, or everywhere.
    pub horizon: Vec3,
    /// Colour straight up.
    pub zenith: Vec3,
    /// Colour below.
    pub ground: Vec3,
    /// How strong it is.
    pub strength: f32,
    /// The picture, which stays while another kind is shown.
    pub picture: Option<ImageId>,
    /// How far the picture is turned to the left around the scene, in degrees.
    pub turn: f32,
}

impl Default for World {
    fn default() -> Self {
        World {
            kind: WorldKind::Sky,
            horizon: Vec3::new(0.78, 0.82, 0.86),
            zenith: Vec3::new(0.30, 0.42, 0.60),
            ground: Vec3::new(0.32, 0.30, 0.28),
            strength: 0.6,
            picture: None,
            turn: 0.0,
        }
    }
}

impl World {
    /// The light from direction `d`. For a picture that is not there, that of a sky.
    pub fn light(&self, d: Vec3) -> Vec3 {
        let c = match self.kind {
            WorldKind::Flat => self.horizon,
            _ if d.z >= 0.0 => self.horizon.lerp(self.zenith, d.z.sqrt().min(1.0)),
            _ => self.horizon.lerp(self.ground, (-d.z * 6.0).min(1.0)),
        };
        c * self.strength
    }
}

/// How light becomes a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToneMap {
    /// As it is, cut off at white.
    Standard,
    /// Bright light fades to white like film.
    #[default]
    Filmic,
}

/// How to make the picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RenderSettings {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// Light paths per pixel.
    pub samples: u32,
    /// Times light may bounce.
    pub bounces: u32,
    /// Brighter or darker, in stops.
    pub exposure: f32,
    /// How light becomes a picture.
    pub tone: ToneMap,
    /// Leaves the background out.
    pub transparent: bool,
    /// Takes the noise out of the finished picture.
    pub clean: bool,
}

impl Default for RenderSettings {
    fn default() -> Self {
        RenderSettings {
            width: 1920,
            height: 1080,
            samples: 128,
            bounces: 8,
            exposure: 0.0,
            tone: ToneMap::Filmic,
            transparent: false,
            clean: true,
        }
    }
}

impl RenderSettings {
    /// Brings every number into its range.
    pub fn tidy(&mut self) {
        self.width = self.width.clamp(1, 16_384);
        self.height = self.height.clamp(1, 16_384);
        self.samples = self.samples.clamp(1, 65_536);
        self.bounces = self.bounces.clamp(1, 64);
        self.exposure = if self.exposure.is_finite() {
            self.exposure.clamp(-20.0, 20.0)
        } else {
            0.0
        };
    }
}

/// Why a scene was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneError(pub String);

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SceneError {}

/// Everything in a document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    /// In the order the outliner shows them.
    pub objects: Vec<Object>,
    /// Its materials.
    pub materials: Vec<Material>,
    /// Its pictures.
    pub images: Vec<Image>,
    /// What surrounds it.
    pub world: World,
    /// How to make the picture.
    pub render: RenderSettings,
    /// The camera the picture is taken with.
    pub camera: Option<ObjectId>,
    /// What lengths are shown and typed in.
    pub units: Unit,
    /// The next free number, for every kind of thing.
    next: u32,
}

impl Scene {
    /// An empty scene.
    pub fn new() -> Scene {
        Scene::default()
    }

    /// A number nothing has used.
    pub fn fresh_id(&mut self) -> u32 {
        self.next = self.next.saturating_add(1);
        self.next
    }

    /// The object with that number.
    pub fn object(&self, id: ObjectId) -> Option<&Object> {
        self.objects.iter().find(|o| o.id == id)
    }

    /// The object with that number, to change it.
    pub fn object_mut(&mut self, id: ObjectId) -> Option<&mut Object> {
        self.objects.iter_mut().find(|o| o.id == id)
    }

    /// The material with that number.
    pub fn material(&self, id: MaterialId) -> Option<&Material> {
        self.materials.iter().find(|m| m.id == id)
    }

    /// The picture with that number.
    pub fn image(&self, id: ImageId) -> Option<&Image> {
        self.images.iter().find(|i| i.id == id)
    }

    /// A name no object has: `base`, or `base 2`, `base 3`…
    pub fn free_name(&self, base: &str) -> String {
        free(base, self.objects.iter().map(|o| o.name.as_str()))
    }

    /// Adds an object and returns its number. The first camera becomes the scene's.
    pub fn add(
        &mut self,
        name: &str,
        kind: ObjectKind,
        transform: Transform,
        parent: Option<ObjectId>,
    ) -> ObjectId {
        let id = self.fresh_id();
        if self.camera.is_none() && matches!(kind, ObjectKind::Camera(_)) {
            self.camera = Some(id);
        }
        let parent = parent.filter(|p| self.object(*p).is_some());
        self.objects.push(Object {
            id,
            name: self.free_name(name),
            parent,
            transform: if transform.is_finite() {
                transform
            } else {
                Transform::default()
            },
            visible: true,
            rendered: true,
            kind,
        });
        id
    }

    /// Adds a material and returns its number.
    pub fn add_material(&mut self, mut m: Material) -> MaterialId {
        m.id = self.fresh_id();
        m.name = free(
            if m.name.is_empty() {
                "Material"
            } else {
                &m.name
            },
            self.materials.iter().map(|m| m.name.as_str()),
        );
        m.tidy();
        let id = m.id;
        self.materials.push(m);
        id
    }

    /// The picture that lights it, if one does.
    pub fn sky_picture(&self) -> Option<&Image> {
        if self.world.kind != WorldKind::Picture {
            return None;
        }
        self.image(self.world.picture?)
    }

    /// Adds a picture and returns its number.
    pub fn add_image(&mut self, name: &str, bytes: Vec<u8>) -> ImageId {
        let id = self.fresh_id();
        self.images.push(Image {
            id,
            name: name.to_owned(),
            bytes: std::sync::Arc::new(bytes),
        });
        id
    }

    /// Removes objects; what hung from them hangs from what they hung from, in the same place.
    pub fn remove(&mut self, ids: &HashSet<ObjectId>) {
        let places = self.matrices();
        let heir = |mut p: Option<ObjectId>| {
            for _ in 0..self.objects.len() + 1 {
                match p {
                    Some(id) if ids.contains(&id) => {
                        p = self.object(id).and_then(|o| o.parent);
                    }
                    _ => return p,
                }
            }
            None
        };
        let moves: HashMap<ObjectId, (Option<ObjectId>, Transform)> = self
            .objects
            .iter()
            .filter(|o| !ids.contains(&o.id) && o.parent.is_some_and(|p| ids.contains(&p)))
            .filter_map(|o| {
                let to = heir(o.parent);
                let base = to.and_then(|p| places.get(&p).copied()).unwrap_or_default();
                let local = base.inverse() * *places.get(&o.id)?;
                Some((o.id, (to, Transform::from_matrix(local).0)))
            })
            .collect();
        self.objects.retain(|o| !ids.contains(&o.id));
        for o in &mut self.objects {
            if let Some((p, t)) = moves.get(&o.id) {
                o.parent = *p;
                o.transform = *t;
            }
        }
        if self.camera.is_some_and(|c| ids.contains(&c)) {
            self.camera = self
                .objects
                .iter()
                .find(|o| matches!(o.kind, ObjectKind::Camera(_)))
                .map(|o| o.id);
        }
    }

    /// Hangs `child` from `parent`, or from nothing, without moving it. Refuses a loop.
    pub fn set_parent(
        &mut self,
        child: ObjectId,
        parent: Option<ObjectId>,
    ) -> Result<(), SceneError> {
        if let Some(p) = parent {
            if self.object(p).is_none() {
                return Err(SceneError(format!("there is no object {p}")));
            }
            let mut at = Some(p);
            for _ in 0..self.objects.len() + 1 {
                match at {
                    Some(a) if a == child => {
                        return Err(SceneError(
                            "an object cannot hang from itself or from what hangs from it".into(),
                        ))
                    }
                    Some(a) => at = self.object(a).and_then(|o| o.parent),
                    None => break,
                }
            }
        }
        let places = self.matrices();
        let base = parent
            .and_then(|p| places.get(&p).copied())
            .unwrap_or_default();
        let own = places.get(&child).copied().unwrap_or_default();
        let o = self
            .object_mut(child)
            .ok_or_else(|| SceneError(format!("there is no object {child}")))?;
        o.parent = parent;
        o.transform = Transform::from_matrix(base.inverse() * own).0;
        Ok(())
    }

    /// Where every object is in the world.
    pub fn matrices(&self) -> HashMap<ObjectId, Mat4> {
        let by_id: HashMap<ObjectId, &Object> = self.objects.iter().map(|o| (o.id, o)).collect();
        let mut out: HashMap<ObjectId, Mat4> = HashMap::with_capacity(self.objects.len());
        let mut chain: Vec<&Object> = Vec::new();
        for o in &self.objects {
            chain.clear();
            let mut at = Some(o);
            while let Some(a) = at {
                if out.contains_key(&a.id) || chain.len() > self.objects.len() {
                    break;
                }
                chain.push(a);
                at = a.parent.and_then(|p| by_id.get(&p).copied());
            }
            for a in chain.iter().rev() {
                let base = a
                    .parent
                    .and_then(|p| out.get(&p).copied())
                    .unwrap_or_default();
                out.insert(a.id, base * a.transform.matrix());
            }
        }
        out
    }

    /// Whether the modifiers of `id` work with `with`, itself or through others.
    pub fn needs(&self, id: ObjectId, with: ObjectId) -> bool {
        let mut known = HashSet::new();
        let mut todo = vec![id];
        while let Some(at) = todo.pop() {
            let list = self.object(at).and_then(|o| o.mesh());
            for m in list.into_iter().flat_map(|d| &d.modifiers) {
                match m.modifier.other() {
                    Some(o) if o == with => return true,
                    Some(o) if known.insert(o) => todo.push(o),
                    _ => {}
                }
            }
        }
        false
    }

    /// Where one object is in the world.
    pub fn matrix(&self, id: ObjectId) -> Mat4 {
        let mut out = Mat4::IDENTITY;
        let mut at = self.object(id);
        for _ in 0..self.objects.len() + 1 {
            let Some(o) = at else { break };
            out = o.transform.matrix() * out;
            at = o.parent.and_then(|p| self.object(p));
        }
        out
    }

    /// Whether an object and everything it hangs from is shown.
    pub fn is_shown(&self, id: ObjectId) -> bool {
        let mut at = self.object(id);
        for _ in 0..self.objects.len() + 1 {
            match at {
                Some(o) if !o.visible => return false,
                Some(o) => at = o.parent.and_then(|p| self.object(p)),
                None => return true,
            }
        }
        false
    }

    /// Checks what the rest of the program relies on. For scenes that come from a file.
    pub fn check(&mut self) -> Result<(), SceneError> {
        if self.objects.len() > MAX_OBJECTS {
            return Err(SceneError(format!(
                "the scene has more than {MAX_OBJECTS} objects"
            )));
        }
        let mut ids = HashSet::new();
        let all = self
            .objects
            .iter()
            .map(|o| o.id)
            .chain(self.materials.iter().map(|m| m.id))
            .chain(self.images.iter().map(|i| i.id));
        for id in all {
            if !ids.insert(id) {
                return Err(SceneError(format!("the number {id} is used twice")));
            }
            self.next = self.next.max(id);
        }
        let parents: HashMap<ObjectId, Option<ObjectId>> =
            self.objects.iter().map(|o| (o.id, o.parent)).collect();
        let mut sound: HashSet<ObjectId> = HashSet::new();
        for o in &self.objects {
            if !o.transform.is_finite() {
                return Err(SceneError(format!("“{}” is nowhere", o.name)));
            }
            let mut path = vec![o.id];
            let mut at = o.parent;
            while let Some(p) = at.filter(|p| !sound.contains(p)) {
                if path.contains(&p) {
                    return Err(SceneError(format!("“{}” hangs from itself", o.name)));
                }
                path.push(p);
                at = *parents
                    .get(&p)
                    .ok_or_else(|| SceneError(format!("“{}” hangs from nothing", o.name)))?;
            }
            sound.extend(path);
        }
        for m in &mut self.materials {
            m.tidy();
        }
        self.render.tidy();
        let is_camera = |c| {
            self.object(c)
                .is_some_and(|o| matches!(o.kind, ObjectKind::Camera(_)))
        };
        if self.camera.is_some_and(|c| !is_camera(c)) {
            self.camera = None;
        }
        Ok(())
    }

    /// The box around everything shown, in the world.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let places = self.matrices();
        let mut out: Option<(Vec3, Vec3)> = None;
        for o in &self.objects {
            let (Some(m), Some(at)) = (o.mesh(), places.get(&o.id)) else {
                continue;
            };
            let Some((lo, hi)) = m.mesh.bounds() else {
                continue;
            };
            for i in 0..8 {
                let c = Vec3::new(
                    if i & 1 == 0 { lo.x } else { hi.x },
                    if i & 2 == 0 { lo.y } else { hi.y },
                    if i & 4 == 0 { lo.z } else { hi.z },
                );
                let p = at.transform_point3(c);
                out = Some(out.map_or((p, p), |(a, b)| (a.min(p), b.max(p))));
            }
        }
        out
    }
}

fn free<'a>(base: &str, taken: impl Iterator<Item = &'a str>) -> String {
    let taken: HashSet<&str> = taken.collect();
    if !taken.contains(base) {
        return base.to_owned();
    }
    // “Cube 4” gives “Cube 5”, not “Cube 4 2”.
    let stem = match base.rsplit_once(' ') {
        Some((s, n)) if !s.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
            s
        }
        _ => base,
    };
    (2..)
        .map(|n: u32| format!("{stem} {n}"))
        .find(|n| !taken.contains(n.as_str()))
        .unwrap_or_else(|| base.to_owned())
}
