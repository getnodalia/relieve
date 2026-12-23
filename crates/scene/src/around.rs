// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pictures of everything around a place, which light a scene as that place was lit.

use crate::material::Image;
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// The most light a pixel may have: more than the sun in any picture that is not damaged.
const BRIGHTEST: f32 = 1e6;
/// Wider pictures are made smaller: nobody sees more, and they would fill the memory.
const WIDEST: u32 = 8192;

/// A picture of all directions: the way around from left to right, from straight up in its first
/// row to straight down in its last. Its middle is what is seen looking along +Y.
#[derive(Clone, Debug, PartialEq)]
pub struct Around {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// The light of each pixel, top row first, linear.
    pub light: Vec<Vec3>,
}

/// Where a direction is in such a picture, from 0 to 1 across and down.
pub fn place_around(d: Vec3) -> Vec2 {
    // The angle from both, as either alone loses it near an axis.
    let down = d.truncate().length().atan2(d.z) / PI;
    Vec2::new(0.5 + d.x.atan2(d.y) / TAU, down)
}

/// The direction shown at a place of such a picture.
pub fn direction_around(p: Vec2) -> Vec3 {
    let (s, c) = ((p.x - 0.5) * TAU).sin_cos();
    let (flat, up) = (p.y * PI).sin_cos();
    Vec3::new(s * flat, c * flat, up)
}

impl Around {
    /// Reads the light in a Radiance HDR, OpenEXR, PNG or JPEG picture.
    pub fn read(image: &Image) -> Result<Around, String> {
        use image::ImageFormat as F;
        let name = &image.name;
        let format = match &image.bytes[..] {
            [b'#', b'?', ..] => F::Hdr,
            [0x76, 0x2f, 0x31, 0x01, ..] => F::OpenExr,
            _ => match image.mime() {
                Some("image/png") => F::Png,
                Some(_) => F::Jpeg,
                None => return Err(format!("“{name}” is not an HDR, EXR, PNG or JPEG picture")),
            },
        };
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(&image.bytes[..]), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        limits.max_alloc = Some(3 << 30);
        reader.limits(limits);
        let img = reader
            .decode()
            .map_err(|e| format!("“{name}” cannot be read: {e}"))?;
        // Only the last two kinds keep what the screen shows instead of the light.
        let shown = matches!(format, F::Png | F::Jpeg);
        let img = img.into_rgb32f();
        let (width, height) = img.dimensions();
        if width < 2 || height < 2 {
            return Err(format!("“{name}” is too small to go all around"));
        }
        let to_light = |v: f32| match shown {
            true if v <= 0.04045 => v / 12.92,
            true => ((v + 0.055) / 1.055).powf(2.4),
            false if v.is_nan() => 0.0,
            false => v.clamp(0.0, BRIGHTEST),
        };
        let light = img
            .into_raw()
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| Vec3::from(p.map(to_light)))
            .collect();
        let all = Around {
            width,
            height,
            light,
        };
        Ok(if width > WIDEST {
            // Both are at most 16384.
            all.at_size(WIDEST, (height * WIDEST / width).max(2))
        } else {
            all
        })
    }

    /// The light from a direction, between pixels.
    pub fn at(&self, d: Vec3) -> Vec3 {
        let p = place_around(d) * Vec2::new(self.width as f32, self.height as f32) - 0.5;
        if !p.is_finite() {
            return Vec3::ZERO;
        }
        let (i, j) = (p.x.floor(), p.y.floor());
        let f = p - Vec2::new(i, j);
        let of = |x: i64, y: i64| {
            let x = x.rem_euclid(i64::from(self.width)) as usize;
            let y = y.clamp(0, i64::from(self.height) - 1) as usize;
            let i = y * self.width as usize + x;
            self.light.get(i).copied().unwrap_or_default()
        };
        let (i, j) = (i as i64, j as i64);
        of(i, j)
            .lerp(of(i + 1, j), f.x)
            .lerp(of(i, j + 1).lerp(of(i + 1, j + 1), f.x), f.y)
    }

    /// The same at another size, each new pixel the mean of those it covers. One larger than this
    /// repeats them.
    pub fn at_size(&self, width: u32, height: u32) -> Around {
        let (width, height) = (width.max(1), height.max(1));
        let span = |i: u32, new: u32, old: u32| {
            let at = |i: u32| (u64::from(i) * u64::from(old) / u64::from(new)) as usize;
            let from = at(i);
            from..at(i + 1).max(from + 1)
        };
        let mut light = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            let rows = span(y, height, self.height);
            for x in 0..width {
                let across = span(x, width, self.width);
                let (mut sum, mut n) = (Vec3::ZERO, 0u32);
                for r in rows.clone() {
                    let r = r * self.width as usize;
                    for l in self
                        .light
                        .get(r + across.start..r + across.end)
                        .unwrap_or_default()
                    {
                        sum += *l;
                        n += 1;
                    }
                }
                light.push(sum / n.max(1) as f32);
            }
        }
        Around {
            width,
            height,
            light,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(bytes: &[u8]) -> Image {
        Image {
            id: 1,
            name: "around".into(),
            bytes: std::sync::Arc::new(bytes.to_vec()),
        }
    }

    #[test]
    fn damaged_files_are_refused() {
        let whole = |img: image::DynamicImage, format| {
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, format).unwrap();
            out.into_inner()
        };
        let img = image::Rgb32FImage::from_fn(16, 8, |x, y| image::Rgb([x as f32, y as f32, 0.5]));
        for (format, shown) in [
            (image::ImageFormat::Hdr, false),
            (image::ImageFormat::OpenExr, false),
            (image::ImageFormat::Png, true),
        ] {
            let img = image::DynamicImage::ImageRgb32F(img.clone());
            let img = if shown { img.into_rgb8().into() } else { img };
            let file = whole(img, format);
            let a = Around::read(&image(&file)).unwrap();
            assert_eq!((a.width, a.height), (16, 8));
            // Half of what a screen shows is a fifth of the light.
            let want = if shown { 0.216 } else { 0.5 };
            assert!((a.light[3].z - want).abs() < 0.01, "{}", a.light[3]);
            for i in 0..file.len() {
                let _ = Around::read(&image(&file[..i]));
                let mut bad = file.clone();
                bad[i] ^= 0x55;
                if let Ok(a) = Around::read(&image(&bad)) {
                    let fine = |l: &Vec3| l.is_finite() && l.min_element() >= 0.0;
                    assert!(a.light.iter().all(fine));
                    assert_eq!(a.light.len(), a.width as usize * a.height as usize);
                }
            }
        }
        for bad in [&b""[..], b"#?", b"GIF89a", b"#?RADIANCE\n\n-Y 0 +X 0\n"] {
            Around::read(&image(bad)).unwrap_err();
        }
    }

    #[test]
    fn a_smaller_one_has_the_same_light() {
        let light: Vec<Vec3> = (0..24 * 12).map(|i| Vec3::splat((i % 7) as f32)).collect();
        let a = Around {
            width: 24,
            height: 12,
            light,
        };
        let mean = |a: &Around| a.light.iter().sum::<Vec3>().x / a.light.len() as f32;
        assert!((mean(&a.at_size(6, 4)) - mean(&a)).abs() < 1e-4);
        assert_eq!(a.at_size(24, 12), a);
        assert!(a.at_size(5, 5).light.iter().all(|l| l.is_finite()));
        assert_eq!(a.at(Vec3::NAN), Vec3::ZERO);
        assert!(a.at(Vec3::Z).is_finite() && a.at(-Vec3::Z).is_finite());
    }
}
