//! Shader effects on the GPU, for the visualizer and the background: they run one
//! after another over what was drawn, each reading the result before it from a
//! texture, and the last result goes onto the window (`present.wgsl`).
//!
//! Without effects, nothing here runs: what's drawn goes onto the window directly.
//!
//! Each renderer (the background's, the visualizer's) has one [`Pipelines`], and
//! each picture it draws has a [`Stack`].

use crate::shaders::Compiled;
use iced::futures::FutureExt;
use iced::wgpu;
use iced::wgpu::util::DeviceExt;
use std::collections::HashMap;

/// The textures' format. Colors in them are premultiplied by their alpha.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// An effect to run: its shader, and its `settings` uniform.
#[derive(Clone, Debug)]
pub struct Pass {
    pub shader: Compiled,
    pub settings: Vec<u8>,
}

/// What a renderer's effects share: their pipelines, and the pass that puts the
/// result onto the window.
pub struct Pipelines {
    layout: wgpu::PipelineLayout,
    vertex: &'static str,
    label: &'static str,
    /// By shader id: the pipeline (`None`: it didn't build), and whether this frame
    /// used it.
    built: HashMap<u64, (Option<wgpu::RenderPipeline>, bool)>,
    present: Present,
}

impl Pipelines {
    /// For effects with these bindings, whose prelude's vertex shader is `vertex`,
    /// with the result going onto a target of `format`. `srgb`: whether the colors
    /// need converting for it on the way (not when what the effects started from
    /// was already right for it).
    pub fn new(
        device: &wgpu::Device,
        bindings: &wgpu::BindGroupLayout,
        vertex: &'static str,
        label: &'static str,
        format: wgpu::TextureFormat,
        srgb: bool,
    ) -> Self {
        Self {
            layout: device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[bindings],
                push_constant_ranges: &[],
            }),
            vertex,
            label,
            built: HashMap::new(),
            present: Present::new(device, format, srgb),
        }
    }

    /// The pipeline for `shader`, built the first time it's seen. Shaders are
    /// checked before they get here, but an error the GPU still finds is caught
    /// (not fatal); the effect is left out then.
    fn build(&mut self, device: &wgpu::Device, shader: &Compiled) -> Option<u64> {
        let (layout, vertex, label) = (&self.layout, self.vertex, self.label);
        let entry = self.built.entry(shader.id).or_insert_with(|| {
            device.push_error_scope(wgpu::ErrorFilter::Validation);
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(shader.source.as_ref().into()),
            });
            let built = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("undavi_fs_effect"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            });
            match device.pop_error_scope().now_or_never().flatten() {
                None => (Some(built), true),
                Some(e) => {
                    eprintln!("undavi: effect shader failed on the GPU: {e}");
                    (None, true)
                }
            }
        });
        entry.1 = true;
        entry.0.is_some().then_some(shader.id)
    }

    fn get(&self, id: u64) -> Option<&wgpu::RenderPipeline> {
        self.built.get(&id).and_then(|(p, _)| p.as_ref())
    }

    /// Let go of the pipelines this frame didn't use.
    pub fn trim(&mut self) {
        self.built.retain(|_, (_, used)| std::mem::take(used));
    }
}

/// One picture's effects: the textures they take turns with, each one's settings
/// and bind group, and what puts the result onto the window. [`Stack::prepare`]
/// sets them up each frame, and [`Stack::render`] runs them.
#[derive(Default)]
pub struct Stack {
    chain: Option<Chain>,
    settings: Vec<(wgpu::Buffer, u64)>,
    /// Each effect that built: its pipeline's id, and its bind group.
    runs: Vec<(u64, wgpu::BindGroup)>,
    present: Option<wgpu::BindGroup>,
    /// Where the picture is on the window (physical px: x, y, width, height).
    bounds: [f32; 4],
}

