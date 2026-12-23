// SPDX-License-Identifier: MIT OR Apache-2.0
//! Materials and the pictures on them.

use crate::nodes::Graph;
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
    /// Glass as thin as a window or a soap film: light goes straight through it.
    pub thin: bool,
    /// How far light goes inside, in metres, until it has the colour of `depth_color`; 0 leaves
    /// it as it is.
    pub depth: f32,
    /// The colour light takes inside.
    pub depth_color: Vec3,
    /// How much the inside scatters: how often per metre light changes its way. Smoke with a
    /// refraction of 1, milk with more.
    pub cloud: f32,
    /// Whether the inside scatters ahead (up to 1), back (down to -1) or everywhere alike.
    pub cloud_ahead: f32,
    /// A layer of varnish on top: how much of it there is.
    pub coat: f32,
    /// How rough the varnish is.
    pub coat_roughness: f32,
    /// The colour of the fuzz of a cloth, seen towards its edges; black for none.
    pub sheen: Vec3,
    /// How far around the fuzz spreads.
    pub sheen_roughness: f32,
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
    /// Steps that work parts of it out, in place of the numbers and pictures above.
    #[serde(skip_serializing_if = "Graph::is_plain")]
    pub nodes: Graph,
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
            thin: false,
            depth: 0.0,
            depth_color: Vec3::ONE,
            cloud: 0.0,
            cloud_ahead: 0.0,
            coat: 0.0,
            coat_roughness: 0.05,
            sheen: Vec3::ZERO,
            sheen_roughness: 0.4,
            emission: Vec3::ZERO,
            emission_strength: 1.0,
            double_sided: true,
            base_texture: None,
            rough_metal_texture: None,
            normal_texture: None,
            normal_strength: 1.0,
            emission_texture: None,
            occlusion_texture: None,
            nodes: Graph::default(),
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

    /// The pictures it needs, those of its nodes too.
    pub fn images(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.textures()
            .map(|t| t.image)
            .chain(self.nodes.pictures())
    }

    /// Brings every number into its range.
    pub fn tidy(&mut self) {
        self.nodes.tidy();
        let unit = |v: &mut f32, or: f32| *v = if v.is_finite() { v.clamp(0.0, 1.0) } else { or };
        unit(&mut self.alpha, 1.0);
        unit(&mut self.metallic, 0.0);
        unit(&mut self.roughness, 0.5);
        unit(&mut self.transmission, 0.0);
        unit(&mut self.coat, 0.0);
        unit(&mut self.coat_roughness, 0.0);
        unit(&mut self.sheen_roughness, 0.4);
        let some = |v: &mut f32, lo: f32, hi: f32, or: f32| {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { or }
        };
        some(&mut self.ior, 1.0, 4.0, 1.5);
        some(&mut self.depth, 0.0, 1e6, 0.0);
        some(&mut self.cloud, 0.0, 1e6, 0.0);
        some(&mut self.cloud_ahead, -0.95, 0.95, 0.0);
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
        colour(&mut self.depth_color, 1.0);
        colour(&mut self.sheen, 1.0);
        colour(&mut self.emission, 1e6);
    }

    /// Whether it only marks where an inside begins, as the edge of smoke does, and bends or
    /// reflects nothing itself.
    pub fn is_veil(&self) -> bool {
        self.transmission >= 1.0
            && self.metallic <= 0.0
            && self.ior < 1.001
            && self.coat <= 0.0
            && self.sheen == Vec3::ZERO
            && !self.thin
    }

    /// What its inside does to light.
    pub fn inside(&self) -> Inside {
        if self.thin || self.transmission <= 0.0 || (self.depth <= 0.0 && self.cloud <= 0.0) {
            return Inside::default();
        }
        let absorb = if self.depth > 0.0 {
            let c = self.depth_color.max(Vec3::splat(1e-4));
            Vec3::new(-c.x.ln(), -c.y.ln(), -c.z.ln()) / self.depth
        } else {
            Vec3::ZERO
        };
        Inside {
            absorb,
            cloud: self.cloud,
            color: self.base_color,
            ahead: self.cloud_ahead,
        }
    }
}

/// What the inside of a material does to light, per metre.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inside {
    /// How much of each colour it takes.
    pub absorb: Vec3,
    /// How often light meets something that scatters it.
    pub cloud: f32,
    /// How much of the light goes on from there.
    pub color: Vec3,
    /// Where to: 1 ahead, -1 back.
    pub ahead: f32,
}

/// A picture, kept as the bytes of the file it came from: PNG or JPEG, and HDR or EXR too for one
/// of everything around.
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
