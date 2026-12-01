// common/trace.wgsl
// Scene buffers and ray/scene intersection: triangles (BVH or brute force)
// and spheres. CPU twins: glint_core::intersect (checked by GPU tests).
//
// Inputs (group 0): @1 camera, @2 BVH nodes, @3 triangles, @4 spheres,
//   @5 materials; @0 PathParams is declared by the including kernel.
// Outputs: `Hit` records. Invariants:
//   * BVH layout: interior node => children `left_first`, `left_first + 1`;
//     leaf (count > 0) => triangles left_first ..< left_first + count.
//   * Traversal stack depth is TRACE_STACK_SIZE; builders must keep the tree
//     shallower (SAH trees over 10^6 triangles are ~40 deep).
// PathParams is 80 bytes (glint_core::gpu_types::PathParams).
// Sources: Möller & Trumbore, JGT 1997 (triangles); slab test, Kay & Kajiya 1986.

const T_MIN: f32 = 1e-5;
const T_MAX: f32 = 1e30;
const TRACE_STACK_SIZE: u32 = 64u;
const KIND_MISS: u32 = 0u;
const KIND_TRIANGLE: u32 = 1u;
const KIND_SPHERE: u32 = 2u;

struct CameraUniforms {
    origin: vec3<f32>,
    tan_half_fov: f32,
    right: vec3<f32>,
    aspect: f32,
    up: vec3<f32>,
    _p0: u32,
    forward: vec3<f32>,
    _p1: u32,
}

struct GpuBvhNode {
    bmin: vec3<f32>,
    left_first: u32,
    bmax: vec3<f32>,
    count: u32,
}

struct GpuTriangle {
    v0: vec3<f32>,
    material: u32,
    e1: vec3<f32>,
    _p0: u32,
    e2: vec3<f32>,
    _p1: u32,
}

struct GpuSphere {
    center: vec3<f32>,
    radius: f32,
    material: u32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
}

// Principled material; CPU twin glint_core::gpu_types::GpuMaterial (48 bytes).
struct GpuMaterial {
    albedo: vec3<f32>,
    metallic: f32,
    emission: vec3<f32>,
    roughness: f32,
    specular: f32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
}

struct PathParams {
    width: u32,
    height: u32,
    frame_index: u32,
    seed: u32,
    tile_x: u32,
    tile_y: u32,
    tile_w: u32,
    tile_h: u32,
    max_bounces: u32,
    rr_start_bounce: u32,
    sphere_count: u32,
    tri_count: u32,
    env: vec3<f32>,
    flags: u32,
    emitter_count: u32,
    light_area: f32,
    _p0: u32,
    _p1: u32,
}

const FLAG_USE_BVH: u32 = 1u;
const FLAG_NEE: u32 = 2u;

@group(0) @binding(0) var<uniform> params: PathParams;
@group(0) @binding(1) var<uniform> camera: CameraUniforms;
@group(0) @binding(2) var<storage, read> bvh_nodes: array<GpuBvhNode>;
@group(0) @binding(3) var<storage, read> triangles: array<GpuTriangle>;
@group(0) @binding(4) var<storage, read> spheres: array<GpuSphere>;
@group(0) @binding(5) var<storage, read> materials: array<GpuMaterial>;

struct Hit {
    t: f32,
    kind: u32,
    index: u32,
    material: u32,
}

// Distance to the triangle, or T_MAX on miss. Two-sided.
fn intersect_triangle(o: vec3<f32>, d: vec3<f32>, tri: GpuTriangle, tmax: f32) -> f32 {
    let p = cross(d, tri.e2);
    let det = dot(tri.e1, p);
    if (abs(det) < 1e-12) {
        return T_MAX;
    }
    let inv = 1.0 / det;
    let s = o - tri.v0;
    let u = dot(s, p) * inv;
    if (u < 0.0 || u > 1.0) {
        return T_MAX;
    }
    let q = cross(s, tri.e1);
    let v = dot(d, q) * inv;
    if (v < 0.0 || u + v > 1.0) {
        return T_MAX;
    }
    let t = dot(tri.e2, q) * inv;
    if (t > T_MIN && t < tmax) {
        return t;
    }
    return T_MAX;
}

