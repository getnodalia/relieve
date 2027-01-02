// SPDX-License-Identifier: MIT OR Apache-2.0
//! Asks for a file with the system's own dialog, without freezing the window.

use crate::i18n::tr;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

/// What a file is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Open,
    Save,
    Import,
    Export,
    /// A picture for this slot of the material.
    Picture(&'static str),
    /// A picture for this node of this material.
    Node(u32, u32),
    /// A picture to light the scene with.
    Sky,
    /// Where the render goes.
    Render,
    /// The folder of an Orbe project to send the model to.
    OrbeProject,
}

/// Answers with a file, or with nothing if the person thought better of it.
pub fn ask(
    ctx: &egui::Context,
    what: Ask,
    name: String,
    near: Option<PathBuf>,
) -> Receiver<Option<PathBuf>> {
    let (tell, answer) = channel();
    let mut d = rfd::FileDialog::new();
    let models = ["glb", "gltf", "obj", "stl", "ply"];
    let mut scene = vec![relieve_scene::EXTENSION];
    if matches!(what, Ask::Open) {
        scene.extend(relieve_scene::OLDER_EXTENSIONS);
    }
    d = match what {
        Ask::Open => d
            .add_filter(tr("Scenes and models"), &[&scene[..], &models[..]].concat())
            .add_filter(tr("Relieve scenes"), &scene),
        Ask::Save => d.add_filter(tr("Relieve scenes"), &scene),
        Ask::Import => d.add_filter(tr("Models"), &models),
        Ask::Export => models
            .iter()
            .fold(d, |d, m| d.add_filter(m.to_uppercase(), &[*m])),
        Ask::Picture(_) | Ask::Node(..) => d.add_filter(tr("Pictures"), &["png", "jpg", "jpeg"]),
        Ask::Sky => d.add_filter(tr("Pictures"), &["hdr", "exr", "png", "jpg", "jpeg"]),
        Ask::Render => d
            .add_filter("PNG", &["png"])
            .add_filter("OpenEXR", &["exr"]),
        Ask::OrbeProject => d.set_title(tr("Folder of an Orbe project")),
    };
    if let Some(dir) = near.filter(|p| p.is_dir()) {
        d = d.set_directory(dir);
    }
    let saves = matches!(what, Ask::Save | Ask::Export | Ask::Render);
    if saves {
        d = d.set_file_name(name);
    }
    let folder = what == Ask::OrbeProject;
    let show = move || match (saves, folder) {
        (true, _) => d.save_file(),
        (_, true) => d.pick_folder(),
        _ => d.pick_file(),
    };
    // Apple's dialogs only work on the main thread.
    if cfg!(target_os = "macos") {
        let _ = tell.send(show());
        return answer;
    }
    let ctx = ctx.clone();
    let work = move || {
        let _ = tell.send(show());
        ctx.request_repaint();
    };
    // Without a thread the sender is dropped, which reads as no answer.
    let _ = std::thread::Builder::new()
        .name("file dialog".into())
        .spawn(work);
    answer
}
