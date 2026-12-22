// SPDX-License-Identifier: MIT OR Apache-2.0
//! Small pictures of scenes for Home, rendered one after another in the background and kept in a
//! folder, so that each is made once.

use relieve_render::{encode_png, trace, Film, Stage, View};
use relieve_scene::{Camera, CameraKind, Scene, Transform};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::UNIX_EPOCH;

const SIZE: (u32, u32) = (480, 300);
const SAMPLES: u32 = 48;

/// Of what a picture is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    /// A scene that comes with Relieve.
    Sample(&'static str),
    File(PathBuf),
}

type Ready = (Of, Option<egui::ColorImage>);

pub struct Thumbs {
    orders: Sender<Of>,
    ready: Receiver<Ready>,
    have: HashMap<Of, Option<egui::TextureHandle>>,
}

impl Thumbs {
    pub fn new(ctx: &egui::Context, folder: Option<PathBuf>) -> Thumbs {
        let (orders, inbox) = channel::<Of>();
        let (out, ready) = channel::<Ready>();
        let ctx = ctx.clone();
        // Without a thread there are no pictures, and Home shows icons.
        let _ = std::thread::Builder::new()
            .name("thumbnails".into())
            .spawn(move || {
                for of in inbox {
                    let run = std::panic::AssertUnwindSafe(|| picture(&of, folder.as_deref()));
                    let img = std::panic::catch_unwind(run).ok().flatten();
                    if out.send((of, img)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        Thumbs {
            orders,
            ready,
            have: HashMap::new(),
        }
    }

    /// The picture, once it is there. Asking for it the first time orders it.
    pub fn get(&mut self, ctx: &egui::Context, of: &Of) -> Option<&egui::TextureHandle> {
        while let Ok((of, img)) = self.ready.try_recv() {
            let t = img.map(|i| {
                let name = format!("{of:?}");
                ctx.load_texture(name, i, egui::TextureOptions::LINEAR)
            });
            self.have.insert(of, t);
        }
        if !self.have.contains_key(of) {
            self.have.insert(of.clone(), None);
            let _ = self.orders.send(of.clone());
        }
        self.have.get(of)?.as_ref()
    }

    /// The file changed, so its picture is made again.
    pub fn forget(&mut self, path: &Path) {
        self.have.remove(&Of::File(path.to_owned()));
    }
}

/// What tells one picture from another: the file and when it changed.
fn name(of: &Of) -> Option<String> {
    let mut h = DefaultHasher::new();
    env!("CARGO_PKG_VERSION").hash(&mut h);
    of.hash(&mut h);
    if let Of::File(p) = of {
        let m = std::fs::metadata(p).ok()?;
        m.len().hash(&mut h);
        m.modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos()
            .hash(&mut h);
    }
    Some(format!("{:016x}.png", h.finish()))
}

fn picture(of: &Of, folder: Option<&Path>) -> Option<egui::ColorImage> {
    let kept = folder
        .zip(name(of))
        .map(|(f, n)| f.join("thumbnails").join(n));
    if let Some(img) = kept.as_deref().and_then(read) {
        return Some(img);
    }
    let scene = match of {
        Of::Sample(s) => relieve_engine::sample(s)?,
        Of::File(p) => relieve_scene::load(p).ok()?,
    };
    let film = render(&scene)?;
    if let Some(p) = kept {
        if let (Some(dir), Ok(png)) = (p.parent(), encode_png(&film, &scene.render)) {
            let _ = std::fs::create_dir_all(dir);
            // A picture that is not kept is made again next time.
            let _ = relieve_scene::write_atomic(&p, &png);
        }
    }
    let size = [film.width as usize, film.height as usize];
    Some(image(size, &film.pixels(&scene.render)))
}

fn image(size: [usize; 2], rgba: &[u8]) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(size, rgba)
}

fn read(path: &Path) -> Option<egui::ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    let img = relieve_scene::Image {
        id: 0,
        name: String::new(),
        bytes: std::sync::Arc::new(bytes),
    };
    let p = img.decode().ok()?;
    (p.width <= 2048 && p.height <= 2048)
        .then(|| image([p.width as usize, p.height as usize], &p.rgba))
}

fn render(scene: &Scene) -> Option<Film> {
    let (width, height) = SIZE;
    let (place, camera) = match View::of_camera(scene) {
        Ok(v) => (v.place, v.camera),
        // Without a camera, from a corner.
        Err(_) => {
            let (lo, hi) = scene.bounds()?;
            let mid = (lo + hi) * 0.5;
            let r = (hi - lo).length().max(0.01);
            let from = mid + glam::Vec3::new(1.2, -1.6, 1.0) * r;
            let c = Camera {
                kind: CameraKind::Perspective { focal: 50.0 },
                ..Camera::default()
            };
            (Transform::looking(from, mid).matrix(), c)
        }
    };
    let view = View {
        width,
        height,
        place,
        camera,
    };
    let stage = Stage::new(scene);
    let mut film = Film::new(width, height);
    let never = AtomicBool::new(false);
    for _ in 0..SAMPLES {
        trace(
            &stage,
            &view,
            &mut film,
            scene.render.bounces.min(4),
            &never,
        );
    }
    Some(film)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_kept() {
        let dir = std::env::temp_dir().join(format!("relieve-thumbs-{}", std::process::id()));
        let of = Of::Sample("study");
        let a = picture(&of, Some(&dir)).unwrap();
        let files = std::fs::read_dir(dir.join("thumbnails")).unwrap().count();
        assert_eq!(files, 1);
        assert_eq!(picture(&of, Some(&dir)).unwrap(), a);
        assert!(picture(&Of::File(dir.join("none")), Some(&dir)).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