// Nearest hit distance in (T_MIN, tmax), or T_MAX; works from inside.
fn intersect_sphere(o: vec3<f32>, d: vec3<f32>, s: GpuSphere, tmax: f32) -> f32 {
    let oc = o - s.center;
    let b = dot(oc, d);
    let c = dot(oc, oc) - s.radius * s.radius;
    let disc = b * b - c;
    if (disc < 0.0) {
        return T_MAX;
    }
    let sq = sqrt(disc);
    var t = -b - sq;
    if (t <= T_MIN) {
        t = -b + sq;
    }
    if (t > T_MIN && t < tmax) {
        return t;
    }
    return T_MAX;
}

// Slab test: entry distance (>= 0) if the box is hit before tmax, else T_MAX.
fn intersect_aabb(o: vec3<f32>, inv_d: vec3<f32>, bmin: vec3<f32>, bmax: vec3<f32>, tmax: f32) -> f32 {
    let a = (bmin - o) * inv_d;
    let b = (bmax - o) * inv_d;
    let tnear = max(max(min(a.x, b.x), min(a.y, b.y)), max(min(a.z, b.z), 0.0));
    let tfar = min(min(max(a.x, b.x), max(a.y, b.y)), min(max(a.z, b.z), tmax));
    if (tnear <= tfar) {
        return tnear;
    }
    return T_MAX;
}

// Closest hit with distance < tmax; `kind == KIND_MISS` if none.
fn intersect_scene(o: vec3<f32>, d: vec3<f32>, tmax: f32) -> Hit {
    var hit: Hit;
    hit.t = tmax;
    hit.kind = KIND_MISS;
    hit.index = 0u;
    hit.material = 0u;

    for (var i = 0u; i < params.sphere_count; i++) {
        let t = intersect_sphere(o, d, spheres[i], hit.t);
        if (t < hit.t) {
            hit.t = t;
            hit.kind = KIND_SPHERE;
            hit.index = i;
            hit.material = spheres[i].material;
        }
    }

    if (params.tri_count == 0u) {
        return hit;
    }

    if ((params.flags & FLAG_USE_BVH) == 0u) {
        for (var i = 0u; i < params.tri_count; i++) {
            let t = intersect_triangle(o, d, triangles[i], hit.t);
            if (t < hit.t) {
                hit.t = t;
                hit.kind = KIND_TRIANGLE;
                hit.index = i;
                hit.material = triangles[i].material;
            }
        }
        return hit;
    }

    // Replace exact zeros so 0 * inf cannot produce NaN in the slab test.
    let safe_d = select(d, vec3<f32>(1e-30), abs(d) < vec3<f32>(1e-30));
    let inv_d = 1.0 / safe_d;
    var stack: array<u32, TRACE_STACK_SIZE>;
    var sp = 1u;
    stack[0] = 0u;
    while (sp > 0u) {
        sp = sp - 1u;
        let node = bvh_nodes[stack[sp]];
        if (node.count > 0u) {
            for (var k = 0u; k < node.count; k++) {
                let idx = node.left_first + k;
                let t = intersect_triangle(o, d, triangles[idx], hit.t);
                if (t < hit.t) {
                    hit.t = t;
                    hit.kind = KIND_TRIANGLE;
                    hit.index = idx;
                    hit.material = triangles[idx].material;
                }
            }
        } else {
            let l = node.left_first;
            let ln = bvh_nodes[l];
            let rn = bvh_nodes[l + 1u];
            let tl = intersect_aabb(o, inv_d, ln.bmin, ln.bmax, hit.t);
            let tr = intersect_aabb(o, inv_d, rn.bmin, rn.bmax, hit.t);
            // Push far first so the near child is popped first.
            if (tl <= tr) {
                if (tr < T_MAX) { stack[sp] = l + 1u; sp = sp + 1u; }
                if (tl < T_MAX) { stack[sp] = l; sp = sp + 1u; }
            } else {
                if (tl < T_MAX) { stack[sp] = l; sp = sp + 1u; }
                if (tr < T_MAX) { stack[sp] = l + 1u; sp = sp + 1u; }
            }
        }
    }
    return hit;
}

// Geometric unit normal at the hit point `p` (triangle: front side by winding).
fn hit_normal(hit: Hit, p: vec3<f32>) -> vec3<f32> {
    if (hit.kind == KIND_SPHERE) {
        let s = spheres[hit.index];
        return (p - s.center) / s.radius;
    }
    let tri = triangles[hit.index];
    return normalize(cross(tri.e1, tri.e2));
}
