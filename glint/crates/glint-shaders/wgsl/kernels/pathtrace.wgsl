// kernels/pathtrace.wgsl
// M1 megakernel path tracer (wavefront split arrives in M2): one invocation =
// one pixel of one tile = one progressive sample.
//
// Estimator: unidirectional path tracing with cosine-weighted diffuse
// sampling (f·cosθ/pdf = albedo) and Russian roulette. Emission is counted
// when a path hits an emitter's front side; escaping rays collect the
// constant environment. No NEE yet (M2), so light sampling relies on BSDF
// sampling alone.
//
// Inputs:  see common/trace.wgsl, plus @binding(6) accum.
// Outputs: accum[pixel] = (frame_index == 0 ? 0 : accum[pixel]) + (L, 1).
//          rgb = sum of radiance samples, a = sample count.
// Invariants: each invocation writes only its own pixel; the dispatch covers
// at most one tile (bounded work per submission).

#include "common/rng.wgsl"
#include "common/trace.wgsl"

@group(0) @binding(6) var<storage, read_write> accum: array<vec4<f32>>;

const PI: f32 = 3.14159265358979;
const RAY_EPS: f32 = 1e-4;
const RR_MIN_PROB: f32 = 0.05;

// Orthonormal basis from a unit normal (Duff et al., JCGT 2017).
fn cosine_sample_hemisphere(n: vec3<f32>, u1: f32, u2: f32) -> vec3<f32> {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    let t = vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    let bt = vec3<f32>(b, s + n.y * n.y * a, -n.y);
    let r = sqrt(u1);
    let phi = 2.0 * PI * u2;
    let local = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(max(0.0, 1.0 - u1)));
    return normalize(t * local.x + bt * local.y + n * local.z);
}

@compute @workgroup_size(IMAGE_WORKGROUP_SIZE, IMAGE_WORKGROUP_SIZE)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.tile_w || gid.y >= params.tile_h) {
        return;
    }
    let px = params.tile_x + gid.x;
    let py = params.tile_y + gid.y;
    if (px >= params.width || py >= params.height) {
        return;
    }
    let pixel = py * params.width + px;
    var rng = rng_init(pixel, params.frame_index, params.seed);

    // Camera ray through a jittered point in the pixel (box reconstruction filter).
    let jx = rng_next(&rng);
    let jy = rng_next(&rng);
    let ndc = vec2<f32>(
        (f32(px) + jx) / f32(params.width) * 2.0 - 1.0,
        1.0 - (f32(py) + jy) / f32(params.height) * 2.0,
    );
    var dir = normalize(
        camera.forward
        + camera.right * (ndc.x * camera.aspect * camera.tan_half_fov)
        + camera.up * (ndc.y * camera.tan_half_fov),
    );
    var org = camera.origin;

    var throughput = vec3<f32>(1.0);
    var radiance = vec3<f32>(0.0);
    for (var bounce = 0u; bounce <= params.max_bounces; bounce++) {
        let hit = intersect_scene(org, dir);
        if (hit.kind == KIND_MISS) {
            radiance += throughput * params.env;
            break;
        }
        let p = org + dir * hit.t;
        var n = hit_normal(hit, p);
        let mat = materials[hit.material];
        let front = dot(n, dir) < 0.0;
        if (front) {
            radiance += throughput * mat.emission;
        } else {
            n = -n; // scatter on whichever side was hit
        }
        if (bounce == params.max_bounces) {
            break;
        }

        throughput *= mat.albedo;
        let peak = max(throughput.x, max(throughput.y, throughput.z));
        if (peak <= 0.0) {
            break;
        }
        if (bounce >= params.rr_start_bounce) {
            let q = clamp(peak, RR_MIN_PROB, 1.0);
            if (rng_next(&rng) >= q) {
                break;
            }
            throughput /= q;
        }

        let u1 = rng_next(&rng);
        let u2 = rng_next(&rng);
        dir = cosine_sample_hemisphere(n, u1, u2);
        org = p + n * RAY_EPS;
    }

    var acc = accum[pixel];
    if (params.frame_index == 0u) {
        acc = vec4<f32>(0.0);
    }
    // Drop non-finite samples rather than poisoning the pixel forever.
    if (all(radiance == radiance)) {
        acc += vec4<f32>(radiance, 1.0);
    } else {
        acc += vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    accum[pixel] = acc;
}
