// SPDX-License-Identifier: MIT OR Apache-2.0
//! Draws a scene into a texture that a window can show.

use crate::code::Code;
use crate::eye::View;
use crate::gpu::{Frame, Gpu, Lamp, Skin, Thing, Vertex, COLOR, DEPTH, LAMPS, MASK, SAMPLES};
use crate::marks::{Capsule, Marks};
use crate::pictures::Pictures;
use crate::sky::Sky;
use bytemuck::Zeroable;
use glam::{Mat4, Vec2, Vec3};
use relieve_mesh::{Fans, Mesh, SelectMode, Selection, Topology};
use relieve_scene::nodes::{Shown, MAX_PICTURES};
use relieve_scene::{
    AlphaMode, Evaluator, LightKind, Material, MaterialId, ObjectId, ObjectKind, Scene, Texture,
    ToneMap, WorldKind, Wrap,
};
use std::collections::HashMap;
use std::sync::Arc;
use wgpu::util::{BufferInitDescriptor, DeviceExt};
use wgpu::{Buffer, BufferUsages, IndexFormat};

/// How surfaces look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shading {
    /// Only their edges.
    Wire,
    /// As clay, to judge a shape by.
    #[default]
    Solid,
    /// With their materials, under the lights of the scene.
    Material,
}

/// Colours of what is not in the scene, as sRGB from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    /// Behind everything.
    pub back: [f32; 3],
    /// The grid, with its alpha.
    pub grid: [f32; 4],
    /// The X axis.
    pub axis_x: [f32; 3],
    /// The Y axis.
    pub axis_y: [f32; 3],
    /// What is selected.
    pub accent: [f32; 3],
    /// Where a texture map may come apart.
    pub seam: [f32; 3],
    /// Lines, lamps and cameras that are not.
    pub ink: [f32; 3],
    /// The clay, linear.
    pub clay: [f32; 3],
}

/// The mesh being edited.
#[derive(Clone, Copy, Debug)]
pub struct Cage<'a> {
    /// Whose.
    pub id: ObjectId,
    /// Before its modifiers.
    pub mesh: &'a Arc<Mesh>,
    /// Its edges.
    pub topo: &'a Topology,
    /// What is selected in it.
    pub parts: &'a Selection,
}

/// What to draw.
#[derive(Clone, Copy, Debug)]
pub struct Order<'a> {
    /// The scene.
    pub scene: &'a Scene,
    /// From where, onto a surface measured in points.
    pub view: &'a View,
    /// Pixels per point.
    pub scale: f32,
    /// How surfaces look.
    pub shading: Shading,
    /// Colours of the rest.
    pub colors: Colors,
    /// The selected objects, the active one last.
    pub selected: &'a [ObjectId],
    /// The mesh being edited.
    pub cage: Option<Cage<'a>>,
    /// Lines for lights and the like.
    pub marks: &'a Marks,
    /// Whether to draw the grid.
    pub grid: bool,
    /// The directions in which the grid grows.
    pub plane: [Vec3; 2],
    /// Shows the edges of the edited mesh through its faces.
    pub through: bool,
}

struct Solid {
    mesh: Arc<Mesh>,
    angle: f32,
    /// Its lowest corner, and one over its size.
    low: Vec3,
    share: Vec3,
    vertices: Buffer,
    indices: Buffer,
    /// Where the triangles of each material slot are.
    slots: Vec<(u16, std::ops::Range<u32>)>,
    /// Its edges, when they are drawn.
    wire: Option<(Buffer, u32)>,
    /// Once its vertices have moved.
    live: Option<Live>,
}

struct Overlay {
    mesh: Arc<Mesh>,
    parts: Selection,
    accent: [f32; 3],
    ink: [f32; 3],
    lines: Option<(Buffer, u32)>,
    faces: Option<(Buffer, u32)>,
}

struct Dress {
    of: Material,
    /// Which pictures were there when it was made, those of its nodes last.
    pictures: Vec<bool>,
    group: wgpu::BindGroup,
    nodes: Option<wgpu::BindGroup>,
}

struct Target {
    size: [u32; 2],
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    out: wgpu::Texture,
    view: wgpu::TextureView,
    mask: wgpu::TextureView,
    chosen: wgpu::BindGroup,
}

/// Draws scenes, and keeps on the GPU what it will need again.
pub struct Painter {
    gpu: Gpu,
    solids: HashMap<ObjectId, Solid>,
    overlay: Option<Overlay>,
    dresses: HashMap<Option<MaterialId>, Dress>,
    pictures: Pictures,
    sky: Sky,
    samplers: HashMap<(u8, u8, bool), wgpu::Sampler>,
    target: Option<Target>,
    frame: Buffer,
    frame_group: wgpu::BindGroup,
    things: Option<(Buffer, wgpu::BindGroup, usize)>,
}

fn light_of(srgb: [f32; 3]) -> [f32; 4] {
    let [r, g, b] = srgb;
    [r, g, b, 1.0]
}

