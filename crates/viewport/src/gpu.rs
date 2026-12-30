// SPDX-License-Identifier: MIT OR Apache-2.0
//! What does not change from one picture to the next: the shader and how it is run.

use bytemuck::{Pod, Zeroable};
use relieve_scene::nodes::{op, MAX_PICTURES};
use wgpu::{
    BindGroupLayout, BindingType, BlendState, BufferBindingType, ColorTargetState, CompareFunction,
    PrimitiveTopology, ShaderStages, TextureFormat, VertexAttribute, VertexBufferLayout,
    VertexFormat, VertexStepMode,
};

pub(crate) const COLOR: TextureFormat = TextureFormat::Rgba8Unorm;
pub(crate) const DEPTH: TextureFormat = TextureFormat::Depth32Float;
pub(crate) const MASK: TextureFormat = TextureFormat::R8Unorm;
/// Samples per pixel. Every GPU can do four.
pub(crate) const SAMPLES: u32 = 4;
pub(crate) const LAMPS: usize = 16;

type F4 = [f32; 4];

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub(crate) struct Lamp {
    pub at: F4,
    pub ahead: F4,
    pub color: F4,
    pub cone: F4,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Frame {
    pub to_clip: [F4; 4],
    pub from_clip: [F4; 4],
    pub eye: F4,
    pub ahead: F4,
    pub right: F4,
    pub up: F4,
    pub size: F4,
    pub horizon: F4,
    pub zenith: F4,
    pub ground: F4,
    pub accent: F4,
    pub grid: F4,
    pub clay: F4,
    pub axis_x: F4,
    pub axis_y: F4,
    pub plane_u: F4,
    pub plane_v: F4,
    pub lamps: [Lamp; LAMPS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Thing {
    pub place: [F4; 4],
    pub normal: [F4; 4],
    pub tint: F4,
    pub low: F4,
    pub share: F4,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct Skin {
    pub base: F4,
    pub emission: F4,
    pub rough: F4,
    pub coat: F4,
    pub sheen: F4,
    pub has: F4,
    pub turn: [F4; 5],
    pub shift: [F4; 5],
    pub deep: F4,
    pub more: F4,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct Vertex {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

pub(crate) struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub frame: BindGroupLayout,
    pub thing: BindGroupLayout,
    pub skin: BindGroupLayout,
    /// None where the GPU cannot work nodes out.
    pub nodes: Option<BindGroupLayout>,
    pub chosen: BindGroupLayout,
    pub clay: wgpu::RenderPipeline,
    /// Without nodes, and with them.
    pub material: [wgpu::RenderPipeline; 2],
    /// The far side and the near one, without nodes and with them.
    pub glass: [[wgpu::RenderPipeline; 2]; 2],
    pub flat: wgpu::RenderPipeline,
    pub ink: wgpu::RenderPipeline,
    /// Over everything.
    pub ink_through: wgpu::RenderPipeline,
    pub grid: wgpu::RenderPipeline,
    /// The picture around the scene, behind everything.
    pub sky: wgpu::RenderPipeline,
    pub mask: wgpu::RenderPipeline,
    pub outline: wgpu::RenderPipeline,
}

/// The shader, with the names of the steps of nodes.
fn source() -> String {
    let mut s = String::from(include_str!("shader.wgsl"));
    for (name, n) in op::ALL {
        s += &format!("const OP_{name} = {n}u;\n");
    }
    s + include_str!("nodes.wgsl")
}

fn attributes(list: &[(VertexFormat, u64)]) -> Vec<VertexAttribute> {
    let one = |(i, (format, offset)): (usize, &(VertexFormat, u64))| VertexAttribute {
        format: *format,
        offset: *offset,
        shader_location: i as u32,
    };
    list.iter().enumerate().map(one).collect()
}

/// How a pipeline differs from the others.
struct Kind<'a> {
    name: &'a str,
    vertex: &'a str,
    fragment: &'a str,
    groups: &'a [Option<&'a BindGroupLayout>],
    buffer: Option<VertexBufferLayout<'a>>,
    strip: bool,
    format: TextureFormat,
    blend: bool,
    /// The sides it leaves out.
    cull: Option<wgpu::Face>,
    /// Whether it writes to the depth, and what passes; `None` when there is no depth.
    depth: Option<(bool, CompareFunction)>,
}

impl Gpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Gpu {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let uniform = |binding, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::VERTEX_FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform,
                has_dynamic_offset: dynamic,
                min_binding_size: None,
            },
            count: None,
        };
        let texture = |binding, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let group = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let mut soft = texture(2, true);
        if let BindingType::Texture { view_dimension, .. } = &mut soft.ty {
            *view_dimension = wgpu::TextureViewDimension::D2Array;
        }
        let frame = group(
            "frame",
            &[uniform(0, false), texture(1, true), soft, sampler(3)],
        );
        let thing = group("thing", &[uniform(0, true)]);
        let mut entries = vec![uniform(0, false)];
        for i in 0..5 {
            entries.push(texture(1 + i * 2, true));
            entries.push(sampler(2 + i * 2));
        }
        let skin = group("skin", &entries);
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        let many = MAX_PICTURES as u32;
        entries.extend((0..many).map(|i| texture(1 + i, true)));
        entries.extend((0..many).map(|i| sampler(1 + many + i)));
        // The steps of nodes are read from a storage buffer, which the oldest GPUs that wgpu runs
        // on do not have. There, materials made with nodes are drawn by their plain numbers.
        let worked = device.limits().max_storage_buffers_per_shader_stage > 0;
        let nodes = worked.then(|| group("nodes", &entries));
        let chosen = group("chosen", &[texture(0, false)]);

        let full = attributes(&[
            (VertexFormat::Float32x3, 0),
            (VertexFormat::Float32x3, 12),
            (VertexFormat::Float32x2, 24),
        ]);
        let vertices = VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &full,
        };
        let only = attributes(&[(VertexFormat::Float32x3, 0)]);
        let points = VertexBufferLayout {
            array_stride: 12,
            step_mode: VertexStepMode::Vertex,
            attributes: &only,
        };
        let ends = attributes(&[
            (VertexFormat::Float32x3, 0),
            (VertexFormat::Float32, 12),
            (VertexFormat::Float32x3, 16),
            (VertexFormat::Unorm8x4, 28),
        ]);
        let capsules = VertexBufferLayout {
            array_stride: size_of::<crate::Capsule>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &ends,
        };

        let make = |k: Kind<'_>| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(k.name),
                bind_group_layouts: k.groups,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(k.name),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(k.vertex),
                    compilation_options: Default::default(),
                    buffers: k.buffer.map(Some).as_slice(),
                },
                primitive: wgpu::PrimitiveState {
                    topology: if k.strip {
                        PrimitiveTopology::TriangleStrip
                    } else {
                        PrimitiveTopology::TriangleList
                    },
                    cull_mode: k.cull,
                    ..Default::default()
                },
                depth_stencil: k.depth.map(|(write, compare)| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: if k.depth.is_some() { SAMPLES } else { 1 },
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(k.fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format: k.format,
                        blend: k.blend.then_some(BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (f, t, s) = (Some(&frame), Some(&thing), Some(&skin));
        let plain: (&str, &[_]) = ("material", &[f, t, s]);
        let with_nodes = [f, t, s, nodes.as_ref()];
        let looks: [(&str, &[_]); 2] = match nodes {
            Some(_) => [plain, ("material_nodes", &with_nodes)],
            None => [plain, plain],
        };
        // Nearer is greater.
        let (solid, over) = (
            Some((true, CompareFunction::GreaterEqual)),
            Some((false, CompareFunction::GreaterEqual)),
        );
        let base = |name, vertex, fragment| Kind {
            name,
            vertex,
            fragment,
            groups: &[],
            buffer: None,
            strip: false,
            format: COLOR,
            blend: false,
            cull: None,
            depth: solid,
        };
        let clay = make(Kind {
            groups: &[f, t],
            buffer: Some(vertices.clone()),
            ..base("clay", "surface", "clay")
        });
        let material = looks.map(|(name, groups)| {
            make(Kind {
                groups,
                buffer: Some(vertices.clone()),
                ..base("material", "surface", name)
            })
        });
        // The far side of a thing first, so that its near side lies over it.
        let glass = looks.map(|(name, groups)| {
            [wgpu::Face::Front, wgpu::Face::Back].map(|side| {
                make(Kind {
                    groups,
                    buffer: Some(vertices.clone()),
                    blend: true,
                    cull: Some(side),
                    depth: over,
                    ..base("glass", "surface", name)
                })
            })
        });
        let flat = make(Kind {
            groups: &[f, t],
            buffer: Some(points),
            blend: true,
            depth: over,
            ..base("flat", "flat_surface", "flat_color")
        });
        let ink = make(Kind {
            groups: &[f, t],
            buffer: Some(capsules.clone()),
            strip: true,
            blend: true,
            depth: over,
            ..base("ink", "capsule", "ink")
        });
        let ink_through = make(Kind {
            groups: &[f, t],
            buffer: Some(capsules),
            strip: true,
            blend: true,
            depth: Some((false, CompareFunction::Always)),
            ..base("ink through", "capsule", "ink")
        });
        let grid = make(Kind {
            groups: &[f],
            strip: true,
            blend: true,
            depth: over,
            ..base("grid", "floor_", "grid")
        });
        let sky = make(Kind {
            groups: &[f],
            depth: over,
            ..base("sky", "whole", "sky")
        });
        let mask = make(Kind {
            groups: &[f, t],
            buffer: Some(vertices),
            format: MASK,
            depth: None,
            ..base("mask", "surface", "mask")
        });
        let outline = make(Kind {
            groups: &[f, Some(&chosen)],
            blend: true,
            depth: None,
            ..base("outline", "whole", "outline")
        });
        Gpu {
            clay,
            material,
            glass,
            flat,
            ink,
            ink_through,
            grid,
            sky,
            mask,
            outline,
            frame,
            thing,
            skin,
            nodes,
            chosen,
            device,
            queue,
        }
    }
}
