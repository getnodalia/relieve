// SPDX-License-Identifier: MIT OR Apache-2.0
//! Relieve's renderer: a path tracer on the CPU.
//!
//! A [`Stage`] is a scene made ready once: its triangles in a tree, its materials, pictures and
//! lights. A [`View`] says from where and how large. [`trace`] adds one light path per pixel to a
//! [`Film`]; calling it again makes the picture cleaner, so a window can show it as it comes.
//!
//! What it does: rough and smooth plastic, metal and glass, pictures on them, normal maps, soft
//! shadows from every light and from glowing surfaces, depth of field, and a sky. Light that has
//! bounced is limited to [`INDIRECT_LIMIT`] per path, which trades a little of the brightest
//! reflections of reflections for far fewer specks.

mod bvh;
mod film;
mod lights;
mod sample;
mod shade;
mod stage;
mod trace;

pub use film::{encode_exr, encode_png, encode_rgba, tone, Film};
pub use stage::Stage;
pub use trace::{trace, View, INDIRECT_LIMIT};

use relieve_scene::Scene;
use std::sync::atomic::AtomicBool;

/// Renders the scene from its camera with its settings. `report` hears how many of the samples
/// are done after each; `stop` ends early with what there is.
pub fn render(
    scene: &Scene,
    stop: &AtomicBool,
    mut report: impl FnMut(u32, u32),
) -> Result<Film, String> {
    let view = View::of_camera(scene)?;
    let stage = Stage::new(scene);
    let mut film = Film::new(view.width, view.height);
    let mut settings = scene.render;
    settings.tidy();
    for i in 0..settings.samples {
        if !trace(&stage, &view, &mut film, settings.bounces, stop) {
            break;
        }
        report(i + 1, settings.samples);
    }
    if film.passes == 0 {
        return Err("the render was stopped before the first sample".into());
    }
    Ok(film)
}

#[cfg(test)]
mod tests;
