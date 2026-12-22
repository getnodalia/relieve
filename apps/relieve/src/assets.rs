// SPDX-License-Identifier: MIT OR Apache-2.0
//! The pictures inside the program.

const ICON: &[u8] = include_bytes!("../../../assets/icons/relieve-256.png");

/// Albrecht Dürer's Melencolia I, the picture of the loading banner.
pub const BANNER: &[u8] = include_bytes!("../../../assets/splash/melencolia-i.jpg");

/// The icon: red, green, blue and alpha, and its size.
pub fn icon() -> Option<(Vec<u8>, [usize; 2])> {
    let picture = image::load_from_memory_with_format(ICON, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (w, h) = picture.dimensions();
    Some((picture.into_raw(), [w as usize, h as usize]))
}
