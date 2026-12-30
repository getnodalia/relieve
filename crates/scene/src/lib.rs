// SPDX-License-Identifier: MIT OR Apache-2.0
//! A Relieve scene: objects in a tree, their meshes with modifiers, materials and pictures,
//! lights, cameras, the world around them, and the `.rel` file.
//!
//! Space is right-handed with Z up, in metres. Cameras and lights look along their own -Z, with
//! +Y up. Colours are linear light with the primaries of sRGB.

mod around;
mod eval;
mod file;
mod material;
pub mod nodes;
mod object;
mod scene;
mod units;

pub use around::{direction_around, place_around, Around};
pub use eval::{Evaluated, Evaluator};
pub use file::{
    from_bytes, is_own_path, load, save, to_bytes, write_atomic, FileError, EXTENSION,
    OLDER_EXTENSIONS,
};
pub use material::{
    AlphaMode, Image, ImageId, Inside, Material, MaterialId, Pixels, Texture, Wrap,
};
pub use object::{
    Camera, CameraKind, Light, LightKind, MeshData, Object, ObjectId, ObjectKind, Transform,
};
pub use scene::{RenderSettings, Scene, SceneError, ToneMap, World, WorldKind, MAX_OBJECTS};
pub use units::Unit;

#[cfg(test)]
mod tests;
