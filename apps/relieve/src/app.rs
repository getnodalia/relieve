// SPDX-License-Identifier: MIT OR Apache-2.0
//! The window: its state, what goes where, and how keys, menus and buttons become commands.

use crate::baking::Baking;
use crate::brush::Brushes;
use crate::chrome;
use crate::control::Control;
use crate::dialogs::{Dialog, Render};
use crate::gesture::Gesture;
use crate::graph::GraphView;
use crate::i18n::{self, said, tr, trf};
use crate::map::MapView;
use crate::menu;
use crate::outliner::Renaming;
use crate::picker::{self, Ask};
use crate::properties::Tab;
use crate::rescue::Rescue;
use crate::settings::Settings;
use crate::theme;
use crate::thumbs::Thumbs;
use crate::updates::Updates;
use crate::view::{gesture_of, Shade, ViewState};
use crate::widgets as w;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Event, Key, Layout, Margin, Modifiers, Rect,
    RichText, Sense, Ui, UiBuilder,
};
use nodalia_theme::creator::{self as cr, layout::GAP, Look};
use nodalia_theme::engineering::preferences;
use nodalia_theme::for_egui::color;
use relieve_engine::{is_orbe_project, send_to_orbe, write_out, Baked, Mode, Session};
use relieve_io::ExportOptions;
use relieve_mesh::SelectMode;
use relieve_scene::{ObjectId, ObjectKind};
use relieve_viewport::Side;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const BAR: f32 = 44.0;
const MENUS: f32 = 26.0;
const RAIL: f32 = 48.0;
const FOOT: f32 = 26.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Move,
    Rotate,
    Scale,
    Measure,
}

const TOOLS: [(Tool, &str, &str); 5] = [
    (Tool::Select, "Select", "select"),
    (Tool::Move, "Move", "pan"),
    (Tool::Rotate, "Rotate", "rotate"),
    (Tool::Scale, "Scale", "scale"),
    (Tool::Measure, "Measure", "ruler"),
];

/// How the window is arranged for a kind of work.
const WORK: [&str; 5] = [
    "Modelling",
    "Sculpting",
    "Textures",
    "Materials",
    "Rendering",
];
/// The one with the brushes.
const CLAY: usize = 1;
/// The one with the texture map open.
const MAPS: usize = 2;
/// The one with the nodes open.
pub const LOOKS: usize = 3;

/// What goes on once the scene that is open can go.
#[derive(Clone, Debug, PartialEq)]
pub enum After {
    New(&'static str),
    Open(PathBuf),
    Quit,
}

struct Toast {
    text: String,
    bad: bool,
    since: Instant,
}

type Opened = Result<Session, String>;

/// What came of work on another thread.
enum Worked {
    /// What the file could not keep.
    Exported(Result<Vec<String>, String>),
    Baked(Result<Box<Baked>, String>),
    /// What an Orbe project did not get in full.
    Sent(Result<Vec<String>, String>),
}

pub struct App {
    ctx: egui::Context,
    pub session: Session,
    pub ev: relieve_scene::Evaluator,
    pub view: ViewState,
    pub map: MapView,
    pub graph: GraphView,
    pub brush: Brushes,
    pub settings: Settings,
    pub folder: Option<PathBuf>,
    pub tool: Tool,
    pub gesture: Option<Gesture>,
    /// What the panel said of the selection's size.
    pub said: Option<crate::ruler::Said>,
    /// Along the object's own axes.
    pub own_axes: bool,
    /// Proportional editing, and how far it reaches.
    pub near_on: bool,
    pub near: f32,
    pub adjust_open: bool,
    pub tab: Tab,
    pub find: String,
    pub folded: HashSet<ObjectId>,
    pub renaming: Option<Renaming>,
    pub thumbs: Thumbs,
    pub at_home: bool,
    pub home_start: nodalia_theme::creator_start::State,
    /// Whether there is a scene to go back to from Home.
    pub opened: bool,
    pub dialog: Option<Dialog>,
    pub render: Option<Render>,
    pub pages: preferences::State,
    pub after: Option<After>,
    pub control: Option<Control>,
    /// What the file manager and other launches ask for.
    opener: Option<nodalia_open::Opener>,
    updates: Updates,
    work: usize,
    /// How much of the middle the texture map takes.
    split: f32,
    /// How much of the middle the view takes above the nodes.
    level: f32,
    asking: Option<(Ask, Receiver<Option<PathBuf>>)>,
    loading: Option<(PathBuf, Receiver<Opened>)>,
    /// Work on another thread, and what to say meanwhile.
    working: Option<(String, Receiver<Worked>)>,
    /// What the window for making pictures asks for, and is making.
    pub baking: Baking,
    /// A value that is being dragged, to keep once it is let go.
    pending: Option<(&'static str, Value)>,
    toasts: Vec<Toast>,
    leaving: bool,
    rescue: Rescue,
    side: f32,
    tree: f32,
    tab_pressed: bool,
    titled: String,
    #[cfg(target_os = "linux")]
    global: Option<nodalia_global_menu::GlobalMenu>,
}

/// What a start needs besides the settings.
#[derive(Default)]
pub struct Start {
    pub render: Option<eframe::egui_wgpu::RenderState>,
    pub open: Option<PathBuf>,
    pub opener: Option<nodalia_open::Opener>,
    pub control: Option<Control>,
}

/// Puts the person's settings to work.
pub fn dress(ctx: &egui::Context, s: &Settings) {
    i18n::choose(&s.language);
    theme::apply(ctx, s.theme.egui(), s.still);
    ctx.set_zoom_factor(s.zoom);
}

/// The app icon, made at the size it is shown so its small drawing stays sharp.
pub fn draw_logo(p: &egui::Painter, r: Rect) {
    use nodalia_app_icon::{apps::RELIEVE, texture, Style};
    if let Some(t) = texture(p.ctx(), &RELIEVE, Style::Face, r.width()) {
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(t.id(), r, full, Color32::WHITE);
    }
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        settings: Settings,
        folder: Option<PathBuf>,
        start: Start,
    ) -> App {
        dress(ctx, &settings);
        if let Some(o) = &start.opener {
            let ctx = ctx.clone();
            o.set_wake(move || ctx.request_repaint());
        }
        let look = settings.updates && start.control.is_none();
        let mut app = App {
            ctx: ctx.clone(),
            session: Session::default(),
            ev: Default::default(),
            view: ViewState::new(start.render),
            tool: Tool::Move,
            gesture: None,
            said: None,
            own_axes: false,
            near_on: false,
            near: 0.5,
            adjust_open: false,
            tab: Tab::Object,
            find: String::new(),
            folded: HashSet::new(),
            renaming: None,
            thumbs: Thumbs::new(ctx, folder.clone()),
            at_home: settings.home && start.open.is_none(),
            home_start: Default::default(),
            opened: !settings.home,
            dialog: None,
            render: None,
            pages: Default::default(),
            after: None,
            control: start.control,
            opener: start.opener,
            updates: Updates::new(ctx, look),
            map: MapView::default(),
            graph: GraphView::default(),
            brush: Brushes::default(),
            split: 0.5,
            level: 0.45,
            work: 0,
            asking: None,
            loading: None,
            working: None,
            baking: Baking::default(),
            pending: None,
            toasts: Vec::new(),
            leaving: false,
            rescue: Rescue::new(folder.as_deref()),
            side: 292.0,
            tree: 300.0,
            tab_pressed: false,
            titled: String::new(),
            #[cfg(target_os = "linux")]
            global: crate::linux_menu::install(ctx),
            settings,
            folder,
        };
        // On first launch the two sample scenes give the tray something to show.
        app.home_start.shelf = usize::from(app.settings.recent.is_empty());
        app.view.eye.focal = app.settings.focal;
        app.session.names = Some(tr);
        let unit = app.settings.units.sign();
        app.run("file.new", &json!({ "unit": unit }));
        app.view_whole();
        match start.open {
            Some(p) => app.go(ctx, After::Open(p)),
            // A program that drives the window finds it as it always is.
            None if app.control.is_none() => {
                app.dialog = app.rescue.found().map(Dialog::Recover);
            }
            None => {}
        }
        app
    }

