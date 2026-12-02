// kernels/aov.wgsl
// M5 auxiliary buffers: one primary-visibility ray per pixel (pixel centre, no jitter, so the
// guides align with the accumulation grid). Per pixel it writes
//   aov_albedo[i] = (albedo.rgb, 1 on a hit, 0 on a miss)
//   aov_normal[i] = (shading normal.xyz, hit distance; 1e4 on a miss)
// The accumulation buffer is not touched. Guides follow Schied et al. 2017 (SVGF, §3).
// Inputs: common/trace.wgsl bindings 0..5, 8..12, 14, 16 (scene, textures, sampler);
//         @6 aov_albedo and @7 aov_normal (read-write).

#include "common/trace.wgsl"

@group(0) @binding(6) var<storage, read_write> aov_albedo: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> aov_normal: array<vec4<f32>>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.width || gid.y >= params.height) {
        return;
    }
    let pixel = gid.y * params.width + gid.x;
    let ndc = vec2<f32>(
        (f32(gid.x) + 0.5) / f32(params.width) * 2.0 - 1.0,
        1.0 - (f32(gid.y) + 0.5) / f32(params.height) * 2.0,
    );
    let dir = normalize(
        camera.forward
        + camera.right * (ndc.x * camera.aspect * camera.tan_half_fov)
        + camera.up * (ndc.y * camera.tan_half_fov),
    );
    let hit = intersect_scene(camera.origin, dir, T_MAX);
    if (hit.kind == KIND_MISS) {
        aov_albedo[pixel] = vec4<f32>(0.0);
        aov_normal[pixel] = vec4<f32>(0.0, 0.0, 1.0, 1e4);
        return;
    }
    let p = camera.origin + dir * hit.t;
    let ng = hit_normal(hit, p);
    let lod = texture_lod(hit, p, ng, dir);
    let mat = material_at(hit, p, lod);
    aov_albedo[pixel] = vec4<f32>(mat.albedo, 1.0);
    aov_normal[pixel] = vec4<f32>(shading_normal(hit, p, ng), hit.t);
}
