// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pictures on the GPU. They are read on a thread of their own, as a large one takes a while.

use crate::gpu::Gpu;
use relieve_scene::{Image, ImageId, Pixels};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// A picture for its colours, or for the numbers in it.
pub(crate) type Key = (ImageId, bool);

struct Kept {
    bytes: Arc<Vec<u8>>,
    view: Option<wgpu::TextureView>,
}

type Ready = (Key, Arc<Vec<u8>>, Option<Vec<Pixels>>);

pub(crate) struct Pictures {
    kept: HashMap<Key, Kept>,
    pub white: wgpu::TextureView,
    send: Sender<Ready>,
    ready: Receiver<Ready>,
    waiting: usize,
}

impl Pictures {
    pub fn new(gpu: &Gpu) -> Pictures {
        let (send, ready) = channel();
        let one = Pixels {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        Pictures {
            kept: HashMap::new(),
            white: upload(gpu, &[one], false),
            send,
            ready,
            waiting: 0,
        }
    }

    /// Whether some are still being read.
    pub fn busy(&self) -> bool {
        self.waiting > 0
    }

    /// Takes in what has been read. Returns whether there was something.
    pub fn arrive(&mut self, gpu: &Gpu) -> bool {
        let mut any = false;
        while let Ok((key, bytes, levels)) = self.ready.try_recv() {
            self.waiting = self.waiting.saturating_sub(1);
            any = true;
            if let Some(k) = self.kept.get_mut(&key) {
                if Arc::ptr_eq(&k.bytes, &bytes) {
                    k.view = levels.map(|l| upload(gpu, &l, key.1));
                }
            }
        }
        any
    }

    /// The picture if it is there. If not, it starts being read.
    pub fn get(&mut self, gpu: &Gpu, image: &Image, color: bool) -> Option<&wgpu::TextureView> {
        let key = (image.id, color);
        let fresh = self
            .kept
            .get(&key)
            .is_some_and(|k| Arc::ptr_eq(&k.bytes, &image.bytes));
        if !fresh {
            let kept = Kept {
                bytes: image.bytes.clone(),
                view: None,
            };
            self.kept.insert(key, kept);
            let (send, image) = (self.send.clone(), image.clone());
            let most = gpu.device.limits().max_texture_dimension_2d.min(4096);
            let work = move || {
                // One that cannot be read is left white; the scene was checked when it came in.
                let levels = image.decode().ok().map(|p| levels(p, most, color));
                let _ = send.send((key, image.bytes, levels));
            };
            if std::thread::Builder::new().spawn(work).is_ok() {
                self.waiting += 1;
            }
        }
        self.kept.get(&key).and_then(|k| k.view.as_ref())
    }

    pub fn keep(&mut self, there: impl Fn(ImageId) -> bool) {
        self.kept.retain(|k, _| there(k.0));
    }
}

/// The picture at half the size again and again, starting from one that is no larger than `most`.
fn levels(first: Pixels, most: u32, color: bool) -> Vec<Pixels> {
    // Colours are averaged as light.
    let to: Vec<f32> = (0..256)
        .map(|i| {
            let v = i as f32 / 255.0;
            match color {
                true if v <= 0.04045 => v / 12.92,
                true => ((v + 0.055) / 1.055).powf(2.4),
                false => v,
            }
        })
        .collect();
    let back: Vec<u8> = (0..=4095)
        .map(|i| {
            let v = i as f32 / 4095.0;
            let s = match color {
                true if v <= 0.003_130_8 => v * 12.92,
                true => 1.055 * v.powf(1.0 / 2.4) - 0.055,
                false => v,
            };
            (s * 255.0 + 0.5) as u8
        })
        .collect();
    let half = |p: &Pixels| {
        let (w, h) = ((p.width / 2).max(1), (p.height / 2).max(1));
        let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h {
            for x in 0..w {
                let (x1, y1) = ((x * 2 + 1).min(p.width - 1), (y * 2 + 1).min(p.height - 1));
                let at = |x: u32, y: u32| (y as usize * p.width as usize + x as usize) * 4;
                let from = [at(x * 2, y * 2), at(x1, y * 2), at(x * 2, y1), at(x1, y1)];
                for c in 0..3 {
                    let sum: f32 = from.iter().map(|i| to[usize::from(p.rgba[i + c])]).sum();
                    rgba.push(back[(sum * 0.25 * 4095.0 + 0.5) as usize]);
                }
                let sum: u32 = from.iter().map(|i| u32::from(p.rgba[i + 3])).sum();
                rgba.push(((sum + 2) / 4) as u8);
            }
        }
        Pixels {
            width: w,
            height: h,
            rgba,
        }
    };
    let mut first = first;
    while first.width.max(first.height) > most {
        first = half(&first);
    }
    let mut out = vec![first];
    while let Some(p) = out.last().filter(|p| p.width.max(p.height) > 1) {
        let next = half(p);
        out.push(next);
    }
    out
}

fn upload(gpu: &Gpu, levels: &[Pixels], color: bool) -> wgpu::TextureView {
    let size = |p: &Pixels| wgpu::Extent3d {
        width: p.width,
        height: p.height,
        depth_or_array_layers: 1,
    };
    let none = wgpu::Extent3d::default();
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("picture"),
        size: levels.first().map_or(none, size),
        mip_level_count: levels.len().max(1) as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if color {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (i, p) in levels.iter().enumerate() {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: i as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &p.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(p.width * 4),
                rows_per_image: None,
            },
            size(p),
        );
    }
    texture.create_view(&Default::default())
}