    /// The name of the document.
    pub fn title(&self) -> String {
        self.session
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(|| tr("Untitled"), |n| n.to_string_lossy().into_owned())
    }

    // ---- Doing things ----

    pub fn fail(&mut self, text: &str) {
        self.tell(said(text), true);
    }

    fn tell(&mut self, text: String, bad: bool) {
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast {
            text,
            bad,
            since: Instant::now(),
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        self.ctx.request_repaint();
    }

    /// Runs a command, and tells the person what went wrong if it did.
    pub fn run(&mut self, id: &str, params: &Value) {
        let _ = self.done(id, params);
    }

    /// The same, with what it gives back if it could be done.
    pub fn done(&mut self, id: &str, params: &Value) -> Option<Value> {
        self.settle();
        self.finish(false);
        match self.session.execute(id, params) {
            Ok(v) => {
                for t in std::mem::take(&mut self.session.warnings).iter().take(3) {
                    self.fail(t);
                }
                Some(v)
            }
            Err(e) => {
                self.fail(&e.0);
                None
            }
        }
    }

    /// Tries a value that may still be changing.
    pub fn change(&mut self, id: &'static str, params: Value) {
        self.finish(false);
        if self.pending.as_ref().is_some_and(|p| p.0 != id) {
            self.settle();
        }
        match self.session.preview(id, &params) {
            Ok(_) => self.pending = Some((id, params)),
            Err(e) => {
                self.session.cancel();
                self.pending = None;
                self.fail(&e.0);
            }
        }
    }

    /// Keeps the value that was being changed.
    fn settle(&mut self) {
        if let Some((id, params)) = self.pending.take() {
            if let Err(e) = self.session.commit(id, &params) {
                self.session.cancel();
                self.fail(&e.0);
            }
        }
    }

    /// Where the pointer is.
    pub fn pointer(&self) -> Option<egui::Pos2> {
        self.ctx.input(|i| i.pointer.latest_pos())
    }

    pub fn can(&self, id: &str) -> bool {
        if menu::OWN.iter().any(|o| o.0 == id) {
            return !self.at_home || id.starts_with("ui.");
        }
        self.session
            .can(menu::SAID.iter().find(|s| s.0 == id).map_or(id, |s| s.1))
            .is_ok()
    }

    /// Does what a key, a menu or a button asks for, asking the person for what is missing.
    pub fn start(&mut self, id: &'static str) {
        self.settle();
        if self.map_takes(id) || self.graph_takes(id) {
            return;
        }
        // Its parts are not for the brushes.
        if id == "mode.toggle" && self.brush.open {
            self.arrange(0);
        }
        let ctx = self.ctx.clone();
        if let Some(kind) = gesture_of(id) {
            let r = self.view.rect;
            let from = ctx
                .input(|i| i.pointer.latest_pos())
                .map(|p| glam::Vec2::new(p.x - r.left(), p.y - r.top()));
            return self.begin(id, kind, from, false);
        }
        self.finish(false);
        if menu::SHAPES.iter().any(|s| s.0 == id) {
            return self.run("object.add", &json!({ "kind": id }));
        }
        if menu::LIGHTS.iter().any(|s| s.0 == id) {
            return self.run("light.add", &json!({ "kind": id }));
        }
        if id.starts_with("view.") {
            return self.start_view(id);
        }
        match id {
            "file.new" => self.guard(After::New(self.fresh())),
            "file.open" => self.ask(&ctx, Ask::Open),
            "file.save" if self.session.path.is_some() => self.save(None),
            "file.save" | "ui.saveAs" => self.ask(&ctx, Ask::Save),
            "file.import" => self.ask(&ctx, Ask::Import),
            "file.export" => self.ask(&ctx, Ask::Export),
            "file.sendToOrbe" => match self.settings.orbe.clone() {
                Some(p) if is_orbe_project(&p) => self.send_to_orbe(p),
                _ => self.ask(&ctx, Ask::OrbeProject),
            },
            "ui.sendToOrbeElsewhere" => self.ask(&ctx, Ask::OrbeProject),
            id if id.starts_with("object.bake") => self.ask_baking(id),
            "render.image" => self.render_picture(&ctx),
            "ui.home" => self.at_home = true,
            "ui.preferences" => self.dialog = Some(Dialog::Preferences),
            "ui.shortcuts" => self.dialog = Some(Dialog::Shortcuts),
            "ui.updates" => self.updates.check(&ctx),
            "ui.about" => self.dialog = Some(Dialog::About),
            "ui.unite" => self.run("object.boolean", &json!({ "operation": "union" })),
            "ui.subtract" => self.run("object.boolean", &json!({ "operation": "difference" })),
            "ui.intersect" => self.run("object.boolean", &json!({ "operation": "intersection" })),
            "ui.clearSeam" => self.run("uv.markSeam", &json!({ "clear": true })),
            "ui.clearPin" => self.run("uv.pin", &json!({ "clear": true })),
            "ui.shadeFlat" => self.run("object.shade", &json!({ "smooth": false })),
            id => self.run(id, &Value::Null),
        }
    }

    fn start_view(&mut self, id: &str) {
        let look = |s| Some(s);
        let side = match id {
            "view.top" => look(Side::Top),
            "view.bottom" => look(Side::Bottom),
            "view.front" => look(Side::Front),
            "view.back" => look(Side::Back),
            "view.right" => look(Side::Right),
            "view.left" => look(Side::Left),
            _ => None,
        };
        if let Some(s) = side {
            return self.look_from(s);
        }
        let v = &mut self.view;
        match id {
            "view.frame" => self.frame(true),
            "view.all" => self.frame(false),
            "view.camera" if self.session.scene().camera.is_none() => {
                self.fail("there is no camera");
            }
            "view.camera" => v.by_camera = !v.by_camera,
            "view.flat" => {
                v.by_camera = false;
                v.eye.flat = !v.eye.flat;
            }
            "view.wire" => {
                v.shade = if v.shade == Shade::Wire {
                    Shade::Solid
                } else {
                    Shade::Wire
                }
            }
            "view.solid" => v.shade = Shade::Solid,
            "view.material" => v.shade = Shade::Material,
            "view.rendered" => {
                v.shade = if v.shade == Shade::Rendered {
                    Shade::Solid
                } else {
                    Shade::Rendered
                };
            }
            "view.through" => v.through = !v.through,
            "view.grid" => {
                self.settings.grid = !self.settings.grid;
                self.save_settings();
            }
            "view.toCamera" => self.camera_here(),
            _ => {}
        }
    }

    /// Goes on if nothing would be lost, or asks first.
    pub fn guard(&mut self, then: After) {
        self.settle();
        self.finish(false);
        if self.session.is_unsaved() {
            self.dialog = Some(Dialog::Unsaved(then));
        } else {
            let ctx = self.ctx.clone();
            self.go(&ctx, then);
        }
    }

    /// Leaves what is open and goes on.
    pub fn go(&mut self, ctx: &egui::Context, then: After) {
        match then {
            After::New(start) => {
                self.run(
                    "file.new",
                    &json!({ "start": start, "unit": self.settings.units.sign(), "discard": true }),
                );
                self.show_document();
            }
            After::Open(path) => {
                let (tell, answer) = channel();
                let (ctx, from) = (ctx.clone(), path.clone());
                let unit = self.settings.units.sign();
                let read = move || {
                    let mut s = Session::default();
                    let p =
                        json!({ "path": from.to_string_lossy(), "unit": unit, "discard": true });
                    let done = s.execute("file.open", &p).map(|_| s).map_err(|e| e.0);
                    let _ = tell.send(done);
                    ctx.request_repaint();
                };
                // Without a thread the sender is dropped, and that is told as a failure.
                let _ = std::thread::Builder::new().name("open".into()).spawn(read);
                self.loading = Some((path, answer));
            }
            After::Quit => {
                self.leaving = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// How many metres a number in this file is. Files that do not say are taken to be in the unit
    /// of the scene.
    fn file_scale(&self, path: &Path) -> f64 {
        let ending = path.extension().map(|e| e.to_ascii_lowercase());
        match ending.as_ref().and_then(|e| e.to_str()) {
            Some("obj" | "stl" | "ply") => self.session.scene().units.metres(),
            _ => 1.0,
        }
    }

    /// What a new scene starts with.
    pub fn fresh(&self) -> &'static str {
        if self.settings.start_empty {
            "empty"
        } else {
            "cube"
        }
    }

    pub fn show_document(&mut self) {
        self.at_home = false;
        self.opened = true;
        self.gesture = None;
        self.view.ruler = Default::default();
        self.renaming = None;
        self.folded.clear();
        self.view.by_camera = false;
        self.view.eye = Default::default();
        self.view.eye.focal = self.settings.focal;
        self.view_whole();
    }

    /// Looks from where the camera of the scene does, or at everything if it has none.
    fn view_whole(&mut self) {
        self.view.by_camera = true;
        if self.view_camera().is_some() {
            self.step_out();
        } else {
            self.view.by_camera = false;
            self.frame(false);
        }
    }

    /// Takes up a safety copy.
    pub fn recover(&mut self, path: &Path) {
        match relieve_scene::load(path) {
            Ok(scene) => {
                self.session = Session::recovered(scene);
                self.session.names = Some(tr);
                self.show_document();
                // Kept until it is saved, or until there is a newer one.
                self.rescue.adopt(path);
            }
            Err(e) => self.fail(&e.to_string()),
        }
    }

    pub fn forget_copy(&mut self, path: &Path) {
        self.rescue.drop_copy(path);
    }

    fn save(&mut self, path: Option<&Path>) {
        let p = match path {
            Some(p) => json!({ "path": p.to_string_lossy() }),
            None => Value::Null,
        };
        match self.session.execute("file.save", &p) {
            Ok(_) => {
                self.rescue.saved();
                if let Some(p) = self.session.path.clone() {
                    self.thumbs.forget(&p);
                    self.settings.remember(&p);
                    self.home_start.shelf = 0;
                    self.save_settings();
                }
                self.tell(tr("Saved"), false);
                if let Some(then) = self.after.take() {
                    let ctx = self.ctx.clone();
                    self.go(&ctx, then);
                }
            }
            Err(e) => {
                self.after = None;
                self.fail(&e.0);
            }
        }
    }

    pub fn ask(&mut self, ctx: &egui::Context, what: Ask) {
        if self.asking.is_some() {
            return;
        }
        let end = match what {
            Ask::Export => "glb",
            Ask::Render => "png",
            _ => relieve_scene::EXTENSION,
        };
        let near = self
            .session
            .path
            .as_ref()
            .or(self.settings.recent.first())
            .and_then(|p| p.parent())
            .map(Path::to_owned);
        let name = format!("{}.{end}", self.title());
        self.asking = Some((what, picker::ask(ctx, what, name, near)));
    }

    /// What came back from file dialogs and from the thread that opens files.
    fn arrivals(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        if let Some((what, rx)) = &self.asking {
            let what = *what;
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Some(path)) => {
                    self.asking = None;
                    self.picked(what, path);
                }
                _ => {
                    self.asking = None;
                    self.after = None;
                }
            }
        }
        if let Some((_, rx)) = &self.working {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                got => {
                    self.working = None;
                    self.worked(got.ok());
                }
            }
        }
        if let Some((path, rx)) = &self.loading {
            let got = match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(r) => r,
                Err(TryRecvError::Disconnected) => Err("the file could not be read".into()),
            };
            let path = path.clone();
            self.loading = None;
            match got {
                Ok(s) => {
                    self.session = s;
                    self.session.names = Some(tr);
                    self.show_document();
                    self.settings.remember(&path);
                    self.home_start.shelf = 0;
                    self.save_settings();
                    for t in std::mem::take(&mut self.session.warnings).iter().take(3) {
                        self.fail(t);
                    }
                }
                Err(e) => self.fail(&e),
            }
            ctx.request_repaint();
        }
    }