impl Stack {
    /// Set up `passes` for this frame, for a picture at `bounds` (physical px: x, y,
    /// width, height). `bind` makes an effect's bind group from its settings buffer
    /// and the texture it reads. Without passes, there's nothing to run.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &mut Pipelines,
        passes: &[Pass],
        bounds: [f32; 4],
        bind: impl Fn(&wgpu::Buffer, &wgpu::TextureView) -> wgpu::BindGroup,
    ) {
        self.runs.clear();
        self.present = None;
        if passes.is_empty() {
            return;
        }
        self.bounds = bounds;
        let chain = Chain::fit(&mut self.chain, device, pixels(bounds));
        settings(device, queue, &mut self.settings, passes);
        // Effect k reads texture k (in the order of the ones that built).
        for (pass, (settings, _)) in passes.iter().zip(&self.settings) {
            let Some(id) = pipelines.build(device, &pass.shader) else {
                continue;
            };
            let image = chain.view(self.runs.len());
            self.runs.push((id, bind(settings, image)));
        }
        let result = chain.view(self.runs.len());
        self.present = Some(pipelines.present.bind(device, result));
    }

    /// Whether [`Stack::prepare`] set up effects to run this frame.
    pub fn active(&self) -> bool {
        self.present.is_some()
    }

    /// Run the effects and put the result onto `target`, inside `clip`. `first` (a
    /// pipeline drawing in [`FORMAT`], and its bind group) draws what they start
    /// from; without it, they start from nothing.
    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipelines: &Pipelines,
        first: Option<(&wgpu::RenderPipeline, &wgpu::BindGroup)>,
        target: &wgpu::TextureView,
        clip: &iced::Rectangle<u32>,
    ) {
        let (Some(chain), Some(present)) = (&self.chain, &self.present) else {
            return;
        };
        draw(encoder, chain.view(0), first);
        for (i, (id, bind)) in self.runs.iter().enumerate() {
            // (Only effects that built are in `runs`.)
            let pipeline = pipelines.get(*id);
            draw(encoder, chain.view(i + 1), pipeline.map(|p| (p, bind)));
        }
        (pipelines.present).render(encoder, target, present, self.bounds, clip);
    }
}

/// The two textures effects take turns with, at one size: the first gets what was
/// drawn, then effect `i` reads `view(i)` and writes `view(i + 1)`.
struct Chain {
    size: (u32, u32),
    views: [wgpu::TextureView; 2],
}

impl Chain {
    /// `chain`, made again for `size` pixels if it isn't for them.
    fn fit<'c>(chain: &'c mut Option<Chain>, device: &wgpu::Device, size: (u32, u32)) -> &'c Chain {
        if chain.as_ref().is_some_and(|c| c.size != size) {
            *chain = None;
        }
        chain.get_or_insert_with(|| Chain::new(device, size))
    }

    fn new(device: &wgpu::Device, size: (u32, u32)) -> Chain {
        let texture = || {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("undavi effects"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Chain {
            size,
            views: [texture(), texture()],
        }
    }

    fn view(&self, i: usize) -> &wgpu::TextureView {
        &self.views[i % 2]
    }
}

/// A uniform buffer for each effect's settings, as big as they are, with this
/// frame's values.
fn settings(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffers: &mut Vec<(wgpu::Buffer, u64)>,
    passes: &[Pass],
) {
    buffers.truncate(passes.len());
    for (i, pass) in passes.iter().enumerate() {
        let size = (pass.settings.len() as u64).max(16);
        if buffers.get(i).is_none_or(|(_, s)| *s != size) {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("undavi effect settings"),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if i < buffers.len() {
                buffers[i] = (buffer, size);
            } else {
                buffers.push((buffer, size));
            }
        }
        if !pass.settings.is_empty() {
            queue.write_buffer(&buffers[i].0, 0, &pass.settings);
        }
    }
}

/// Clear `view`, then draw one triangle over all of it `with` a pipeline and its
/// bind group.
fn draw(
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    with: Option<(&wgpu::RenderPipeline, &wgpu::BindGroup)>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("undavi effect"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    if let Some((pipeline, bind)) = with {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Puts the result onto the window (premultiplied, so a see-through visualizer
/// blends over what's under it).
struct Present {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// `present.wgsl`'s uniform: whether the colors need converting for an sRGB
    /// target.
    uniforms: wgpu::Buffer,
}

impl Present {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, srgb: bool) -> Self {
        let flag = [f32::from(u8::from(srgb)), 0.0, 0.0, 0.0];
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("undavi present"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("undavi present"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../assets/shaders/present.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("undavi present"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let premultiplied = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("undavi present"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: premultiplied,
                        alpha: premultiplied,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        Self {
            pipeline,
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("undavi present"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            uniforms: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("undavi present"),
                contents: &flag.map(f32::to_ne_bytes).concat(),
                usage: wgpu::BufferUsages::UNIFORM,
            }),
        }
    }

    /// What puts `result` onto the window.
    fn bind(&self, device: &wgpu::Device, result: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("undavi present"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(result),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    /// Draw the result onto `target`, over `bounds` (physical px: x, y, width,
    /// height), inside `clip`.
    fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        bind: &wgpu::BindGroup,
        bounds: [f32; 4],
        clip: &iced::Rectangle<u32>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("undavi present"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        let [x, y, w, h] = bounds;
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        pass.set_scissor_rect(clip.x, clip.y, clip.width, clip.height);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// The size in pixels of an area of `bounds` (physical px), at least 1×1.
fn pixels(bounds: [f32; 4]) -> (u32, u32) {
    (
        (bounds[2].round() as u32).max(1),
        (bounds[3].round() as u32).max(1),
    )
}
