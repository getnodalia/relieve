// SPDX-License-Identifier: MIT OR Apache-2.0
//! The live view of a scene: where it is seen from, drawing it on the GPU, and finding what is
//! under the pointer. It knows nothing of windows.

mod code;
mod eye;
mod gpu;
mod marks;
mod paint;
mod pick;
mod pictures;
mod sky;

pub use eye::{Eye, Side, View};
pub use marks::{Capsule, Marks};
pub use paint::{Cage, Colors, Order, Painter, Shading};
pub use pick::{
    object_at, objects_in, part_at, parts_in, spot_at, Part, Snap, Spot, Surface, Touch, Under,
};
pub use wgpu;

#[cfg(test)]
mod tests;