    /// Does something that takes a while on another thread, one thing at a time.
    fn work(&mut self, says: String, how: impl FnOnce() -> Worked + Send + 'static) {
        if self.working.is_some() {
            return self.tell(tr("Something else is still being done"), true);
        }
        self.settle();
        let (tell, answer) = channel();
        let ctx = self.ctx.clone();
        // If it breaks or gets no thread the sender is dropped, and that is told as a failure.
        let run = move || {
            let _ = tell.send(how());
            ctx.request_repaint();
        };
        let _ = std::thread::Builder::new().name("work".into()).spawn(run);
        self.working = Some((says, answer));
    }

    /// Makes pictures with one of the commands for it.
    pub fn bake(&mut self, id: &str, params: &Value) {
        if self.working.is_some() {
            return self.tell(tr("Something else is still being done"), true);
        }
        self.settle();
        let job = match self.session.baking(id, params) {
            Ok(j) => j,
            Err(e) => return self.fail(&e.0),
        };
        self.baking.watch = Some(job.watch.clone());
        let work = move || Worked::Baked(job.run().map(Box::new).map_err(|e| e.0));
        self.work(tr("Making pictures…"), work);
    }

    fn worked(&mut self, what: Option<Worked>) {
        let asked = self.baking.watch.take().is_some();
        if let Some(Worked::Baked(done)) = &what {
            // Who stopped it knows.
            if !asked {
                return;
            }
            if done.is_ok() && self.dialog == Some(Dialog::Bake) {
                self.dialog = None;
            }
        }
        let (warnings, good) = match what {
            Some(Worked::Exported(Ok(w))) => (w, tr("Exported")),
            Some(Worked::Baked(Ok(b))) => match self.session.take_baked(*b) {
                Ok(_) => (
                    std::mem::take(&mut self.session.warnings),
                    tr("The pictures are ready"),
                ),
                Err(e) => return self.fail(&e.0),
            },
            Some(Worked::Sent(Ok(w))) => (w, tr("Sent to Orbe")),
            Some(Worked::Exported(Err(e)) | Worked::Sent(Err(e)) | Worked::Baked(Err(e))) => {
                return self.fail(&e)
            }
            None => return self.fail("this could not be done; the scene is as it was"),
        };
        self.tell(good, false);
        for t in warnings.iter().take(2) {
            self.fail(t);
        }
    }

