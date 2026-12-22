// SPDX-License-Identifier: MIT OR Apache-2.0
//! The picture as it gathers light, and as files.

use crate::clean::Guide;
use glam::Vec3;
use relieve_scene::{RenderSettings, ToneMap};
use std::io::Cursor;

/// Light gathered per pixel.
#[derive(Clone, Debug, Default)]
pub struct Film {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// Paths per pixel so far.
    pub passes: u32,
    /// The sum of red, green, blue and how much of the pixel is covered, top row first.
    pub sum: Vec<[f32; 4]>,
    /// What [`Film::clean`] goes by; nothing if it was not asked for.
    pub(crate) guides: Vec<Guide>,
}

impl Film {
    /// A dark one.
    pub fn new(width: u32, height: u32) -> Film {
        Film {
            width,
            height,
            passes: 0,
            sum: vec![[0.0; 4]; width as usize * height as usize],
            guides: Vec::new(),
        }
    }

    /// A dark one that also gathers what [`Film::clean`] needs, which takes five times the memory.
    pub fn to_clean(width: u32, height: u32) -> Film {
        let mut film = Film::new(width, height);
        film.guides = vec![Guide::default(); film.sum.len()];
        film
    }

    /// The mean light of every pixel, with alpha; colours are multiplied by it.
    pub fn light(&self) -> Vec<[f32; 4]> {
        let k = 1.0 / self.passes.max(1) as f32;
        self.sum.iter().map(|p| p.map(|v| v * k)).collect()
    }

    /// The picture for a screen: red, green, blue and alpha, eight bits each.
    pub fn pixels(&self, s: &RenderSettings) -> Vec<u8> {
        let gain = s.exposure.exp2();
        let k = 1.0 / self.passes.max(1) as f32;
        self.sum
            .iter()
            .flat_map(|p| {
                let a = if s.transparent {
                    (p[3] * k).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                // PNG keeps colours that are not multiplied by alpha.
                let c = Vec3::new(p[0], p[1], p[2]) * k / a.max(1e-4);
                let c = tone(c * gain, s.tone);
                [byte(c.x), byte(c.y), byte(c.z), (a * 255.0 + 0.5) as u8]
            })
            .collect()
    }
}

/// Light on the scale of a screen, from 0 to 1, still linear.
pub fn tone(c: Vec3, how: ToneMap) -> Vec3 {
    let c = c.max(Vec3::ZERO);
    match how {
        ToneMap::Standard => c.min(Vec3::ONE),
        ToneMap::Filmic => {
            // Khronos' neutral tone mapper: true colours up to 0.8, then a shoulder that fades
            // to white.
            let (start, fade) = (0.8 - 0.04, 0.15);
            let x = c.min_element();
            let c = c - if x < 0.08 { x - 6.25 * x * x } else { 0.04 };
            let peak = c.max_element();
            if peak < start {
                return c.max(Vec3::ZERO);
            }
            let d = 1.0 - start;
            let new = 1.0 - d * d / (peak + d - start);
            let g = 1.0 - 1.0 / (fade * (peak - new) + 1.0);
            (c * (new / peak)).lerp(Vec3::splat(new), g)
        }
    }
}

fn byte(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

/// A picture of eight-bit red, green, blue and alpha as a PNG file.
pub fn encode_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(width, height, rgba).ok_or("the picture has no size")?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// The finished picture as a PNG.
pub fn encode_png(film: &Film, s: &RenderSettings) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(film.width, film.height, film.pixels(s))
        .ok_or("the picture has no size")?;
    let mut out = Cursor::new(Vec::new());
    let done = if s.transparent {
        img.write_to(&mut out, image::ImageFormat::Png)
    } else {
        image::DynamicImage::from(img)
            .into_rgb8()
            .write_to(&mut out, image::ImageFormat::Png)
    };
    done.map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// The light itself as an OpenEXR, without exposure or tone.
pub fn encode_exr(film: &Film, s: &RenderSettings) -> Result<Vec<u8>, String> {
    let data = film
        .light()
        .into_iter()
        .flat_map(|[r, g, b, a]| [r, g, b, if s.transparent { a } else { 1.0 }])
        .collect();
    let img = image::Rgba32FImage::from_raw(film.width, film.height, data)
        .ok_or("the picture has no size")?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::OpenExr)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}
