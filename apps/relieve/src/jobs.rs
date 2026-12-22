// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rendering on another thread, so that the window never waits.

use relieve_render::{trace, Film, Stage, View};
use relieve_scene::Scene;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How far a picture is.
#[derive(Default)]
struct Shared {
    /// The last picture, until someone takes it.
    fresh: Option<egui::ColorImage>,
    film: Option<Arc<Film>>,
    passes: u32,
    warnings: Vec<String>,
    done: bool,
}

/// A picture being made.
pub struct Tracing {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    pub samples: u32,
    began: Instant,
}

/// What a picture is made of.
pub struct Order {
    pub scene: Scene,
    pub view: View,
    pub samples: u32,
    /// Keeps the light itself, to save it later.
    pub keep: bool,
}

fn lock(m: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tracing {
    pub fn start(ctx: &egui::Context, order: Order) -> Tracing {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let job = Tracing {
            shared: shared.clone(),
            stop: stop.clone(),
            samples: order.samples,
            began: Instant::now(),
        };
        let ctx = ctx.clone();
        let end = shared.clone();
        let work = move || {
            let run = std::panic::AssertUnwindSafe(|| work(&ctx, &order, &shared, &stop));
            let broke = std::panic::catch_unwind(run).is_err();
            let mut s = lock(&end);
            s.done = true;
            if broke {
                s.warnings.push("The render broke inside".into());
            }
            drop(s);
            ctx.request_repaint();
        };
        if std::thread::Builder::new()
            .name("render".into())
            .spawn(work)
            .is_err()
        {
            lock(&job.shared).done = true;
        }
        job
    }

    /// The newest picture, if there is one that was not taken yet.
    pub fn take(&self) -> Option<egui::ColorImage> {
        lock(&self.shared).fresh.take()
    }

    pub fn passes(&self) -> u32 {
        lock(&self.shared).passes
    }

    pub fn is_done(&self) -> bool {
        lock(&self.shared).done
    }

    pub fn film(&self) -> Option<Arc<Film>> {
        lock(&self.shared).film.clone()
    }

    pub fn warnings(&self) -> Vec<String> {
        lock(&self.shared).warnings.clone()
    }

    /// How long until it is done, more or less.
    pub fn left(&self) -> Option<Duration> {
        let (n, all) = (self.passes(), self.samples);
        (n > 0 && n < all && !self.is_done()).then(|| {
            self.began
                .elapsed()
                .mul_f64(f64::from(all - n) / f64::from(n))
        })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Tracing {
    fn drop(&mut self) {
        self.stop();
    }
}

fn work(ctx: &egui::Context, o: &Order, shared: &Mutex<Shared>, stop: &AtomicBool) {
    let stage = Stage::new(&o.scene);
    lock(shared).warnings.clone_from(&stage.warnings);
    let clean = o.keep && o.scene.render.clean;
    let mut film = if clean {
        Film::to_clean(o.view.width, o.view.height)
    } else {
        Film::new(o.view.width, o.view.height)
    };
    let mut shown = Instant::now();
    for i in 0..o.samples.max(1) {
        if !trace(&stage, &o.view, &mut film, o.scene.render.bounces, stop) {
            break;
        }
        let last = i + 1 >= o.samples;
        lock(shared).passes = i + 1;
        // The first ones at once, and then as often as the eye can tell.
        if i < 3 || last || shown.elapsed() > Duration::from_millis(250) {
            show(o, &film, shared);
            shown = Instant::now();
            ctx.request_repaint();
        }
    }
    if film.passes > 0 {
        show(o, &film, shared);
        if clean {
            ctx.request_repaint();
            // Whoever stops a render keeps what there is, and wants that clean too.
            if let Some(f) = film.clean(&AtomicBool::new(false)) {
                film = f;
                show(o, &film, shared);
            }
        }
        if o.keep {
            lock(shared).film = Some(Arc::new(film));
        }
    }
}

fn show(o: &Order, film: &Film, shared: &Mutex<Shared>) {
    let size = [film.width as usize, film.height as usize];
    let rgba = film.pixels(&o.scene.render);
    if rgba.len() == size[0] * size[1] * 4 {
        let img = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
        lock(shared).fresh = Some(img);
    }
}