    fn picked(&mut self, what: Ask, path: PathBuf) {
        let text = path.to_string_lossy().into_owned();
        // Some dialogs do not add the ending.
        let ended = |end: &str| {
            if path.extension().is_some() {
                path.clone()
            } else {
                path.with_extension(end)
            }
        };
        match what {
            Ask::Open => self.guard(After::Open(path)),
            Ask::Save => self.save(Some(&ended(relieve_scene::EXTENSION))),
            Ask::Import => {
                self.run(
                    "file.import",
                    &json!({ "path": text, "scale": self.file_scale(&path) }),
                );
                self.at_home = false;
                self.opened = true;
            }
            Ask::Export => {
                let p = ended("glb");
                let options = ExportOptions {
                    scale: self.file_scale(&p) as f32,
                    ..ExportOptions::default()
                };
                let scene = self.session.scene().clone();
                let work = move || {
                    let done = write_out(&scene, &p, &options, 1024);
                    Worked::Exported(done.map(|d| d.1).map_err(|e| e.0))
                };
                self.work(tr("Exporting…"), work);
            }
            Ask::OrbeProject => self.send_to_orbe(path),
            Ask::Picture(slot) => {
                self.run("material.picture", &json!({ "slot": slot, "path": text }));
            }
            Ask::Node(material, node) => {
                let p = json!({ "material": material, "node": node, "path": text });
                self.run("node.picture", &p);
            }
            Ask::Sky => {
                self.run("world.picture", &json!({ "path": text }));
            }
            Ask::Render => match self.save_picture(&ended("png")) {
                Ok(()) => self.tell(tr("Picture saved"), false),
                Err(e) => self.fail(&e),
            },
        }
    }

    /// Writes the model into a project of Orbe, and remembers the project for the next time.
    fn send_to_orbe(&mut self, project: PathBuf) {
        if !is_orbe_project(&project) {
            return self.fail(&tr("That folder is not an Orbe project"));
        }
        if self.settings.orbe.as_ref() != Some(&project) {
            self.settings.orbe = Some(project.clone());
            self.save_settings();
        }
        let scene = self.session.scene().clone();
        let document = self.session.path.clone();
        let name = self.title();
        let work = move || {
            let done = send_to_orbe(
                &scene,
                document.as_deref(),
                &project,
                &name,
                Vec::new(),
                1024,
                false,
            );
            Worked::Sent(done.map(|d| d.warnings).map_err(|e| e.0))
        };
        self.work(tr("Exporting…"), work);
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(self.folder.as_deref()) {
            self.fail(&e);
        }
    }

    /// Takes new settings and puts them to work.
    pub fn adopt(&mut self, ctx: &egui::Context, new: Settings) {
        let old = std::mem::replace(&mut self.settings, new);
        let s = &self.settings;
        if (old.theme, &old.language, old.zoom, old.still)
            != (s.theme, &s.language, s.zoom, s.still)
        {
            dress(ctx, s);
            #[cfg(target_os = "linux")]
            if let Some(g) = &self.global {
                g.update(&crate::linux_menu::menus());
            }
        }
        if old.banner != s.banner {
            if let Some(Err(e)) = self
                .folder
                .as_deref()
                .map(|f| nodalia_splash::preference::set_enabled(f, s.banner))
            {
                self.fail(&e.to_string());
            }
        }
        self.view.eye.focal = self.settings.focal;
        self.save_settings();
    }

    /// How the window is, for programs.
    pub fn state(&self) -> Value {
        json!({
            "home": self.at_home,
            "title": self.title(),
            "unsaved": self.session.is_unsaved(),
            "view": self.view_state(),
            "gesture": self.gesture.as_ref().map(|g| g.id),
            "dialog": self.dialog.as_ref().map(|d| format!("{d:?}")),
            "render": self.render.as_ref().map(|r| json!({
                "samples": r.job.passes(), "of": r.job.samples, "done": r.job.is_done(),
            })),
            "messages": self.toasts.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
        })
    }

