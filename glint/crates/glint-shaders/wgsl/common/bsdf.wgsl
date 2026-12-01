// common/bsdf.wgsl
// Principled BSDF: Lambert + GGX specular with visible-normal sampling.
// CPU reference and the model description: glint-core/src/bsdf.rs (tests there
// cross-check GGX albedo against Mitsuba 3 and enforce energy/reciprocity).
//
// Inputs: GpuMaterial (declared in common/trace.wgsl); directions in the local
//   shading frame, z = shading normal, wo.z > 0.
// Outputs: f(wo, wi), pdf(wo, wi) and sampled directions. Invariant: `pdf` is the
//   exact solid-angle density of `bsdf_sample`, so MIS weights are consistent.
// Sources: Walter et al. 2007 (GGX); Heitz 2018 (VNDF); Schlick 1994; Burley 2012.

const BSDF_PI: f32 = 3.14159265358979;
const BSDF_MIN_ALPHA: f32 = 1e-3;
const BSDF_MAX_SPEC_PROB: f32 = 0.99;

struct BsdfSample {
    wi: vec3<f32>,
    f: vec3<f32>,
    pdf: f32,
    valid: bool,
}

fn bsdf_alpha(m: GpuMaterial) -> f32 {
    return max(m.roughness * m.roughness, BSDF_MIN_ALPHA);
}

fn bsdf_f0(m: GpuMaterial) -> vec3<f32> {
    let d = 0.08 * m.specular;
    return mix(vec3<f32>(d), m.albedo, m.metallic);
}

fn bsdf_p_spec(m: GpuMaterial) -> f32 {
    return clamp(m.metallic + (1.0 - m.metallic) * 0.5 * m.specular, 0.0, BSDF_MAX_SPEC_PROB);
}

// Schlick Fresnel F0 + (F90 - F0)(1 - c)^5; exactly zero when F0 = F90 = 0.
fn fresnel_vec(f0: vec3<f32>, f90: f32, c: f32) -> vec3<f32> {
    let m = clamp(1.0 - c, 0.0, 1.0);
    let m5 = m * m * m * m * m;
    return f0 + (vec3<f32>(f90) - f0) * m5;
}

// Grazing reflectance: specular for dielectrics, 1 for conductors.
fn bsdf_f90(m: GpuMaterial) -> f32 {
    return m.metallic + (1.0 - m.metallic) * m.specular;
}

fn ggx_d(h_z: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let d = h_z * h_z * (a2 - 1.0) + 1.0;
    return a2 / (BSDF_PI * d * d);
}

fn ggx_lambda(c: f32, alpha: f32) -> f32 {
    let c2 = max(c * c, 1e-8);
    let tan2 = (1.0 - c2) / c2;
    return (-1.0 + sqrt(1.0 + alpha * alpha * tan2)) * 0.5;
}

fn ggx_g1(c: f32, alpha: f32) -> f32 {
    return 1.0 / (1.0 + ggx_lambda(c, alpha));
}

// Visible-normal sampling (Heitz 2018, Algorithm 2).
fn sample_vndf(wo: vec3<f32>, alpha: f32, u1: f32, u2: f32) -> vec3<f32> {
    let vh = normalize(vec3<f32>(alpha * wo.x, alpha * wo.y, wo.z));
    let lensq = vh.x * vh.x + vh.y * vh.y;
    var t1 = vec3<f32>(1.0, 0.0, 0.0);
    if (lensq > 0.0) {
        t1 = vec3<f32>(-vh.y, vh.x, 0.0) * inverseSqrt(lensq);
    }
    let t2 = cross(vh, t1);
    let r = sqrt(u1);
    let phi = 2.0 * BSDF_PI * u2;
    let p1 = r * cos(phi);
    var p2 = r * sin(phi);
    let s = 0.5 * (1.0 + vh.z);
    p2 = (1.0 - s) * sqrt(max(0.0, 1.0 - p1 * p1)) + s * p2;
    let p3 = sqrt(max(0.0, 1.0 - p1 * p1 - p2 * p2));
    let nh = p1 * t1 + p2 * t2 + p3 * vh;
    return normalize(vec3<f32>(alpha * nh.x, alpha * nh.y, max(0.0, nh.z)));
}

// Dielectric Fresnel scaled by `specular`: specular = 0 gives exact Lambert.
fn bsdf_diffuse_couple(m: GpuMaterial, wo_z: f32, wi_z: f32) -> f32 {
    let fo = 1.0 - m.specular * fresnel_vec(vec3<f32>(0.08), 1.0, wo_z).x;
    let fi = 1.0 - m.specular * fresnel_vec(vec3<f32>(0.08), 1.0, wi_z).x;
    return fo * fi;
}

fn bsdf_eval(m: GpuMaterial, wo: vec3<f32>, wi: vec3<f32>) -> vec3<f32> {
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let diffuse = (1.0 - m.metallic) / BSDF_PI * bsdf_diffuse_couple(m, wo.z, wi.z);
    let h = normalize(wo + wi);
    let a = bsdf_alpha(m);
    let d = ggx_d(h.z, a);
    let g2 = 1.0 / (1.0 + ggx_lambda(wo.z, a) + ggx_lambda(wi.z, a));
    let fr = fresnel_vec(bsdf_f0(m), bsdf_f90(m), dot(wo, h));
    let spec = d * g2 / (4.0 * wo.z * wi.z);
    return diffuse * m.albedo + spec * fr;
}

fn bsdf_pdf(m: GpuMaterial, wo: vec3<f32>, wi: vec3<f32>) -> f32 {
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return 0.0;
    }
    let p = bsdf_p_spec(m);
    let pd = wi.z / BSDF_PI;
    let h = normalize(wo + wi);
    let a = bsdf_alpha(m);
    let wo_dot_h = dot(wo, h);
    let d_vndf = ggx_g1(wo.z, a) * max(wo_dot_h, 0.0) * ggx_d(h.z, a) / wo.z;
    let ps = d_vndf / (4.0 * max(abs(wo_dot_h), 1e-8));
    return p * ps + (1.0 - p) * pd;
}

fn bsdf_sample(m: GpuMaterial, wo: vec3<f32>, u1: f32, u2: f32, uc: f32) -> BsdfSample {
    var out: BsdfSample;
    out.valid = false;
    if (wo.z <= 0.0) {
        return out;
    }
    var wi: vec3<f32>;
    if (uc < bsdf_p_spec(m)) {
        let hm = sample_vndf(wo, bsdf_alpha(m), u1, u2);
        wi = 2.0 * dot(wo, hm) * hm - wo;
    } else {
        let r = sqrt(u1);
        let phi = 2.0 * BSDF_PI * u2;
        wi = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(max(0.0, 1.0 - u1)));
    }
    if (wi.z <= 0.0) {
        return out;
    }
    let pdf = bsdf_pdf(m, wo, wi);
    if (pdf <= 0.0) {
        return out;
    }
    out.wi = wi;
    out.f = bsdf_eval(m, wo, wi);
    out.pdf = pdf;
    out.valid = true;
    return out;
}
