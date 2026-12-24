//! The motion guide a native shader pack with `[motion]` reads at `MOTION_BINDING`
//! (`horizon_shader_api::stages`, #16011): frame generation's object-motion pass, with what has
//! no last frame marked `w = 1`, and at depth 0 the sky's motion from the posed view.

use glam::{DVec3, Mat4};

use super::frame_gen::motion::ObjectMotion;

/// The current sky clip space back to a view ray, and last frame's sky projection.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SkyParams {
    inverse: [[f32; 4]; 4],
    previous: [[f32; 4]; 4],
}

pub(super) struct MotionGuide {
    pub(super) objects: ObjectMotion,
    sky: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    /// Last frame's unjittered view projection and camera, and its sky projection.
    previous: Option<(Mat4, DVec3, Mat4)>,
}

/// One frame's projections for `MotionGuide::draw`, relative to `camera`.
pub(super) struct GuideFrame<'a> {
    /// The world's depth and its size.
    pub depth: &'a wgpu::TextureView,
    pub size: [u32; 2],
    /// The world's projection with TAA's jitter, and without.
    pub jittered: Mat4,
    pub view_proj: Mat4,
    pub camera: DVec3,
    /// The sky's: the view with the bob and the spin and without the jitter, as the pack's
    /// sky rays are (`horizon_view_direction` reads `frame.projection_inverse`, posed).
    pub sky_view_proj: Mat4,
}

impl MotionGuide {
    pub(super) fn new(device: &wgpu::Device, atlas: &wgpu::TextureView) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Motion guide sky"),
            source: wgpu::ShaderSource::Wgsl(include_str!("motion_guide.wgsl").into()),
        });
        let sky = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Motion guide sky"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_sky"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_sky"),
                compilation_options: Default::default(),
                targets: &[Some(super::frame_gen::motion::FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            objects: ObjectMotion::new(device, Some(atlas.clone()), true),
            sky,
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Motion guide sky"),
                size: std::mem::size_of::<SkyParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            previous: None,
        }
    }

    /// The next frame has no last one: the sky and every entity write `w = 1`,
    /// as TAA starts again (`WorldPost::forget_history`).
    pub(super) fn forget(&mut self) {
        self.previous = None;
        self.objects.reset();
    }

    /// This frame's entity vertices (relative to `camera`) and their spans
    /// (`Frame::entity_motion`), matched to last frame's; a camera cut leaves none to match.
    pub(super) fn track(
        &mut self,
        entities: &[crate::mesher::Vertex],
        spans: &[(u32, u64)],
        camera: DVec3,
    ) {
        let cut = self
            .previous
            .is_some_and(|(_, last, _)| super::world_post::camera_cut(last, camera));
        if cut {
            self.forget();
        }
        self.objects.track(entities, spans, camera);
    }

    /// Draws the guide at the world's size: the tracked entities where the depth shows them,
    /// then the sky's motion where the depth is 0. Call `track` first, with the same camera.
    pub(super) fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        f: &GuideFrame<'_>,
    ) -> wgpu::TextureView {
        let current = f.view_proj.as_dmat4();
        let (previous, sky_previous) = match self.previous {
            Some((p, pc, sky)) => (
                super::world_post::reprojection(p.as_dmat4(), pc, current, f.camera).as_mat4()
                    * f.view_proj,
                sky,
            ),
            // Projects no ray: the sky has no last frame either (`w = 1`).
            None => (f.view_proj, Mat4::ZERO),
        };
        self.previous = Some((f.view_proj, f.camera, f.sky_view_proj));
        // shortcut: a mod's world warp is not followed here (flat world), pass the
        // warped motion when a warping mod meets a `[motion]` pack.
        self.objects.prepare(
            device,
            queue,
            f.size,
            f.jittered,
            f.view_proj,
            previous,
            [[0.0; 4]; 2],
            bytemuck::Zeroable::zeroed(),
        );
        let target = self.objects.draw(device, encoder, f.depth);
        let params = SkyParams {
            inverse: f.sky_view_proj.inverse().to_cols_array_2d(),
            previous: sky_previous.to_cols_array_2d(),
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Motion guide sky"),
            layout: &self.sky.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(f.depth),
                },
            ],
        });
        let attachments = [Some(wgpu::RenderPassColorAttachment {
            view: &target,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Motion guide sky"),
            color_attachments: &attachments,
            ..Default::default()
        });
        pass.set_pipeline(&self.sky);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        target
    }
}