fn bytes_of([r, g, b]: [f32; 3], a: f32) -> [u8; 4] {
    [r, g, b, a].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

fn f4(v: Vec3, w: f32) -> [f32; 4] {
    v.extend(w).to_array()
}

fn buffer(gpu: &Gpu, bytes: &[u8], usage: BufferUsages) -> Buffer {
    // Nothing can be as large as nothing.
    let contents = if bytes.is_empty() { &[0; 16] } else { bytes };
    gpu.device.create_buffer_init(&BufferInitDescriptor {
        label: None,
        contents,
        usage,
    })
}

fn draw_ink(pass: &mut wgpu::RenderPass<'_>, ink: &(Buffer, u32)) {
    pass.set_vertex_buffer(0, ink.0.slice(..));
    pass.draw(0..4, 0..ink.1);
}

/// What a mesh is drawn with, kept here too while only its vertices move.
struct Live {
    vertices: Vec<Vertex>,
    /// The faces around each vertex, and only the smooth ones.
    around: Fans,
    smooth: Fans,
}

fn vertices_of(mesh: &Mesh, angle: f32) -> Vec<Vertex> {
    let normals = mesh.corner_normals(angle.to_radians());
    let uvs = mesh.uvs();
    let p = mesh.positions();
    let corners = mesh.corners().iter().enumerate();
    corners
        .map(|(i, v)| Vertex {
            at: p[*v as usize].to_array(),
            normal: normals.get(i).copied().unwrap_or_default().to_array(),
            uv: uvs.get(i).copied().unwrap_or_default().to_array(),
        })
        .collect()
}

/// The lowest corner, and one over the size.
fn box_of(mesh: &Mesh) -> (Vec3, Vec3) {
    let (low, high) = mesh.bounds().unwrap_or_default();
    let one = |s: f32| if s > 0.0 { 1.0 / s } else { 0.0 };
    let size = high - low;
    (low, Vec3::new(one(size.x), one(size.y), one(size.z)))
}

impl Live {
    fn new(mesh: &Mesh, angle: f32) -> Live {
        Live {
            vertices: vertices_of(mesh, angle),
            around: Fans::new(mesh, |_| true),
            smooth: Fans::new(mesh, |f| mesh.is_smooth(f)),
        }
    }

    /// Takes up what moved, and says which runs of vertices are not as they were.
    fn follow(&mut self, old: &Mesh, new: &Mesh, angle: f32) -> Vec<std::ops::Range<usize>> {
        // The normals change as far as the faces next to those that move.
        let mut near = vec![false; new.vertex_count()];
        for (v, (a, b)) in old.positions().iter().zip(new.positions()).enumerate() {
            if a != b {
                for f in self.around.of(v as u32) {
                    for w in new.face(*f as usize) {
                        near[*w as usize] = true;
                    }
                }
            }
        }
        let mut normals = Vec::new();
        let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
        for f in 0..new.face_count() {
            if !new.face(f).iter().any(|v| near[*v as usize]) {
                continue;
            }
            normals.clear();
            new.normals_of(&self.smooth, angle.to_radians(), f, &mut normals);
            let run = new.range(f);
            let own = self.vertices.get_mut(run.clone()).unwrap_or_default();
            for ((v, i), n) in own.iter_mut().zip(new.face(f)).zip(&normals) {
                v.at = new.positions()[*i as usize].to_array();
                v.normal = n.to_array();
            }
            // Few writes are better than exact ones.
            match runs.last_mut() {
                Some(r) if run.start - r.end < 512 => r.end = run.end,
                _ => runs.push(run),
            }
        }
        runs
    }
}

impl Solid {
    fn new(gpu: &Gpu, mesh: &Arc<Mesh>, angle: f32) -> Solid {
        let vertices = vertices_of(mesh, angle);
        let mut by_slot: std::collections::BTreeMap<u16, Vec<u32>> = Default::default();
        for f in 0..mesh.face_count() {
            let first = mesh.range(f).start as u32;
            let list = by_slot.entry(mesh.material(f)).or_default();
            mesh.triangles_of(f, |t| list.extend(t.map(|i| first + i as u32)));
        }
        let mut indices = Vec::new();
        let mut slots = Vec::new();
        for (slot, list) in by_slot {
            let from = indices.len() as u32;
            indices.extend(list);
            slots.push((slot, from..indices.len() as u32));
        }
        let (low, share) = box_of(mesh);
        Solid {
            mesh: mesh.clone(),
            angle,
            low,
            share,
            vertices: buffer(
                gpu,
                bytemuck::cast_slice(&vertices),
                BufferUsages::VERTEX | BufferUsages::COPY_DST,
            ),
            indices: buffer(gpu, bytemuck::cast_slice(&indices), BufferUsages::INDEX),
            slots,
            wire: None,
            live: None,
        }
    }

    /// Becomes `mesh`, if only its vertices moved: with a brush this happens at every frame, and
    /// making everything again would take most of it.
    fn follow(&mut self, gpu: &Gpu, mesh: &Arc<Mesh>, angle: f32) -> bool {
        if self.angle != angle || !self.mesh.same_but_moved(mesh) {
            return false;
        }
        let runs = match &mut self.live {
            Some(l) => l.follow(&self.mesh, mesh, angle),
            none => {
                let n = mesh.corners().len();
                *none = Some(Live::new(mesh, angle));
                std::iter::once(0..n).collect()
            }
        };
        for r in runs {
            let from = (r.start * std::mem::size_of::<Vertex>()) as u64;
            let run = self.live.as_ref().and_then(|l| l.vertices.get(r));
            if let Some(run) = run.filter(|r| !r.is_empty()) {
                gpu.queue
                    .write_buffer(&self.vertices, from, bytemuck::cast_slice(run));
            }
        }
        (self.low, self.share) = box_of(mesh);
        self.wire = None;
        self.mesh = mesh.clone();
        true
    }

    fn wire(&mut self, gpu: &Gpu) {
        if self.wire.is_none() {
            let p = self.mesh.positions();
            let lines: Vec<Capsule> = Topology::new(&self.mesh)
                .edges
                .iter()
                .map(|e| {
                    let (a, b) = (p[e.key.0 as usize], p[e.key.1 as usize]);
                    Capsule::line(a, b, 1.0, [255; 4])
                })
                .collect();
            let b = buffer(gpu, bytemuck::cast_slice(&lines), BufferUsages::VERTEX);
            self.wire = Some((b, lines.len() as u32));
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, range: std::ops::Range<u32>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
        pass.draw_indexed(range, 0, 0..1);
    }

    fn all(&self) -> std::ops::Range<u32> {
        0..self.slots.last().map_or(0, |s| s.1.end)
    }
}

impl Overlay {
    fn new(gpu: &Gpu, cage: &Cage<'_>, colors: &Colors) -> Overlay {
        let (mesh, sel) = (cage.mesh, cage.parts);
        let p = mesh.positions();
        let at = |v: u32| p[v as usize];
        let (on, off) = (bytes_of(colors.accent, 1.0), bytes_of(colors.ink, 0.8));
        let seam = bytes_of(colors.seam, 1.0);
        let mut ink = Vec::with_capacity(cage.topo.edges.len());
        for e in &cage.topo.edges {
            let (chosen, thick) = if sel.edges.contains(&e.key) {
                (on, 2.2)
            } else if mesh.seams().contains(&e.key) {
                (seam, 2.6)
            } else {
                (off, 1.0)
            };
            ink.push(Capsule::line(at(e.key.0), at(e.key.1), thick, chosen));
        }
        match sel.mode {
            SelectMode::Vertex => {
                for v in 0..p.len() as u32 {
                    let (c, thick) = match sel.verts.contains(&v) {
                        true => (on, 7.0),
                        false => (bytes_of(colors.ink, 1.0), 5.0),
                    };
                    ink.push(Capsule::dot(at(v), thick, c));
                }
            }
            SelectMode::Face => {
                for f in 0..mesh.face_count() {
                    let c = match sel.faces.contains(&(f as u32)) {
                        true => on,
                        false => bytes_of(colors.ink, 0.7),
                    };
                    ink.push(Capsule::dot(mesh.face_centre(f), 4.0, c));
                }
            }
            SelectMode::Edge => {}
        }
        let mut faces: Vec<[f32; 3]> = Vec::new();
        for f in &sel.faces {
            let face = mesh.face(*f as usize);
            mesh.triangles_of(*f as usize, |t| {
                faces.extend(t.map(|i| at(face[i]).to_array()));
            });
        }
        let keep = |bytes: &[u8], n: usize| {
            (n > 0).then(|| (buffer(gpu, bytes, BufferUsages::VERTEX), n as u32))
        };
        Overlay {
            mesh: mesh.clone(),
            parts: sel.clone(),
            accent: colors.accent,
            ink: colors.ink,
            lines: keep(bytemuck::cast_slice(&ink), ink.len()),
            faces: keep(bytemuck::cast_slice(&faces), faces.len()),
        }
    }
}

impl Target {
    fn new(gpu: &Gpu, size: [u32; 2]) -> Target {
        let make = |format, samples, usage| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("view"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: usage | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        };
        let none = wgpu::TextureUsages::empty();
        let bind = wgpu::TextureUsages::TEXTURE_BINDING;
        let see = |t: &wgpu::Texture| t.create_view(&Default::default());
        let out = make(COLOR, 1, bind | wgpu::TextureUsages::COPY_SRC);
        let mask = see(&make(MASK, 1, bind));
        let chosen = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("chosen"),
            layout: &gpu.chosen,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&mask),
            }],
        });
        Target {
            size,
            color: see(&make(COLOR, SAMPLES, none)),
            depth: see(&make(DEPTH, SAMPLES, none)),
            view: see(&out),
            out,
            mask,
            chosen,
        }
    }
}

