//! `screen.wgsl` with `screen_effects::Blend::Nausea`, read back from software Vulkan.
use crate::{
    hud::Rect,
    screen_effects::{ScreenEffects, ScreenInputs, ScreenVertex},
};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

const SIZE: u32 = 64;
/// The texture: a white ring around black, so only the unscaled swirl reaches the edge.
const TEXELS: u32 = 6;

/// The pixels of a grey frame after Nausea's swirl of `strength`.
fn draw(device: &wgpu::Device, queue: &wgpu::Queue, strength: f32) -> Vec<u8> {
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let size = |side| wgpu::Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: 1,
    };
    let descriptor = |side, usage| wgpu::TextureDescriptor {
        label: None,
        size: size(side),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    };
    let texels: Vec<u8> = (0..TEXELS * TEXELS)
        .flat_map(|i| {
            let inner = 1..TEXELS - 1;
            let value = if inner.contains(&(i % TEXELS)) && inner.contains(&(i / TEXELS)) {
                0
            } else {
                255
            };
            [value, value, value, 255]
        })
        .collect();
    let atlas = device.create_texture_with_data(
        queue,
        &descriptor(TEXELS, wgpu::TextureUsages::TEXTURE_BINDING),
        wgpu::util::TextureDataOrder::LayerMajor,
        &texels,
    );
    let sprites = HashMap::from([(
        "misc/nausea".to_owned(),
        Rect {
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
            w: TEXELS,
            h: TEXELS,
        },
    )]);
    let overlays = crate::hud_overlays::confusion_overlay(SIZE as i32, SIZE as i32, strength);
    let quads = ScreenEffects::default().build(&ScreenInputs {
        sprites: &sprites,
        flags: &HashMap::new(),
        aspect: 1.0,
        partial: 0.0,
        block_overlay: None,
        water: None,
        on_fire: false,
        fire_lower: 0.0,
        gui_overlays: &overlays,
        custom: [&[]; 3],
    });
    let [quad] = quads.as_slice() else {
        panic!("one swirl quad, not {}", quads.len());
    };
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(include_str!("../screen.wgsl").into()),
    });
    let attributes = wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x2,2=>Float32x4,3=>Float32x4];
    // The vertex stage reads the atlas's size too.
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_screen"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<ScreenVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_screen"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(quad.blend.state()),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(
                    &atlas.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(
                    &device.create_sampler(&Default::default()),
                ),
            },
        ],
    });
    let buffer = |contents, usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let vertices = buffer(
        bytemuck::cast_slice(&quad.vertices),
        wgpu::BufferUsages::VERTEX,
    );
    let indices = buffer(
        bytemuck::cast_slice(&[0u32, 1, 2, 0, 2, 3]),
        wgpu::BufferUsages::INDEX,
    );
    let color = device.create_texture(&descriptor(
        SIZE,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    ));
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(SIZE * SIZE * 4),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let view = color.create_view(&Default::default());
        let grey = 100.0 / 255.0;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: grey,
                        g: grey,
                        b: grey,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..6, 0, 0..1);
    }
    encoder.copy_texture_to_buffer(
        color.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE * 4),
                rows_per_image: Some(SIZE),
            },
        },
        color.size(),
    );
    queue.submit([encoder.finish()]);
    read.slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    read.slice(..).get_mapped_range().unwrap().to_vec()
}

#[test]
fn nausea_swirl_adds_its_colour_and_shrinks_as_it_strengthens() {
    let _gpu = crate::gfx::test_gpu::lock();
    let Some((_, device, queue)) = crate::gfx::test_gpu::optional_device() else {
        return;
    };
    let at = |pixels: &[u8], x: u32, y: u32| {
        let i = ((y * SIZE + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    // Strength 1: size 1, colour (51, 102, 51) added where the texture is white.
    let full = draw(&device, &queue, 1.0);
    assert_eq!(at(&full, 0, 0), [151, 202, 151, 255]);
    assert_eq!(at(&full, SIZE / 2, SIZE / 2), [100, 100, 100, 255]);
    // Strength 0.5: size 1.5, so the white ring is off the screen.
    let half = draw(&device, &queue, 0.5);
    assert_eq!(at(&half, 0, 0), [100, 100, 100, 255]);
}
