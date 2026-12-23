// SPDX-License-Identifier: MIT OR Apache-2.0
//! The picture around a scene on the GPU: as it is, and as surfaces that are more or less rough
//! reflect it. Both are worked out on a thread of their own.

use crate::gpu::Gpu;
use glam::Vec3;
use relieve_scene::{direction_around, Around, Image};
use std::f32::consts::PI;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// The most pixels across of the one that is seen.
const WIDE: u32 = 2048;
/// The pixels across of those that are reflected.
const SOFT: u32 = 128;
/// How rough a surface each of them is for. The shader counts on these steps. After them comes the
/// one for light that falls on a surface from everywhere.
const ROUGH: [f32; 6] = [0.25, 0.4, 0.55, 0.7, 0.85, 1.0];

/// A picture ready for the GPU, one layer after the other.
struct Layers {
    size: [u32; 2],
    count: u32,
    texels: Vec<u32>,
}

type Ready = (Arc<Vec<u8>>, Option<[Layers; 2]>);

pub(crate) struct Sky {
    of: Option<Arc<Vec<u8>>>,
    /// Whether the views are those of `of`.
    there: bool,
    sharp: wgpu::TextureView,
    soft: wgpu::TextureView,
    sampler: wgpu::Sampler,
    send: Sender<Ready>,
    ready: Receiver<Ready>,
    waiting: usize,
}

impl Sky {
    pub fn new(gpu: &Gpu) -> Sky {
        let (send, ready) = channel();
        let none = |count| Layers {
            size: [1, 1],
            count,
            texels: vec![0; count as usize],
        };
        Sky {
            of: None,
            there: false,
            sharp: upload(gpu, &none(1), false),
            soft: upload(gpu, &none(ROUGH.len() as u32 + 1), true),
            sampler: gpu.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("sky"),
                address_mode_u: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            send,
            ready,
            waiting: 0,
        }
    }

    pub fn busy(&self) -> bool {
        self.waiting > 0
    }

    /// Whether the picture is there to be shown.
    pub fn there(&self) -> bool {
        self.there
    }

    /// Asks for a picture and takes in what is ready. Returns whether there are new views.
    pub fn show(&mut self, gpu: &Gpu, image: Option<&Image>) -> bool {
        // Without one, the last stays for when it is wanted again.
        if let Some(i) = image {
            if !self.of.as_ref().is_some_and(|b| Arc::ptr_eq(b, &i.bytes)) {
                self.of = Some(i.bytes.clone());
                self.there = false;
                let (send, image) = (self.send.clone(), i.clone());
                let most = gpu.device.limits().max_texture_dimension_2d.min(WIDE);
                let work = move || {
                    // One that cannot be read is not shown; it was checked when it came in.
                    let made = Around::read(&image).ok().map(|a| layers(&a, most));
                    let _ = send.send((image.bytes, made));
                };
                if std::thread::Builder::new().spawn(work).is_ok() {
                    self.waiting += 1;
                }
            }
        }
        let mut new = false;
        while let Ok((bytes, made)) = self.ready.try_recv() {
            self.waiting = self.waiting.saturating_sub(1);
            let wanted = self.of.as_ref().is_some_and(|b| Arc::ptr_eq(b, &bytes));
            if let (true, Some([sharp, soft])) = (wanted, made) {
                self.sharp = upload(gpu, &sharp, false);
                self.soft = upload(gpu, &soft, true);
                self.there = true;
                new = true;
            }
        }
        new
    }

    /// What the shader needs of every picture.
    pub fn group(&self, gpu: &Gpu, frame: &wgpu::Buffer) -> wgpu::BindGroup {
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout: &gpu.frame,
            entries: &[
                entry(0, frame.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(&self.sharp)),
                entry(2, wgpu::BindingResource::TextureView(&self.soft)),
                entry(3, wgpu::BindingResource::Sampler(&self.sampler)),
            ],
        })
    }
}

