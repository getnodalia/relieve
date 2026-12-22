// SPDX-License-Identifier: MIT OR Apache-2.0
//! Materials and the pictures on them.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Names a material in its scene.
pub type MaterialId = u32;
/// Names a picture in its scene.
pub type ImageId = u32;

/// What a picture does past its edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wrap {
    /// Starts over.
    #[default]
    Repeat,
    /// Goes back the way it came.
    Mirror,
    /// Keeps its last colour.
    Clamp,
}

/// A picture placed on a surface by its texture coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Texture {
    /// Which picture.
    pub image: ImageId,
    /// Moves it, in pictures.
    pub offset: Vec2,
    /// How many times it repeats.
    pub scale: Vec2,
    /// Turns it, in radians.
    pub rotation: f32,
    /// What happens past the edges, sideways and up.
    pub wrap: [Wrap; 2],
    /// Shows its pixels as squares.
    pub nearest: bool,
}

impl Default for Texture {
    fn default() -> Self {
        Texture {
            image: 0,
            offset: Vec2::ZERO,
            scale: Vec2::ONE,
            rotation: 0.0,
            wrap: [Wrap::Repeat; 2],
            nearest: false,
        }
    }
}

impl Texture {
    /// The place in the picture for a surface's coordinate, before wrapping. V goes up.
    pub fn place(&self, uv: Vec2) -> Vec2 {
        let p = uv * self.scale;
        let (s, c) = self.rotation.sin_cos();
        Vec2::new(c * p.x - s * p.y, s * p.x + c * p.y) + self.offset
    }
}

/// How a material treats its alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlphaMode {
    /// Ignores it.
    #[default]
    Opaque,
    /// There at this much or more, gone below.
    Mask(f32),
    /// Lets that share of the light through.
    Blend,
}

/// A physically based material: metal or not, rough or not, and glass.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Material {
    /// Its own number.
    pub id: MaterialId,
    /// Its name.
    pub name: String,
    /// Colour, multiplied with the picture.
    pub base_color: Vec3,
    /// How much of it is there.
    pub alpha: f32,
    /// What alpha means.
    pub alpha_mode: AlphaMode,
    /// 0 is a dielectric, 1 a metal.
    pub metallic: f32,
    /// 0 is a mirror, 1 chalk.
    pub roughness: f32,
    /// Index of refraction.
    pub ior: f32,
    /// How much light goes through instead of scattering: glass.
    pub transmission: f32,
    /// Light it gives off.
    pub emission: Vec3,
    /// How strong that light is.
    pub emission_strength: f32,
    /// Whether the back of its faces is drawn.
    pub double_sided: bool,
    /// Picture of the colour, with alpha.
    pub base_texture: Option<Texture>,
    /// Picture of roughness (green) and metal (blue).
    pub rough_metal_texture: Option<Texture>,
    /// Picture of small bumps, as normals.
    pub normal_texture: Option<Texture>,
    /// How strong the bumps are.
    pub normal_strength: f32,
    /// Picture of the light it gives off.
    pub emission_texture: Option<Texture>,
    /// Picture of baked shade (red). Kept for files; the renderer works shade out itself.
    pub occlusion_texture: Option<Texture>,
}

impl Default for Material {
    fn default() -> Self {
        Material {
            id: 0,
            name: String::new(),
            base_color: Vec3::splat(0.6),
            alpha: 1.0,
            alpha_mode: AlphaMode::Opaque,
            metallic: 0.0,
            roughness: 0.5,
            ior: 1.5,
            transmission: 0.0,
            emission: Vec3::ZERO,
            emission_strength: 1.0,
            double_sided: true,
            base_texture: None,
            rough_metal_texture: None,
            normal_texture: None,
            normal_strength: 1.0,
            emission_texture: None,
            occlusion_texture: None,
        }
    }
}

impl Material {
    /// Its pictures, those it has.
    pub fn textures(&self) -> impl Iterator<Item = &Texture> {
        [
            &self.base_texture,
            &self.rough_metal_texture,
            &self.normal_texture,
            &self.emission_texture,
            &self.occlusion_texture,
        ]
        .into_iter()
        .flatten()
    }

    /// Brings every number into its range.
    pub fn tidy(&mut self) {
        let unit = |v: &mut f32, or: f32| *v = if v.is_finite() { v.clamp(0.0, 1.0) } else { or };
        unit(&mut self.alpha, 1.0);
        unit(&mut self.metallic, 0.0);
        unit(&mut self.roughness, 0.5);
        unit(&mut self.transmission, 0.0);
        let some = |v: &mut f32, lo: f32, hi: f32, or: f32| {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { or }
        };
        some(&mut self.ior, 1.0, 4.0, 1.5);
        some(&mut self.emission_strength, 0.0, 1e6, 0.0);
        some(&mut self.normal_strength, 0.0, 10.0, 1.0);
        let colour = |c: &mut Vec3, hi: f32| {
            *c = if c.is_finite() {
                c.clamp(Vec3::ZERO, Vec3::splat(hi))
            } else {
                Vec3::ZERO
            }
        };
        colour(&mut self.base_color, 1.0);
        colour(&mut self.emission, 1e6);
    }
}

/// A picture, kept as the bytes of the PNG or JPEG file it came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Image {
    /// Its own number.
    pub id: ImageId,
    /// Its name.
    pub name: String,
    /// The file.
    #[serde(skip)]
    pub bytes: Arc<Vec<u8>>,
}

/// A picture as pixels: red, green, blue and alpha, eight bits each, top row first.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// Four bytes per pixel.
    pub rgba: Vec<u8>,
}

impl Image {
    /// The type of the file: `image/png`, `image/jpeg`, or `None` for something else.
    pub fn mime(&self) -> Option<&'static str> {
        match &self.bytes[..] {
            [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
            [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
            _ => None,
        }
    }

    /// Reads the pixels. Pictures wider or taller than 16384 are refused.
    pub fn decode(&self) -> Result<Pixels, String> {
        let format = match self.mime() {
            Some("image/png") => image::ImageFormat::Png,
            Some(_) => image::ImageFormat::Jpeg,
            None => return Err(format!("“{}” is not a PNG or JPEG picture", self.name)),
        };
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(&self.bytes[..]), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        limits.max_alloc = Some(1 << 30);
        reader.limits(limits);
        let img = reader
            .decode()
            .map_err(|e| format!("“{}” cannot be read: {e}", self.name))?
            .into_rgba8();
        Ok(Pixels {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        })
    }
}