/// Something to draw, with its place among the uniforms.
struct Item {
    id: ObjectId,
    offset: u32,
    /// Its place among those of the mask, if it is selected.
    chosen: Option<u32>,
    slots: Vec<Option<MaterialId>>,
    far: f32,
    /// Whether its scale turns it inside out.
    mirrored: bool,
}

impl Painter {
    /// One that draws on this device.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Painter {
        let gpu = Gpu::new(device, queue);
        let frame = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame"),
            size: size_of::<Frame>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sky = Sky::new(&gpu);
        let frame_group = sky.group(&gpu, &frame);
        Painter {
            pictures: Pictures::new(&gpu),
            sky,
            gpu,
            solids: HashMap::new(),
            overlay: None,
            dresses: HashMap::new(),
            samplers: HashMap::new(),
            target: None,
            frame,
            frame_group,
            things: None,
        }
    }

    /// Whether pictures are still on their way, so that it is worth drawing again soon.
    pub fn busy(&self) -> bool {
        self.pictures.busy() || self.sky.busy()
    }

    /// Draws, and returns the texture and whether it is a new one.
    pub fn paint(&mut self, ev: &mut Evaluator, order: &Order<'_>) -> (&wgpu::Texture, bool) {
        let most = self.gpu.device.limits().max_texture_dimension_2d;
        let size = order.view.size * order.scale;
        let size = [size.x, size.y].map(|v| (v.round() as u32).clamp(1, most));
        let new = self.target.as_ref().is_none_or(|t| t.size != size);
        let target = match self.target.take() {
            Some(t) if !new => t,
            _ => Target::new(&self.gpu, size),
        };
        self.draw(ev, order, &target);
        (&self.target.insert(target).out, new)
    }

    fn draw(&mut self, ev: &mut Evaluator, order: &Order<'_>, target: &Target) {
        self.pictures.arrive(&self.gpu);
        let around = order.scene.sky_picture();
        let around = around.filter(|_| order.shading == Shading::Material);
        if self.sky.show(&self.gpu, around) {
            self.frame_group = self.sky.group(&self.gpu, &self.frame);
        }
        let mut frame = frame_of(order, target.size);
        let around = around.is_some() && self.sky.there();
        if around {
            let w = &order.scene.world;
            let (sin, cos) = w.turn.to_radians().sin_cos();
            frame.horizon = [w.strength.max(0.0), 0.0, 0.0, 2.0];
            frame.ground = [cos, sin, 0.0, frame.ground[3]];
        }
        self.gpu
            .queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        let (items, world) = self.collect(ev, order);
        self.dress(order, &items);
        let accent = bytes_of(order.colors.accent, 1.0);
        let plain = bytes_of(order.colors.ink, 0.9);
        let marks: Vec<Capsule> = order
            .marks
            .lines
            .iter()
            .map(|(id, a, b)| match order.selected.contains(id) {
                true => Capsule::line(*a, *b, 1.8, accent),
                false => Capsule::line(*a, *b, 1.2, plain),
            })
            .collect();
        let marks = (
            buffer(
                &self.gpu,
                bytemuck::cast_slice(&marks),
                BufferUsages::VERTEX,
            ),
            marks.len() as u32,
        );
        if let Some(c) = &order.cage {
            let same = self.overlay.as_ref().is_some_and(|o| {
                Arc::ptr_eq(&o.mesh, c.mesh)
                    && o.parts == *c.parts
                    && o.accent == order.colors.accent
                    && o.ink == order.colors.ink
            });
            if !same {
                self.overlay = Some(Overlay::new(&self.gpu, c, &order.colors));
            }
        } else {
            self.overlay = None;
        }

        let Some((_, things, _)) = &self.things else {
            return;
        };
        let gpu = &self.gpu;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let [r, g, b] = order.colors.back.map(f64::from);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color,
                    depth_slice: None,
                    resolve_target: Some(&target.view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            let pass = &mut pass;
            pass.set_bind_group(0, &self.frame_group, &[]);
            match order.shading {
                Shading::Wire => {
                    pass.set_pipeline(&gpu.ink_through);
                    for i in &items {
                        if let Some(w) = self.solids.get(&i.id).and_then(|s| s.wire.as_ref()) {
                            pass.set_bind_group(1, things, &[i.offset]);
                            draw_ink(pass, w);
                        }
                    }
                }
                Shading::Solid => {
                    pass.set_pipeline(&gpu.clay);
                    for i in &items {
                        if let Some(s) = self.solids.get(&i.id) {
                            pass.set_bind_group(1, things, &[i.offset]);
                            s.draw(pass, s.all());
                        }
                    }
                }
                Shading::Material => {
                    // Without perspective it would be a single point of it.
                    if around && !order.view.flat {
                        pass.set_pipeline(&gpu.sky);
                        pass.draw(0..3, 0..1);
                    }
                    self.draw_materials(pass, things, &items, None);
                }
            }
            if order.grid {
                pass.set_pipeline(&gpu.grid);
                pass.draw(0..4, 0..1);
            }
            if order.shading == Shading::Material {
                for i in &items {
                    let sides = if i.mirrored { [1, 0] } else { [0, 1] };
                    for side in sides {
                        self.draw_materials(pass, things, std::slice::from_ref(i), Some(side));
                    }
                }
            }
            if let (Some(c), Some(o)) = (&order.cage, &self.overlay) {
                if let Some(i) = items.iter().find(|i| i.id == c.id) {
                    if let Some((b, n)) = &o.faces {
                        pass.set_pipeline(&gpu.flat);
                        pass.set_bind_group(1, things, &[i.offset + world.stride]);
                        pass.set_vertex_buffer(0, b.slice(..));
                        pass.draw(0..*n, 0..1);
                    }
                    if let Some(l) = &o.lines {
                        let all = order.through || order.shading == Shading::Wire;
                        pass.set_pipeline(if all { &gpu.ink_through } else { &gpu.ink });
                        pass.set_bind_group(1, things, &[i.offset + world.stride * 2]);
                        draw_ink(pass, l);
                    }
                }
            }
            pass.set_pipeline(&gpu.ink);
            pass.set_bind_group(1, things, &[world.offset]);
            draw_ink(pass, &marks);
        }
        if items.iter().any(|i| i.chosen.is_some()) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.mask,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&gpu.mask);
            pass.set_bind_group(0, &self.frame_group, &[]);
            for i in &items {
                if let (Some(o), Some(s)) = (i.chosen, self.solids.get(&i.id)) {
                    pass.set_bind_group(1, things, &[o]);
                    s.draw(&mut pass, s.all());
                }
            }
            drop(pass);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("outline"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&gpu.outline);
            pass.set_bind_group(0, &self.frame_group, &[]);
            pass.set_bind_group(1, &target.chosen, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }

    /// Those that hide what is behind them, or one side of those that do not.
    fn draw_materials(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        things: &wgpu::BindGroup,
        items: &[Item],
        side: Option<usize>,
    ) {
        let pipelines = match side {
            None => self.gpu.material.each_ref(),
            Some(i) => self.gpu.glass.each_ref().map(|g| &g[i]),
        };
        for i in items {
            let Some(s) = self.solids.get(&i.id) else {
                continue;
            };
            pass.set_bind_group(1, things, &[i.offset]);
            for (slot, range) in &s.slots {
                let of = i.slots.get(*slot as usize).or(i.slots.last());
                let Some(d) = self.dresses.get(&of.copied().flatten()) else {
                    continue;
                };
                if is_clear(&d.of) == side.is_some() {
                    match &d.nodes {
                        None => pass.set_pipeline(pipelines[0]),
                        Some(g) => {
                            pass.set_pipeline(pipelines[1]);
                            pass.set_bind_group(3, g, &[]);
                        }
                    }
                    pass.set_bind_group(2, &d.group, &[]);
                    s.draw(pass, range.clone());
                }
            }
        }
    }

    /// Puts the meshes and their places on the GPU, the farthest first.
    fn collect(&mut self, ev: &mut Evaluator, order: &Order<'_>) -> (Vec<Item>, World) {
        let gpu = &self.gpu;
        let places = order.scene.matrices();
        let align = gpu.device.limits().min_uniform_buffer_offset_alignment;
        let stride = (size_of::<Thing>() as u32).next_multiple_of(align.max(1));
        let mut bytes: Vec<u8> = Vec::new();
        let mut push = |place: Mat4, tint: [f32; 4], [low, share]: [Vec3; 2]| {
            let at = bytes.len() as u32;
            let normal = Mat4::from_mat3(glam::Mat3::from_mat4(place).inverse().transpose());
            let normal = if normal.is_finite() { normal } else { place };
            bytes.extend_from_slice(bytemuck::bytes_of(&Thing {
                place: place.to_cols_array_2d(),
                normal: normal.to_cols_array_2d(),
                tint,
                low: f4(low, 0.0),
                share: f4(share, 0.0),
            }));
            bytes.resize((at + stride) as usize, 0);
            at
        };
        let offset = push(Mat4::IDENTITY, [1.0; 4], [Vec3::ZERO; 2]);
        let eye = order.view.place.w_axis.truncate();
        let mut items = Vec::new();
        self.solids.retain(|id, _| places.contains_key(id));
        let wire = order.shading == Shading::Wire;
        for o in &order.scene.objects {
            let (Some(d), Some(place)) = (o.mesh(), places.get(&o.id)) else {
                continue;
            };
            if !order.scene.is_shown(o.id) || !place.is_finite() {
                continue;
            }
            let mesh = &ev.get(order.scene, o.id, d).mesh;
            let angle = d.smooth_angle;
            let fresh = self
                .solids
                .get(&o.id)
                .is_some_and(|s| Arc::ptr_eq(&s.mesh, mesh) && s.angle == angle);
            let moved = |s: &mut Solid| s.follow(gpu, mesh, angle);
            if !fresh && !self.solids.get_mut(&o.id).is_some_and(moved) {
                self.solids.insert(o.id, Solid::new(gpu, mesh, angle));
            }
            let mut span = [Vec3::ZERO; 2];
            if let Some(s) = self.solids.get_mut(&o.id) {
                span = [s.low, s.share];
                if wire {
                    s.wire(gpu);
                }
            }
            let editing = order.cage.is_some_and(|c| c.id == o.id);
            let chosen = order.selected.contains(&o.id) && !editing;
            let active = order.selected.last() == Some(&o.id);
            let tint = match wire {
                true if chosen => light_of(order.colors.accent),
                true => light_of(order.colors.ink),
                false => [1.0; 4],
            };
            let at = push(*place, tint, span);
            if editing {
                // For the selected faces and for the lines.
                let [r, g, b] = order.colors.accent;
                push(*place, [r, g, b, 0.32], span);
                push(*place, [1.0; 4], span);
            }
            let value = if active { 1.0 } else { 0.5 };
            items.push(Item {
                id: o.id,
                offset: at,
                chosen: chosen.then(|| push(*place, [value; 4], span)),
                slots: d.slots.clone(),
                far: eye.distance_squared(place.w_axis.truncate()),
                mirrored: place.determinant() < 0.0,
            });
        }
        items.sort_by(|a, b| b.far.total_cmp(&a.far));
        if self.things.as_ref().is_none_or(|t| t.2 < bytes.len()) {
            let size = bytes.len().next_power_of_two();
            let b = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("things"),
                size: size as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("things"),
                layout: &gpu.thing,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &b,
                        offset: 0,
                        size: std::num::NonZeroU64::new(size_of::<Thing>() as u64),
                    }),
                }],
            });
            self.things = Some((b, group, size));
        }
        if let Some((b, ..)) = &self.things {
            gpu.queue.write_buffer(b, 0, &bytes);
        }
        (items, World { offset, stride })
    }

    /// Gets the materials that will be drawn ready.
    fn dress(&mut self, order: &Order<'_>, items: &[Item]) {
        if order.shading != Shading::Material {
            return;
        }
        let scene = order.scene;
        self.pictures.keep(|id| scene.image(id).is_some());
        self.dresses
            .retain(|id, _| id.is_none_or(|id| scene.material(id).is_some()));
        let mut want: Vec<Option<MaterialId>> = items
            .iter()
            .flat_map(|i| i.slots.iter().copied())
            .chain([None])
            .collect();
        want.sort_unstable();
        want.dedup();
        for id in want {
            let of = id.and_then(|i| scene.material(i)).cloned();
            let of = of.unwrap_or_default();
            let textures = [
                (of.base_texture, true),
                (of.rough_metal_texture, false),
                (of.normal_texture, false),
                (of.emission_texture, true),
                (of.occlusion_texture, false),
            ];
            let views = textures.map(|(t, color)| {
                let image = scene.image(t?.image)?;
                self.pictures.get(&self.gpu, image, color).cloned()
            });
            let has = [0, 1, 2, 3, 4].map(|i| views[i].is_some());
            let code = Code::new(&of);
            let shown: &[Shown] = code.as_ref().map_or(&[], |c| &c.pictures);
            let extra: Vec<_> = shown
                .iter()
                .map(|s| {
                    let image = scene.image(s.image)?;
                    self.pictures.get(&self.gpu, image, !s.data).cloned()
                })
                .collect();
            let there = has.into_iter().chain(extra.iter().map(Option::is_some));
            let pictures: Vec<bool> = there.collect();
            let fresh = self
                .dresses
                .get(&id)
                .is_some_and(|d| d.of == of && d.pictures == pictures);
            if fresh {
                continue;
            }
            let uniform = buffer(
                &self.gpu,
                bytemuck::bytes_of(&skin_of(&of, has)),
                BufferUsages::UNIFORM,
            );
            for (t, _) in textures {
                self.sampler(t);
            }
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }];
            for (i, (t, _)) in textures.iter().enumerate() {
                let i2 = i as u32 * 2;
                let view = views[i].as_ref().unwrap_or(&self.pictures.white);
                let Some(sampler) = self.samplers.get(&sampler_key(*t)) else {
                    return;
                };
                entries.push(wgpu::BindGroupEntry {
                    binding: 1 + i2,
                    resource: wgpu::BindingResource::TextureView(view),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 2 + i2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                });
            }
            let group = self
                .gpu
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("skin"),
                    layout: &self.gpu.skin,
                    entries: &entries,
                });
            let nodes = code.and_then(|c| self.program(&c, &extra));
            let dress = Dress {
                of,
                pictures,
                group,
                nodes,
            };
            self.dresses.insert(id, dress);
        }
    }

    /// What the shader needs to work the nodes of a material out.
    fn program(
        &mut self,
        code: &Code,
        views: &[Option<wgpu::TextureView>],
    ) -> Option<wgpu::BindGroup> {
        let shown: Vec<_> = (0..MAX_PICTURES)
            .map(|i| {
                code.pictures.get(i).map(|s| Texture {
                    wrap: s.wrap,
                    nearest: s.nearest,
                    ..Texture::default()
                })
            })
            .collect();
        for t in &shown {
            self.sampler(*t);
        }
        let words = bytemuck::cast_slice(&code.words);
        let words = buffer(&self.gpu, words, BufferUsages::STORAGE);
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: words.as_entire_binding(),
        }];
        for (i, t) in shown.iter().enumerate() {
            let view = views.get(i).and_then(Option::as_ref);
            entries.push(wgpu::BindGroupEntry {
                binding: 1 + i as u32,
                resource: wgpu::BindingResource::TextureView(view.unwrap_or(&self.pictures.white)),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: (1 + MAX_PICTURES + i) as u32,
                resource: wgpu::BindingResource::Sampler(self.samplers.get(&sampler_key(*t))?),
            });
        }
        let group = wgpu::BindGroupDescriptor {
            label: Some("nodes"),
            layout: self.gpu.nodes.as_ref()?,
            entries: &entries,
        };
        Some(self.gpu.device.create_bind_group(&group))
    }

    fn sampler(&mut self, t: Option<Texture>) {
        let key = sampler_key(t);
        let wrap = |w: u8| match w {
            1 => wgpu::AddressMode::ClampToEdge,
            2 => wgpu::AddressMode::MirrorRepeat,
            _ => wgpu::AddressMode::Repeat,
        };
        let filter = match key.2 {
            true => wgpu::FilterMode::Nearest,
            false => wgpu::FilterMode::Linear,
        };
        let device = &self.gpu.device;
        self.samplers.entry(key).or_insert_with(|| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("picture"),
                address_mode_u: wrap(key.0),
                address_mode_v: wrap(key.1),
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter: match key.2 {
                    true => wgpu::MipmapFilterMode::Nearest,
                    false => wgpu::MipmapFilterMode::Linear,
                },
                anisotropy_clamp: if key.2 { 1 } else { 8 },
                ..Default::default()
            })
        });
    }
}