fn layers(a: &Around, most: u32) -> [Layers; 2] {
    let wide = a.width.min(most);
    // One of another shape is stretched to go all around, as in the render.
    let high = a.height.min(most / 2).max(1);
    let sharp = a.at_size(wide, high);
    let (w, h) = (SOFT, SOFT / 2);
    let mut texels = Vec::with_capacity((w * h) as usize * (ROUGH.len() + 1));
    let (fine, rough) = (Source::new(a, w, h), Source::new(a, w / 2, h / 2));
    for r in ROUGH.map(Some).into_iter().chain([None]) {
        let from = if r.is_some_and(|r| r < 0.5) {
            &fine
        } else {
            &rough
        };
        for y in 0..h {
            for x in 0..w {
                let p = glam::Vec2::new((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                texels.push(packed(from.seen_by(direction_around(p), r)));
            }
        }
    }
    [
        Layers {
            size: [wide, high],
            count: 1,
            texels: sharp.light.iter().map(|l| packed(*l)).collect(),
        },
        Layers {
            size: [w, h],
            count: ROUGH.len() as u32 + 1,
            texels,
        },
    ]
}

/// A small picture as a list of lamps.
struct Source(Vec<(Vec3, Vec3, f32)>);

impl Source {
    fn new(a: &Around, w: u32, h: u32) -> Source {
        let a = a.at_size(w, h);
        let mut list = Vec::with_capacity(a.light.len());
        for (i, l) in a.light.iter().enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let p = glam::Vec2::new((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
            // As much of the sphere as its row covers there.
            let z = |y: u32| (y as f32 / h as f32 * PI).cos();
            list.push((direction_around(p), *l, z(y) - z(y + 1)));
        }
        Source(list)
    }

    /// The mean of the light around `d`: as it reflects in a surface seen from there, or as it
    /// falls on one that faces there.
    fn seen_by(&self, d: Vec3, rough: Option<f32>) -> Vec3 {
        let a2 = rough.map(|r| r.powi(4));
        let (mut sum, mut all) = (Vec3::ZERO, 0.0);
        for (to, light, size) in &self.0 {
            let c = d.dot(*to);
            if c <= 0.0 {
                continue;
            }
            // Half way between both directions: its cosine squared is (1 + c) / 2.
            let spread = a2.map_or(1.0, |a2| {
                let q = (1.0 + c) * 0.5 * (a2 - 1.0) + 1.0;
                a2 / (q * q)
            });
            let k = c * spread * size;
            sum += *light * k;
            all += k;
        }
        sum / f32::max(all, 1e-20)
    }
}

/// Three numbers of nine bits that share an exponent.
fn packed(c: Vec3) -> u32 {
    let c = c.clamp(Vec3::ZERO, Vec3::splat(65408.0));
    let most = c.max_element();
    if most < 1e-6 {
        return 0;
    }
    let mut e = (most.log2().floor() as i32).max(-16) + 16;
    let unit = |e: i32| 2f32.powi(e - 24);
    if (most / unit(e)).round() >= 512.0 {
        e += 1;
    }
    let [r, g, b] = (c / unit(e)).round().min(Vec3::splat(511.0)).to_array();
    r as u32 | (g as u32) << 9 | (b as u32) << 18 | (e as u32) << 27
}

fn upload(gpu: &Gpu, l: &Layers, array: bool) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: l.size[0],
        height: l.size[1],
        depth_or_array_layers: l.count,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sky"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgb9e5Ufloat,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&l.texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(l.size[0] * 4),
            rows_per_image: Some(l.size[1]),
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(if array {
            wgpu::TextureViewDimension::D2Array
        } else {
            wgpu::TextureViewDimension::D2
        }),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_survives_being_packed() {
        for c in [
            Vec3::new(0.2, 0.7, 0.01),
            Vec3::ONE,
            Vec3::new(1.999, 0.0, 1.0),
            Vec3::new(900.0, 65000.0, 3.0),
            Vec3::splat(3e-5),
        ] {
            let v = packed(c);
            let unit = 2f32.powi((v >> 27) as i32 - 24);
            let back = Vec3::new(
                (v & 511) as f32,
                (v >> 9 & 511) as f32,
                (v >> 18 & 511) as f32,
            ) * unit;
            assert!((back - c).abs().max_element() <= c.max_element() / 500.0);
        }
        assert_eq!(packed(Vec3::ZERO), 0);
    }

    #[test]
    fn an_even_picture_stays_even() {
        let a = Around {
            width: 8,
            height: 4,
            light: vec![Vec3::splat(0.5); 32],
        };
        let [_, soft] = layers(&a, 64);
        let want = packed(Vec3::splat(0.5));
        assert!(soft.texels.iter().all(|t| *t == want));
    }
}
