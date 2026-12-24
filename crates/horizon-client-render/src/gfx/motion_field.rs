//! The per-pixel motion an upscaler backend reads (`UpscaleFrame::motion_field`, #16526): the motion
//! guide (`motion_guide`) where it has a vector, the camera's motion from the depth elsewhere.
//! Rgba16Float at the world's size: xy the top-left UV a surface had last frame less the one it
//! has now, without the jitter (a backend scales by the render size and flips y as it needs);
//! z 1 on an entity; w 1 where nothing matches last frame.

pub(super) const FORMAT: wgpu::TextureFormat = super::frame_gen::motion::FORMAT;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    reproject: [[f32; 4]; 4],
    jitter: [f32; 4],
}

/// What one frame's field is made from: the `guide` and the `depth` at `size`, `reproject`
/// (this frame's unjittered clip space to last frame's) and `jitter` (clip space).
pub(super) struct Inputs<'a> {
    pub guide: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub size: [u32; 2],
    pub reproject: [[f32; 4]; 4],
    pub jitter: [f32; 2],
}

pub(super) struct MotionField {
    pipeline: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    target: Option<([u32; 2], wgpu::TextureView)>,
}

impl MotionField {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Motion field"),
            source: wgpu::ShaderSource::Wgsl(include_str!("motion_field.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Motion field"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_field"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_field"),
                compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Motion field"),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            target: None,
        }
    }

    /// Writes this frame's field.
    pub(super) fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        Inputs {
            guide,
            depth,
            size,
            reproject,
            jitter,
        }: Inputs<'_>,
    ) -> wgpu::TextureView {
        if self.target.as_ref().is_none_or(|(s, _)| *s != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Motion field"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            self.target = Some((size, texture.create_view(&Default::default())));
        }
        let target = self.target.as_ref().map(|(_, v)| v.clone()).unwrap();
        let params = Params {
            reproject,
            jitter: [jitter[0], jitter[1], 0.0, 0.0],
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Motion field"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(guide),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
            ],
        });
        let attachments = [Some(wgpu::RenderPassColorAttachment {
            view: &target,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Motion field"),
            color_attachments: &attachments,
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        target
    }
}