struct World {
    offset: u32,
    stride: u32,
}

fn sampler_key(t: Option<Texture>) -> (u8, u8, bool) {
    let t = t.unwrap_or_default();
    let w = |w: Wrap| match w {
        Wrap::Repeat => 0,
        Wrap::Clamp => 1,
        Wrap::Mirror => 2,
    };
    (w(t.wrap[0]), w(t.wrap[1]), t.nearest)
}

fn is_clear(m: &Material) -> bool {
    m.transmission > 0.0 || (m.alpha_mode == AlphaMode::Blend)
}

/// How many metres of the inside of a thing the working view takes it to have: it does not measure
/// them, so what is tinted or cloudy looks about right for things of this size.
const ACROSS: f32 = 0.3;

fn skin_of(m: &Material, has: [bool; 5]) -> Skin {
    let bounce = ((m.ior - 1.0) / (m.ior + 1.0)).powi(2);
    let mut s = Skin::zeroed();
    // Glass lets the most through where it is not tinted by its own colour.
    let inside = m.inside();
    let deep = (-inside.absorb * ACROSS).exp();
    // A tint shows by covering more, as this view does not colour what is behind.
    let clear = (0.2 + 0.5 * (1.0 - deep.min_element())).max(1.0 - (-inside.cloud * ACROSS).exp());
    let covers = 1.0 + (clear - 1.0) * m.transmission.clamp(0.0, 1.0);
    let alpha = m.alpha * covers;
    s.base = f4(m.base_color * deep, alpha);
    s.deep = f4(deep, m.emission_strength);
    let has = has.map(|h| f32::from(u8::from(h)));
    s.more = [covers, m.nodes.depth, has[4], 0.0];
    let mode = match m.alpha_mode {
        _ if is_clear(m) => 2.0,
        AlphaMode::Mask(_) => 1.0,
        _ => 0.0,
    };
    s.emission = f4(m.emission * m.emission_strength, mode);
    s.rough = [m.roughness, m.metallic, bounce, m.normal_strength];
    s.coat = [m.coat, m.coat_roughness, 0.0, 0.0];
    s.sheen = f4(m.sheen, m.sheen_roughness);
    s.has = [has[0], has[1], has[2], has[3]];
    let all = [
        m.base_texture,
        m.rough_metal_texture,
        m.normal_texture,
        m.emission_texture,
        m.occlusion_texture,
    ];
    for (i, t) in all.into_iter().enumerate() {
        let t = t.unwrap_or_default();
        let (o, x, y) = (
            t.place(Vec2::ZERO),
            t.place(Vec2::X) - t.place(Vec2::ZERO),
            t.place(Vec2::Y) - t.place(Vec2::ZERO),
        );
        s.turn[i] = [x.x, y.x, x.y, y.y];
        s.shift[i] = [o.x, o.y, 0.0, 0.0];
    }
    if let AlphaMode::Mask(least) = m.alpha_mode {
        s.shift[0][2] = least;
    }
    s
}