    /// Lets programs put the window as they need it.
    pub fn set(&mut self, ctx: &egui::Context, p: &Value) -> Result<Value, String> {
        let Some(all) = p.as_object() else {
            return Err("“params” is an object".into());
        };
        let mut s = self.settings.clone();
        for (k, v) in all {
            let text = v.as_str().unwrap_or("");
            let number = || {
                v.as_f64()
                    .map(|n| n as f32)
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| format!("“{k}” is a number"))
            };
            match k.as_str() {
                "theme" => {
                    s.theme = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
                }
                "language" => s.language = text.to_owned(),
                "home" => self.at_home = v.as_bool().unwrap_or(false),
                "adjust" => self.adjust_open = v.as_bool().unwrap_or(false),
                "dialog" => {
                    self.dialog = match text {
                        "" => None,
                        "preferences" => Some(Dialog::Preferences),
                        "shortcuts" => Some(Dialog::Shortcuts),
                        "about" => Some(Dialog::About),
                        "bake" => Some(Dialog::Bake),
                        _ => {
                            return Err(
                                "“dialog” is preferences, shortcuts, about, bake or empty".into()
                            )
                        }
                    }
                }
                "page" => self.pages.page = text.to_owned(),
                "workspace" => {
                    let i = v.as_u64().unwrap_or(0) as usize;
                    self.arrange(i.min(WORK.len() - 1));
                }
                "tab" => {
                    let i = v.as_u64().unwrap_or(0) as usize;
                    if let Some(t) = crate::properties::TABS.get(i) {
                        self.tab = t.0;
                    }
                }
                "brush" => self.brush.on = (number()? as usize).min(7),
                "brushSize" => {
                    self.brush.size = number()?;
                    self.brush.resize(1.0);
                }
                "yaw" => self.view.eye.yaw = number()?.to_radians(),
                "pitch" => self.view.eye.pitch = number()?.to_radians().clamp(-1.57, 1.57),
                "distance" => self.view.eye.distance = number()?.clamp(1e-3, 1e5),
                "target" => {
                    self.view.eye.target =
                        serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
                }
                "width" | "height" => {}
                _ => return Err(format!("there is nothing called “{k}” to set")),
            }
        }
        if let (Some(a), Some(b)) = (p["width"].as_f64(), p["height"].as_f64()) {
            let size = vec2(a.clamp(400.0, 4000.0) as f32, b.clamp(300.0, 3000.0) as f32);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        }
        if s != self.settings {
            self.adopt(ctx, s);
        }
        Ok(Value::Null)
    }

    pub fn arrange(&mut self, work: usize) {
        self.work = work;
        self.map_end(false);
        self.map.open = false;
        self.graph.open = false;
        self.brush_end(false);
        self.brush.open = false;
        let camera = self.session.scene().camera.is_some();
        match work {
            0 => {
                self.view.shade = Shade::Solid;
                self.view.by_camera = false;
                self.tab = Tab::Object;
            }
            CLAY => {
                self.finish(false);
                if matches!(self.session.mode(), Mode::Edit(_)) {
                    self.run("mode.toggle", &Value::Null);
                }
                self.view.shade = Shade::Solid;
                self.view.by_camera = false;
                self.brush.open = true;
            }
            MAPS => {
                self.view.shade = Shade::Material;
                self.view.by_camera = false;
                self.map_enter();
            }
            LOOKS => {
                self.view.shade = Shade::Material;
                self.view.by_camera = false;
                self.graph.open = true;
                self.tab = Tab::Material;
            }
            _ => {
                self.view.shade = Shade::Rendered;
                self.view.by_camera = camera;
                self.tab = Tab::Render;
            }
        }
    }

    // ---- Keys ----

    fn keys(&mut self, ctx: &egui::Context) {
        let tab = std::mem::take(&mut self.tab_pressed);
        if self.dialog.is_some() || self.loading.is_some() || egui::Popup::is_any_open(ctx) {
            return;
        }
        if self.gesture.is_some() {
            return self.gesture_keys(ctx);
        }
        if self.map.is_working() {
            return self.map_keys(ctx);
        }
        if self.brush.is_working() {
            return self.brush_keys(ctx);
        }
        let typing = ctx.egui_wants_keyboard_input();
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            let (key, mods) = match e {
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } if !repeat || matches!(key, Key::Z | Key::OpenBracket | Key::CloseBracket) => {
                    (key, modifiers)
                }
                // The system takes these keys for the clipboard.
                Event::Cut => (Key::X, Modifiers::COMMAND),
                _ => continue,
            };
            // A field keeps its own keys, but not those that are for the whole window.
            let whole = mods.command && !matches!(key, Key::A | Key::C | Key::V | Key::X | Key::Z);
            if typing && !whole && !matches!(key, Key::F1 | Key::F12) {
                continue;
            }
            if key == Key::Escape && self.tool == Tool::Measure {
                self.view.ruler.points.clear();
                continue;
            }
            if self.brush.open && matches!(key, Key::OpenBracket | Key::CloseBracket) {
                let more = key == Key::CloseBracket;
                self.brush.resize(if more { 1.15 } else { 1.0 / 1.15 });
                continue;
            }
            if let Some(id) = self.id_for(key, mods) {
                self.start(id);
                if self.gesture.is_some() || self.map.is_working() {
                    return;
                }
            }
        }
        if tab && !typing {
            self.start("mode.toggle");
        }
    }

    /// What some keys do now. Some mean one thing for objects and another inside a mesh.
    fn id_for(&self, key: Key, mods: Modifiers) -> Option<&'static str> {
        let key = match key {
            Key::Delete | Key::Backspace if mods.is_none() => Key::X,
            Key::Equals => Key::Plus,
            k => k,
        };
        let same = |want: Modifiers| {
            let shift = want.shift == mods.shift || key == Key::Plus;
            shift && want.alt == mods.alt && want.command == mods.command
        };
        let found: Vec<_> = menu::keys()
            .filter(|(_, _, k)| k.logical_key == key && same(k.modifiers))
            .map(|k| k.0)
            .filter(|id| !self.at_home || id.starts_with("ui.") || id.starts_with("file."))
            .collect();
        let first = found.first();
        found.iter().find(|id| self.can(id)).or(first).copied()
    }

    // ---- The window ----

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.arrivals(&ctx);
        self.answer(&ctx);
        self.take_outside(&ctx);
        self.keys(&ctx);
        w::show_in(&ctx, self.session.scene().units);
        if ctx.input(|i| i.viewport().close_requested()) && !self.leaving {
            self.settle();
            if self.session.is_unsaved() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::Unsaved(After::Quit));
            }
        }
        let look = theme::look(&ctx);
        let full = ui.max_rect();
        ui.painter()
            .rect_filled(full, CornerRadius::ZERO, color(look.palette.surface_window));
        let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR));
        self.top_bar(ui, &look, bar);
        let mut top = bar.bottom();
        if !self.outside_menu() && !self.at_home {
            let row = Rect::from_min_size(pos2(full.left(), top), vec2(full.width(), MENUS));
            self.menus(ui, &look, row);
            top = row.bottom();
        }
        let body = Rect::from_min_max(pos2(full.left(), top), full.max);
        if self.at_home {
            self.home(ui, &look, body);
        } else {
            self.workspace(ui, &look, body);
        }
        self.dialogs(&ctx, &look);
        let safe = !self.session.is_unsaved();
        self.updates.show(&ctx, safe);
        self.messages(ui, &look, full);
        if self.own_frame() || nodalia_caption::WANTED {
            chrome::resize_edges(ui, full);
        }
        // A value counts once it is let go.
        if self.pending.is_some() && !ctx.input(|i| i.pointer.any_down()) {
            self.settle();
        }
        self.keep_safe(&ctx);
        let title = format!(
            "{}{} — Relieve",
            if self.session.is_unsaved() {
                "• "
            } else {
                ""
            },
            self.title()
        );
        if title != self.titled {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.titled = title;
        }
    }

    fn own_frame(&self) -> bool {
        chrome::NDL_CONTROLS_POSSIBLE && self.settings.own_controls
    }

    /// Whether the desktop shows the menus itself.
    fn outside_menu(&self) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(g) = &self.global {
            return g.shown();
        }
        false
    }

    /// Files dropped on the window and what was chosen in the desktop's menu bar.
    fn take_outside(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "linux")]
        if let Some(g) = &self.global {
            for id in g.take() {
                if let Some(id) = menu::known(&id).filter(|_| self.dialog.is_none()) {
                    self.start(id);
                }
            }
        }
        // A question on screen is answered before another file comes.
        if self.dialog.is_none() && self.loading.is_none() {
            let sent = self.opener.as_ref().map(|o| o.take_files());
            if let Some(p) = sent.and_then(|mut f| f.pop()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.guard(After::Open(p));
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(p) = dropped {
            let is = |of: &str| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(of));
            if is("hdr") || is("exr") {
                self.at_home = false;
                self.picked(Ask::Sky, p);
            } else if relieve_scene::is_own_path(&p) || self.at_home {
                self.guard(After::Open(p));
            } else {
                self.picked(Ask::Import, p);
            }
        }
    }

    fn keep_safe(&mut self, ctx: &egui::Context) {
        if self.settings.autosave == 0 || !self.session.is_unsaved() || self.session.is_previewing()
        {
            return;
        }
        let every = Duration::from_secs(u64::from(self.settings.autosave) * 60);
        if let Some(e) = self.rescue.tick(every, &self.session) {
            self.fail(&e);
        }
        ctx.request_repaint_after(every.min(Duration::from_secs(60)));
    }

    /// The last things done before the window goes.
    pub fn close(&mut self) {
        self.rescue.saved();
    }

    fn top_bar(&mut self, ui: &mut Ui, look: &Look, bar: Rect) {
        let p = look.palette;
        let own = self.own_frame();
        let mode = theme::mode(ui.ctx());
        if chrome::drags_window(own) {
            chrome::drag_area(ui, bar);
        }
        let mut room = bar.shrink2(vec2(GAP, 0.0));
        room.min.x += chrome::leading_inset();
        if nodalia_caption::WANTED {
            room.max.x -= nodalia_caption::WIDTH;
            chrome::caption(ui, bar);
        } else if own {
            chrome::controls(ui, bar, &p, mode);
            match chrome::side() {
                nodalia_theme::titlebar::Side::Left => room.min.x += chrome::CONTROLS_WIDTH + GAP,
                _ => room.max.x -= chrome::CONTROLS_WIDTH + GAP,
            }
        }
        let mut left = ui.new_child(
            UiBuilder::new()
                .max_rect(room)
                .layout(Layout::left_to_right(Align::Center)),
        );
        left.spacing_mut().item_spacing.x = 4.0;
        self.hamburger(&mut left, look);
        if !self.at_home && w::tool(&mut left, look, "home", &tr("Home"), false, 30.0).clicked() {
            self.at_home = true;
        }
        left.add_space(6.0);
        let (r, _) = left.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
        draw_logo(left.painter(), r);
        left.add_space(4.0);
        let name = if self.at_home {
            "Relieve".to_owned()
        } else {
            self.title()
        };
        // The tabs in the middle keep their place.
        let most = (bar.center().x - left.cursor().left() - 230.0).max(60.0);
        left.scope(|ui| {
            ui.set_max_width(most);
            ui.add(egui::Label::new(RichText::new(name).font(theme::strong(13.5))).truncate());
        });
        if self.at_home {
            if self.opened {
                left.add_space(8.0);
                if cr::secondary_button(&mut left, look, &tr("Back to scene"), true).clicked() {
                    self.at_home = false;
                }
                left.add(egui::Label::new(self.title()).truncate());
            }
            return;
        }
        if self.session.is_unsaved() {
            let (r, hit) = left.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
            left.painter()
                .circle_filled(r.center(), 3.5, color(p.accent_default));
            hit.on_hover_text(tr("Not saved"));
        }
        let used = left.min_rect().right();
        // What kind of work, in the middle.
        let names = WORK.map(tr);
        let widths: f32 = names
            .iter()
            .map(|n| {
                let font = theme::strong(12.5);
                left.painter()
                    .layout_no_wrap(n.clone(), font, Color32::WHITE)
                    .size()
                    .x
                    + 28.0
            })
            .sum();
        let mid = Rect::from_center_size(bar.center(), vec2(widths, BAR));
        let right = room.right() - 210.0;
        if mid.left() > used + 8.0 && mid.right() < right {
            let mut tabs = ui.new_child(
                UiBuilder::new()
                    .max_rect(mid)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            tabs.spacing_mut().item_spacing.x = 2.0;
            for (i, n) in names.iter().enumerate() {
                if cr::tab(&mut tabs, look, n, i == self.work).clicked() {
                    self.arrange(i);
                }
            }
        } else if used + 170.0 < right {
            // In a small window, a list of them.
            let one = Rect::from_min_size(pos2(used + 12.0, mid.top()), vec2(150.0, BAR));
            let mut list = ui.new_child(
                UiBuilder::new()
                    .max_rect(one)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            if let Some(i) = w::pick(&mut list, look, "work", &names, self.work) {
                self.arrange(i);
            }
        }
        let mut end = ui.new_child(
            UiBuilder::new()
                .max_rect(room)
                .layout(Layout::right_to_left(Align::Center)),
        );
        end.spacing_mut().item_spacing.x = 4.0;
        if cr::primary_button(&mut end, look, &tr("Render"), true).clicked() {
            self.start("render.image");
        }
        end.add_space(4.0);
        let (undo, redo) = self.session.history();
        for (id, icon, what) in [("edit.redo", "redo", redo), ("edit.undo", "undo", undo)] {
            let says = match what {
                Some(w) => format!("{}: {}", tr(menu_word(id)), tr(w).trim_end_matches('…')),
                None => tr(menu_word(id)),
            };
            end.add_enabled_ui(what.is_some(), |ui| {
                if w::tool(ui, look, icon, &says, false, 30.0).clicked() {
                    self.start(id);
                }
            });
        }
    }

    fn hamburger(&mut self, ui: &mut Ui, look: &Look) {
        let r = w::tool(ui, look, "menu", &tr("Menu"), false, 30.0);
        egui::Popup::menu(&r).show(|ui| {
            ui.set_width(250.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            for (id, icon) in [
                ("file.new", "plus"),
                ("file.open", "folder"),
                ("ui.preferences", "settings"),
                ("ui.shortcuts", "keyboard"),
                ("ui.updates", "refresh"),
                ("ui.about", "info"),
            ] {
                if id == "ui.preferences" {
                    w::menu_line(ui, look);
                }
                let (label, keys) = menu::label_of(id);
                let keys = if keys.is_empty() {
                    String::new()
                } else {
                    menu::written(keys)
                };
                if w::menu_row(ui, look, icon, &label, &keys).clicked() {
                    self.start(id);
                    ui.close();
                }
            }
        });
    }

    /// The row of menus, where no desktop shows them.
    fn menus(&mut self, ui: &mut Ui, look: &Look, row: Rect) {
        let mut ui = ui.new_child(
            UiBuilder::new()
                .max_rect(row.shrink2(vec2(GAP, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 0.0;
        let p = look.palette;
        let ids = menu::MENUS.map(|m| egui::Id::unique(("relieve menu", m)));
        let open = ids
            .iter()
            .position(|i| egui::Popup::is_id_open(ui.ctx(), *i));
        for (i, m) in menu::MENUS.into_iter().enumerate() {
            let name = tr(m);
            let g = ui.painter().layout_no_wrap(
                name.clone(),
                egui::FontId::proportional(13.0),
                color(p.text_primary),
            );
            let (r, hit) = ui.allocate_exact_size(vec2(g.size().x + 18.0, 24.0), Sense::click());
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if hit.hovered() || open == Some(i) {
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(w::ROUND),
                    color(p.control_bg_hover),
                );
            }
            ui.painter()
                .galley(r.center() - g.size() / 2.0, g, Color32::PLACEHOLDER);
            // With one open, going over another opens it, as everywhere.
            if hit.contains_pointer() && open.is_some_and(|o| o != i) {
                egui::Popup::open_id(ui.ctx(), ids[i]);
            }
            egui::Popup::menu(&hit).id(ids[i]).show(|ui| {
                if m == "Add" {
                    return self.add_menu(ui, look);
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                let list = menu::items(m);
                w::menu_wide(ui, list.iter().map(|i| i.label.as_str()), true);
                // In a low window the longest one has to scroll.
                let tall = ui.ctx().content_rect().height() - row.bottom() - 24.0;
                let tall = tall.max(120.0);
                egui::ScrollArea::vertical()
                    .max_height(tall)
                    .min_scrolled_height(tall)
                    .show(ui, |ui| {
                        for it in list {
                            if it.apart {
                                w::menu_line(ui, look);
                            }
                            self.menu_command(ui, look, it.id);
                        }
                    });
            });
        }
    }

    fn workspace(&mut self, ui: &mut Ui, look: &Look, body: Rect) {
        let foot = Rect::from_min_max(pos2(body.left(), body.bottom() - FOOT), body.max);
        let area = Rect::from_min_max(
            pos2(body.left() + GAP, body.top()),
            pos2(body.right() - GAP, foot.top()),
        );
        let rail = Rect::from_min_size(area.min, vec2(RAIL, area.height()));
        let most = (area.width() - RAIL - 380.0).clamp(230.0, 520.0);
        self.side = self.side.clamp(230.0, most);
        let side = Rect::from_min_max(pos2(area.right() - self.side, area.top()), area.max);
        let view = Rect::from_min_max(
            pos2(rail.right() + GAP, area.top()),
            pos2(side.left() - GAP, area.bottom()),
        );
        let round = CornerRadius::same(cr::layout::ISLAND_RADIUS);
        let panel = color(look.palette.surface_panel);
        ui.painter().rect_filled(rail, round, panel);
        self.tools(ui, look, rail);
        if self.map.open {
            let mid = view.left() + view.width() * self.split;
            let (left, right) = view.split_left_right_at_x(mid);
            let (left, right) = (
                left.with_max_x(mid - GAP / 2.0),
                right.with_min_x(mid + GAP / 2.0),
            );
            self.show_map(ui, look, left);
            self.show_view(ui, look, right);
            let gap = Rect::from_min_max(left.right_top(), right.left_bottom());
            let d = drag(ui, gap, "split", egui::CursorIcon::ResizeHorizontal).x;
            self.split = (self.split + d / view.width().max(1.0)).clamp(0.25, 0.75);
        } else if self.graph.open {
            let mid = view.top() + view.height() * self.level;
            let (top, low) = view.split_top_bottom_at_y(mid);
            let (top, low) = (
                top.with_max_y(mid - GAP / 2.0),
                low.with_min_y(mid + GAP / 2.0),
            );
            self.show_view(ui, look, top);
            self.show_graph(ui, look, low);
            let gap = Rect::from_min_max(top.left_bottom(), low.right_top());
            let d = drag(ui, gap, "level", egui::CursorIcon::ResizeVertical).y;
            self.level = (self.level + d / view.height().max(1.0)).clamp(0.2, 0.8);
        } else {
            self.show_view(ui, look, view);
        }
        self.tree = self.tree.clamp(140.0, (area.height() - 220.0).max(140.0));
        let (top, low) = side.split_top_bottom_at_y(side.top() + self.tree);
        let low = low.with_min_y(low.top() + GAP);
        for r in [top, low] {
            ui.painter().rect_filled(r, round, panel);
        }
        inside(ui, top, |ui| self.outliner(ui, look));
        inside(ui, low, |ui| self.properties(ui, look));
        // The gaps between the islands move them.
        let gap = Rect::from_min_max(view.right_top(), side.left_bottom());
        self.side -= drag(ui, gap, "side", egui::CursorIcon::ResizeHorizontal).x;
        let gap = Rect::from_min_max(top.left_bottom(), low.right_top());
        self.tree += drag(ui, gap, "tree", egui::CursorIcon::ResizeVertical).y;
        self.footer(ui, look, foot);
    }

    fn tools(&mut self, ui: &mut Ui, look: &Look, rail: Rect) {
        let mut ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rail.shrink2(vec2(7.0, 8.0)))
                .layout(Layout::top_down(Align::Center)),
        );
        ui.set_clip_rect(rail);
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.y = 4.0;
        if self.brush.open {
            return self.brush_rail(ui, look);
        }
        for (t, says, icon) in TOOLS {
            if w::tool(ui, look, icon, &tr(says), self.tool == t, 34.0).clicked() {
                self.tool = t;
            }
        }
        let line = |ui: &mut Ui| {
            let (r, _) = ui.allocate_exact_size(vec2(24.0, 7.0), Sense::hover());
            let ink = egui::Stroke::new(1.0, color(look.palette.border_subtle));
            ui.painter().hline(r.x_range(), r.center().y, ink);
        };
        line(ui);
        if matches!(self.session.mode(), Mode::Edit(_)) {
            for (id, icon) in [
                ("mesh.extrude", "extrude"),
                ("mesh.inset", "offset"),
                ("mesh.bevel", "chamfer"),
                ("mesh.loopCut", "slice"),
                ("mesh.subdivide", "grid"),
                ("mesh.merge", "merge-cells"),
            ] {
                let live = self.can(id);
                ui.add_enabled_ui(live, |ui| {
                    if w::tool(ui, look, icon, &menu::named(id), false, 34.0).clicked() {
                        self.start(id);
                    }
                });
            }
        } else {
            let r = w::tool(ui, look, "plus", &tr("Add"), false, 34.0);
            egui::Popup::menu(&r)
                .align(egui::RectAlign::RIGHT_START)
                .show(|ui| self.add_menu(ui, look));
            for (id, icon) in [
                ("object.duplicate", "copy"),
                ("object.join", "group"),
                ("ui.unite", "pathfinder-unite"),
                ("ui.subtract", "pathfinder-minus-front"),
                ("ui.intersect", "pathfinder-intersect"),
                ("object.delete", "delete"),
            ] {
                let live = self.can(id);
                ui.add_enabled_ui(live, |ui| {
                    if w::tool(ui, look, icon, &menu::named(id), false, 34.0).clicked() {
                        self.start(id);
                    }
                });
            }
        }
    }

    fn footer(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let ink = color(look.palette.text_secondary);
        let font = egui::FontId::proportional(12.0);
        let text = if self.map.is_working() {
            tr("Click to keep it, Esc to leave it as it was. X and Y for a direction, or type an amount.")
        } else if self.gesture.is_some() {
            tr("Click to keep it, Esc to leave it as it was. X, Y and Z for an axis, or type an amount.")
        } else if self.brush.open {
            tr("Drag to sculpt. Shift smooths, Ctrl does the opposite, [ and ] change the size. Alt turns the view.")
        } else if self.map.open && matches!(self.session.mode(), Mode::Edit(_)) {
            tr("Over the map: drag a piece to move it, G moves, R turns, S scales, P pins. U unwraps again.")
        } else if self.graph.open && self.pointer().is_some_and(|p| self.graph.rect.contains(p)) {
            tr("Drag from a dot to link nodes, to nothing to add one. Drag a number to change it. X deletes.")
        } else if matches!(self.session.mode(), Mode::Edit(_)) {
            tr("E extrudes, I insets, Ctrl+B bevels, Ctrl+R cuts a loop. Tab goes back to objects.")
        } else {
            tr("G moves, R turns, S scales. Tab goes into the mesh. Middle button turns the view.")
        };
        let right = if self.settings.stats {
            let text = self.counts();
            ui.painter()
                .text(
                    pos2(rect.right() - 14.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    text,
                    font.clone(),
                    ink,
                )
                .left()
        } else {
            rect.right()
        };
        let at = pos2(rect.left() + 14.0, rect.center().y);
        crate::outliner::cut(ui, at, (right - at.x - 20.0).max(0.0), &text, font, ink);
    }

    /// How much there is, or how much of the mesh is selected.
    fn counts(&mut self) -> String {
        if let Ok((_, d)) = self.session.editing() {
            let (m, s) = (&d.mesh, self.session.parts());
            return match self.session.select_mode() {
                SelectMode::Vertex => trf(
                    "{} of {} vertices",
                    &[&s.verts.len().to_string(), &m.vertex_count().to_string()],
                ),
                SelectMode::Edge => trf("{} edges selected", &[&s.edges.len().to_string()]),
                SelectMode::Face => trf(
                    "{} of {} faces",
                    &[&s.faces.len().to_string(), &m.face_count().to_string()],
                ),
            };
        }
        let scene = self.session.scene();
        let mut faces = 0;
        for o in scene.objects.iter().filter(|o| scene.is_shown(o.id)) {
            if let ObjectKind::Mesh(d) = &o.kind {
                faces += self.ev.get(scene, o.id, d).mesh.face_count();
            }
        }
        if scene.objects.len() == 1 {
            return trf("1 object · {} faces", &[&faces.to_string()]);
        }
        trf(
            "{} objects · {} faces",
            &[&scene.objects.len().to_string(), &faces.to_string()],
        )
    }

    fn messages(&mut self, ui: &Ui, look: &Look, full: Rect) {
        let p = look.palette;
        let ctx = ui.ctx();
        let long = |t: &Toast| Duration::from_secs(if t.bad { 7 } else { 3 });
        self.toasts.retain(|t| t.since.elapsed() < long(t));
        let mut all: Vec<(String, bool)> = self
            .toasts
            .iter()
            .map(|t| (t.text.clone(), t.bad))
            .collect();
        if let Some((path, _)) = &self.loading {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            all.push((trf("Opening {}…", &[&name]), false));
        }
        let shown = self.dialog == Some(Dialog::Bake);
        if let Some((says, _)) = self.working.as_ref().filter(|_| !shown) {
            all.push((says.clone(), false));
        }
        if all.is_empty() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(300));
        let at = pos2(full.center().x, full.bottom() - FOOT - 60.0);
        egui::Area::new(egui::Id::unique("messages"))
            .order(egui::Order::Tooltip)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(at)
            .interactable(false)
            .show(ctx, |ui| {
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    ui.set_max_width(560.0);
                    for (text, bad) in all {
                        egui::Frame::NONE
                            .fill(color(p.surface_inverse))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(16, 9))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if bad {
                                        let (r, _) = ui
                                            .allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                                        w::icon(ui, r, "info", color(p.text_inverse));
                                    }
                                    ui.label(
                                        RichText::new(capital(&text))
                                            .font(theme::medium(13.0))
                                            .color(color(p.text_inverse)),
                                    );
                                });
                            });
                    }
                });
            });
    }
}

