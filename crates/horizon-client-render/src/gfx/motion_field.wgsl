// The full motion field an upscaler backend reads (`motion_field.rs`): the motion guide's
// vector where it has one (an entity, z 1; nothing to match last frame, w 1; the sky, depth
// 0), elsewhere the camera's motion from the depth. xy: the top-left UV the surface had last
// frame less the one it has now, both without the jitter.

struct Params {
    // This frame's unjittered clip space to last frame's (`UpscaleFrame::reproject`).
    reproject: mat4x4<f32>,
    // xy: this frame's jitter in clip space.
    jitter: vec4<f32>,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var guide: texture_2d<f32>;
// A depth view bound as unfilterable float, as `frame_gen/motion.wgsl` reads it.
@group(0) @binding(2) var depth: texture_2d<f32>;

@vertex fn vs_field(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment fn fs_field(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let g = textureLoad(guide, p, 0);
    let d = textureLoad(depth, p, 0).r;
    if g.z > 0.5 || g.w > 0.5 || d == 0.0 {
        return g;
    }
    let uv = at.xy / vec2<f32>(textureDimensions(depth));
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0) - params.jitter.xy;
    let clip = params.reproject * vec4<f32>(ndc, d, 1.0);
    if clip.w <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let then = clip.xy / clip.w;
    return vec4<f32>((then - ndc) * vec2<f32>(0.5, -0.5), 0.0, 0.0);
}
