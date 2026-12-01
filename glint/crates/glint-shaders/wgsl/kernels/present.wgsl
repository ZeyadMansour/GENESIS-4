// kernels/present.wgsl
// Resolve + present: fullscreen triangle that reads the accumulation buffer,
// divides by sample count, tone maps (clamp for M0; AgX/ACES in M2/M3) and
// encodes for display.
// Inputs:  @binding(0) FrameUniforms, @binding(1) accum (read-only)
// Outputs: colour attachment. If the target format is *-srgb, the hardware
//          encodes; define OUTPUT_LINEAR_TO_SRGB when presenting to a UNORM
//          (non-sRGB) surface such as the browser canvas.
// Invariant: never writes the accumulation buffer (ground truth stays clean).

#include "common/frame.wgsl"
#include "common/color.wgsl"

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<storage, read> accum: array<vec4<f32>>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    // Single oversized triangle covering the viewport.
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2<f32>(uv.x, 1.0 - uv.y);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let px = min(vec2<u32>(in.uv * vec2<f32>(f32(frame.width), f32(frame.height))),
                 vec2<u32>(frame.width - 1u, frame.height - 1u));
    let acc = accum[px.y * frame.width + px.x];
    var rgb = clamp(acc.rgb / max(acc.a, 1.0), vec3<f32>(0.0), vec3<f32>(1.0));
#ifdef OUTPUT_LINEAR_TO_SRGB
    rgb = linear_to_srgb(rgb);
#endif
    return vec4<f32>(rgb, 1.0);
}
