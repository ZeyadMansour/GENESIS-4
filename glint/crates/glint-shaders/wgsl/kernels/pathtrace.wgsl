// kernels/pathtrace.wgsl
// M2 path tracer: unidirectional path tracing with next-event estimation (NEE)
// to area emitters, multiple importance sampling (power heuristic) against
// BSDF sampling, principled GGX/Lambert BSDF (common/bsdf.wgsl) and Russian
// roulette. One invocation = one pixel of one tile = one progressive sample.
//
// Estimator. At each non-emitting vertex with BSDF f and incident light Le
// sampled uniformly by area over all emitters (pdf_l = dist² / (cosθ_l · A)):
//   NEE:        L += β · f · cosθ_s · Le · w_l / pdf_l,   w_l = p_l² / (p_l² + p_b²)
// A BSDF-sampled ray that hits a triangle emitter adds β · Le · w_b with
//   w_b = p_b² / (p_b² + p_l²), where p_l is the area-sampling density of that
// hit from the previous vertex. Camera-visible emitters and spheres (not in the
// emitter list) use weight 1. Environment: BSDF sampling only (weight 1).
//
// Inputs:  common/trace.wgsl bindings 0..5 (params, camera, BVH, triangles,
//          spheres, materials); @6 accum (read-write); @7 emitters.
// Outputs: accum[pixel] = (frame_index == 0 ? 0 : accum[pixel]) + (L, 1).
// Invariants: each invocation writes only its own pixel; a dispatch covers at
// most one tile (bounded work per submission).
// Sources: Veach & Guibas 1995 (MIS, power heuristic); Shirley et al. 1996
// (area sampling); Heitz 2018 and Walter et al. 2007 (BSDF).

#include "common/rng.wgsl"
#include "common/trace.wgsl"
#include "common/bsdf.wgsl"

struct GpuEmitter {
    tri: u32,
    area: f32,
    cdf: f32,
    _p0: u32,
}

@group(0) @binding(6) var<storage, read_write> accum: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read> emitters: array<GpuEmitter>;

const PI: f32 = 3.14159265358979;
// Must equal glint_core::settings::RAY_EPSILON.
const RAY_EPS: f32 = 1e-4;
const RR_MIN_PROB: f32 = 0.05;
// Shadow rays stop this fraction short of the sampled light point.
const SHADOW_EPS: f32 = 1e-3;

// Power heuristic (Veach & Guibas 1995) for strategy densities p (ours) and q (other).
fn mis_power(p: f32, q: f32) -> f32 {
    let p2 = p * p;
    return p2 / max(p2 + q * q, 1e-30);
}

// Orthonormal tangent for unit normal n (Duff et al., JCGT 2017).
fn tangent_of(n: vec3<f32>) -> vec3<f32> {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    return vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
}

// Index of the first emitter whose cumulative area reaches u (binary search).
fn pick_emitter(u: f32, count: u32) -> u32 {
    var lo = 0u;
    var hi = count - 1u;
    while (lo < hi) {
        let mid = (lo + hi) / 2u;
        if (emitters[mid].cdf < u) {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    return lo;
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
    var rng = rng_init(pixel, params.frame_index, params.seed, (params.flags & FLAG_SOBOL) != 0u);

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

    let use_nee = (params.flags & FLAG_NEE) != 0u && params.emitter_count > 0u;
    var throughput = vec3<f32>(1.0);
    var radiance = vec3<f32>(0.0);
    // The previous BSDF-sampled vertex, used for MIS on emitter hits.
    var prev_pos = vec3<f32>(0.0);
    var prev_pdf = 0.0;

    for (var bounce = 0u; bounce <= params.max_bounces; bounce++) {
        let hit = intersect_scene(org, dir, T_MAX);
        if (hit.kind == KIND_MISS) {
            radiance += throughput * params.env;
            break;
        }
        let p = org + dir * hit.t;
        let ng = hit_normal(hit, p);
        let lod = texture_lod(hit, p, ng, dir);
        let mat = material_at(hit, p, lod);
        let front = dot(ng, dir) < 0.0;

        // Emission, from the front side only.
        if (front && any(mat.emission > vec3<f32>(0.0))) {
            var w = 1.0;
            if (use_nee && bounce > 0u && hit.kind == KIND_TRIANGLE) {
                let d = p - prev_pos;
                let dist2 = dot(d, d);
                let cos_l = max(abs(dot(ng, dir)), 1e-8);
                let p_light = dist2 / (cos_l * params.light_area);
                w = mis_power(prev_pdf, p_light);
            }
            radiance += throughput * mat.emission * w;
        }
        if (bounce == params.max_bounces) {
            break;
        }

        // Shading frame facing the incoming ray; interpolated normals when present.
        let ns = normal_mapped(hit, p, shading_normal(hit, p, ng), mat, lod);
        let n = select(-ns, ns, front);
        let t = tangent_of(n);
        let b = cross(n, t);
        let wo = vec3<f32>(dot(-dir, t), dot(-dir, b), dot(-dir, n));

        // Next-event estimation towards an area-sampled emitter point.
        if (use_nee) {
            let u = rng_next(&rng) * params.light_area;
            let ei = pick_emitter(u, params.emitter_count);
            let tri = triangles[emitters[ei].tri];
            let r1 = rng_next(&rng);
            let r2 = rng_next(&rng);
            let s = sqrt(r1);
            let pl = tri.v0 + tri.e1 * (s * (1.0 - r2)) + tri.e2 * (s * r2);
            let nl = normalize(cross(tri.e1, tri.e2));
            let d = pl - p;
            let dist2 = dot(d, d);
            let dist = sqrt(dist2);
            let wi_w = d / dist;
            let cos_l = dot(nl, -wi_w);
            let cos_s = dot(n, wi_w);
            if (cos_l > 0.0 && cos_s > 0.0 && dist > RAY_EPS) {
                let sh = intersect_scene(p + n * RAY_EPS, wi_w, dist * (1.0 - SHADOW_EPS));
                if (sh.kind == KIND_MISS) {
                    let le = emission_at_bary(emitters[ei].tri, vec3<f32>(1.0 - s, s * (1.0 - r2), s * r2), tri.material);
                    let wi = vec3<f32>(dot(wi_w, t), dot(wi_w, b), dot(wi_w, n));
                    let f = bsdf_eval(mat, wo, wi);
                    let p_light = dist2 / (cos_l * params.light_area);
                    let p_bsdf = bsdf_pdf(mat, wo, wi);
                    let w = mis_power(p_light, p_bsdf);
                    radiance += throughput * f * cos_s * le * w / p_light;
                }
            }
        }

        // BSDF sampling for the continuation ray.
        let u1 = rng_next(&rng);
        let u2 = rng_next(&rng);
        let uc = rng_next(&rng);
        let bs = bsdf_sample(mat, wo, u1, u2, uc);
        if (!bs.valid) {
            break;
        }
        throughput *= bs.f * bs.wi.z / bs.pdf;
        prev_pdf = bs.pdf;
        prev_pos = p;
        dir = bs.wi.x * t + bs.wi.y * b + bs.wi.z * n;
        org = p + n * RAY_EPS;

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