fn menu_word(id: &str) -> &'static str {
    relieve_engine::command(id).map_or("", |c| c.label)
}

/// Engines speak in small letters; a message starts with a capital.
fn capital(text: &str) -> String {
    let mut c = text.chars();
    c.next()
        .map(|a| a.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn inside(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui)) {
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink(10.0))
            .layout(Layout::top_down(Align::Min)),
    );
    ui.set_clip_rect(rect);
    ui.spacing_mut().interact_size.y = crate::widgets::TALL;
    add(&mut ui);
}

/// How far a gap between islands was dragged.
fn drag(ui: &Ui, gap: Rect, name: &str, cursor: egui::CursorIcon) -> egui::Vec2 {
    let r = ui.interact(gap, ui.scope_id().with(name), Sense::drag());
    let d = r.drag_delta();
    r.on_hover_and_drag_cursor(cursor);
    d
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let row = egui::Rangef::new(0.0, BAR);
        frame.set_traffic_lights_position(ui.ctx(), row, 14.0);
        self.show(ui);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(c) = &mut self.control {
            c.feed(raw);
        }
        // Tab goes in and out of a mesh, unless it has to go from one field to the next.
        let over = self.at_home || self.dialog.is_some() || ctx.egui_wants_keyboard_input();
        if !over {
            raw.events.retain(|e| {
                let tab =
                    matches!(e, Event::Key { key: Key::Tab, modifiers, .. } if modifiers.is_none());
                self.tab_pressed |= tab
                    && matches!(
                        e,
                        Event::Key {
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    );
                !tab
            });
        }
    }

    fn on_exit(&mut self) {
        self.close();
    }
}
