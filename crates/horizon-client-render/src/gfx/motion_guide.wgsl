// The sky's motion in the motion guide (`motion_guide.rs`): where the world's depth is 0, the
// top-left UV a view ray had last frame less the one it has now, w 1 behind last frame's view
// or without a last frame.

struct Params {
    // This frame's sky clip space to its camera-relative space.
    inverse: mat4x4<f32>,
    // Last frame's camera-relative space to its sky clip space.
    previous: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> params: Params;
// A depth view bound as unfilterable float, as `frame_gen/motion.wgsl` reads it.
@group(0) @binding(1) var depth: texture_2d<f32>;

@vertex fn vs_sky(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment fn fs_sky(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    if textureLoad(depth, vec2<i32>(at.xy), 0).r != 0.0 {
        discard;
    }
    let uv = at.xy / vec2<f32>(textureDimensions(depth));
    // The ray's direction as `horizon_view_direction` forms it: the bob's translation cancels.
    let far = params.inverse * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    let depth_axis = params.inverse[2];
    let ray = far.xyz * depth_axis.w - depth_axis.xyz * far.w;
    let clip = params.previous * vec4<f32>(ray, 0.0);
    if clip.w <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let then = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
    return vec4<f32>(then - uv, 0.0, 0.0);
}