fn lamps_of(scene: &Scene) -> Vec<Lamp> {
    let places = scene.matrices();
    let mut all: Vec<(f32, Lamp)> = Vec::new();
    for o in &scene.objects {
        let (ObjectKind::Light(l), Some(m)) = (&o.kind, places.get(&o.id)) else {
            continue;
        };
        if !scene.is_shown(o.id) || !m.is_finite() || !(l.power > 0.0 && l.power.is_finite()) {
            continue;
        }
        let at = m.w_axis.truncate();
        let ahead = m.transform_vector3(-Vec3::Z).normalize_or(-Vec3::Z);
        let (kind, wide, cone) = match l.kind {
            LightKind::Sun { angle } => (0.0, angle.to_radians().sin().powi(2) * 0.25, None),
            LightKind::Point { radius } => (1.0, radius * radius, None),
            LightKind::Spot {
                radius,
                angle,
                blend,
            } => {
                let half = (angle.to_radians() * 0.5).clamp(1e-3, std::f32::consts::PI);
                let inner = half * (1.0 - blend.clamp(0.0, 1.0));
                (1.0, radius * radius, Some((half.cos(), inner.cos())))
            }
            LightKind::Area { width, height } => (2.0, (width * height).abs(), None),
        };
        let (outer, inner) = cone.unwrap_or((2.0, 2.0));
        let lamp = Lamp {
            at: f4(at, kind),
            ahead: f4(ahead, wide),
            color: f4(l.color.max(Vec3::ZERO) * l.power, 1.0),
            cone: [outer, inner, 0.0, 0.0],
        };
        // A sun is as strong everywhere.
        all.push((if kind == 0.0 { f32::MAX } else { l.power }, lamp));
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.into_iter().map(|l| l.1).take(LAMPS).collect()
}

fn frame_of(order: &Order<'_>, size: [u32; 2]) -> Frame {
    let (v, w, c) = (order.view, &order.scene.world, &order.colors);
    let mut f = Frame::zeroed();
    f.to_clip = v.to_clip.to_cols_array_2d();
    f.from_clip = v.from_clip.to_cols_array_2d();
    let eye = v.place.w_axis.truncate();
    let axes = v.axes();
    f.eye = f4(eye, if v.flat { 1.0 } else { 0.0 });
    f.ahead = f4(v.ahead(), 0.0);
    f.right = f4(axes.x_axis, 0.0);
    f.up = f4(axes.y_axis, 0.0);
    let lamps = lamps_of(order.scene);
    f.size = [
        size[0] as f32,
        size[1] as f32,
        order.scale,
        lamps.len() as f32,
    ];
    for (to, l) in f.lamps.iter_mut().zip(lamps) {
        *to = l;
    }
    let sky = if w.kind == WorldKind::Flat { 0.0 } else { 1.0 };
    let film = order.scene.render.tone == ToneMap::Filmic;
    f.horizon = f4(w.horizon * w.strength, sky);
    f.zenith = f4(w.zenith * w.strength, order.scene.render.exposure);
    f.ground = f4(w.ground * w.strength, if film { 1.0 } else { 0.0 });
    f.accent = light_of(c.accent);
    f.grid = c.grid;
    f.clay = light_of(c.clay);
    f.axis_x = light_of(c.axis_x);
    f.axis_y = light_of(c.axis_y);
    // Ten large squares, more or less, in the height of what is seen where the grid is nearest to
    // the middle of the view.
    let n = order.plane[0].cross(order.plane[1]);
    let away = if v.flat {
        v.scale_at(eye) * v.size.y * 1.2
    } else {
        eye.dot(n).abs().max(0.05) * 2.0
    };
    let square = 10f32.powf((away.max(1e-3) * 0.5).log10().floor());
    f.plane_u = f4(order.plane[0], square);
    f.plane_v = f4(order.plane[1], 1.0);
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use relieve_mesh::ico_sphere;

    #[test]
    fn following_what_moved_is_the_same_as_starting_again() {
        let mut old = ico_sphere(1.0, 4);
        old.set_smooth(false, |f| f % 7 == 0);
        let mut live = Live::new(&old, 40.0);
        for step in 0..3u32 {
            let mut new = old.clone();
            new.map_positions(|i, p| {
                if i % 300 == 40 + step as usize {
                    p * 1.2
                } else {
                    p
                }
            });
            let runs = live.follow(&old, &new, 40.0);
            let whole = vertices_of(&new, 40.0);
            assert!(live.vertices == whole);
            // What is told to have changed is all that did, and not the whole of it.
            let was = vertices_of(&old, 40.0);
            for (i, (a, b)) in was.iter().zip(&whole).enumerate() {
                assert!(a == b || runs.iter().any(|r| r.contains(&i)), "{i}");
            }
            assert!(!runs.is_empty());
            old = new;
        }
        assert!(live.follow(&old, &old.clone(), 40.0).is_empty());
    }
}
