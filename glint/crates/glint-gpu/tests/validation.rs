//! M1 validation gates (brief §11), run on whatever adapter is available
//! (Mesa lavapipe in CI; `GLINT_REQUIRE_GPU=1` turns "no adapter" into a failure).
//!
//! * white furnace (convex and enclosed, i.e. with interreflection),
//! * BVH traversal == brute force, tiling invariance, determinism,
//! * convergence slope (error ∝ N^-1/2),
//! * agreement with a Mitsuba 3 reference of the Cornell box
//!   (`tests/golden/`, regenerate with `tests/scripts/render_mitsuba.py`).

use glint_core::{RenderSettings, Scene, metrics};
use glint_gpu::{ContextOptions, GpuContext, PathTracer, PathTracerOptions};

fn ctx() -> Option<GpuContext> {
    let opts = ContextOptions {
        allow_software: true,
        ..Default::default()
    };
    match pollster::block_on(GpuContext::new(&opts)) {
        Ok(c) => Some(c),
        Err(e) if std::env::var("GLINT_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("skipping GPU test: {e}");
            None
        }
        Err(e) => panic!("GLINT_REQUIRE_GPU=1 but no adapter: {e}"),
    }
}

fn render(
    ctx: &GpuContext,
    scene: &Scene,
    (w, h, seed): (u32, u32, u32),
    spp: u32,
    opts: PathTracerOptions,
) -> Vec<f32> {
    let settings = RenderSettings {
        width: w,
        height: h,
        seed,
    };
    let mut pt = pollster::block_on(PathTracer::new(ctx, scene, settings, opts)).unwrap();
    pt.render_samples(ctx, spp);
    let img = pollster::block_on(pt.read_image(ctx)).unwrap();
    assert!(ctx.take_errors().is_empty());
    img
}

fn px(img: &[f32], w: u32, x: u32, y: u32) -> [f32; 3] {
    let i = ((y * w + x) * 3) as usize;
    [img[i], img[i + 1], img[i + 2]]
}

#[test]
fn white_furnace_convex_sphere_is_exactly_white() {
    let Some(ctx) = ctx() else { return };
    // Albedo 1 under unit environment: every path returns exactly 1.
    let img = render(
        &ctx,
        &Scene::furnace_sphere(1.0),
        (48, 48, 1),
        4,
        Default::default(),
    );
    let worst = img.iter().map(|v| (v - 1.0).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "max deviation from 1.0: {worst}");
}

#[test]
fn furnace_albedo_half_gives_half_on_sphere_and_one_outside() {
    let Some(ctx) = ctx() else { return };
    let img = render(
        &ctx,
        &Scene::furnace_sphere(0.5),
        (48, 48, 1),
        4,
        Default::default(),
    );
    for c in px(&img, 48, 24, 24) {
        assert!((c - 0.5).abs() < 1e-4, "centre {c}");
    }
    for c in px(&img, 48, 0, 0) {
        assert!((c - 1.0).abs() < 1e-6, "corner {c}");
    }
}

#[test]
fn enclosed_furnace_with_interreflection_converges_to_one() {
    let Some(ctx) = ctx() else { return };
    // L = e / (1 - rho) = 0.5 / 0.5 = 1, through Russian roulette and 32 bounces.
    let img = render(
        &ctx,
        &Scene::furnace_enclosure(0.5),
        (48, 48, 7),
        256,
        Default::default(),
    );
    let mean = metrics::mean_rgb(&img);
    for m in mean {
        assert!(
            (m - 1.0).abs() < 0.005,
            "mean radiance {m}, expected 1.0 ± 0.5%"
        );
    }
    let worst = img.iter().map(|v| (v - 1.0).abs()).fold(0.0f32, f32::max);
    assert!(worst < 0.1, "worst pixel deviates by {worst}");
}

#[test]
fn bvh_traversal_equals_brute_force() {
    let Some(ctx) = ctx() else { return };
    let s = Scene::cornell_box();
    let bvh = render(
        &ctx,
        &s,
        (64, 64, 3),
        8,
        PathTracerOptions {
            use_bvh: true,
            ..Default::default()
        },
    );
    let brute = render(
        &ctx,
        &s,
        (64, 64, 3),
        8,
        PathTracerOptions {
            use_bvh: false,
            ..Default::default()
        },
    );
    let differing = bvh
        .iter()
        .zip(&brute)
        .filter(|(a, b)| (*a - *b).abs() > 1e-4)
        .count();
    assert!(
        differing * 1000 <= bvh.len(),
        "{differing}/{} values differ between BVH and brute force",
        bvh.len()
    );
}

#[test]
fn bvh_traversal_equals_brute_force_on_triangle_soup() {
    let Some(ctx) = ctx() else { return };
    let s = Scene::triangle_soup(3000, 1);
    let dims = (96, 96, 4);
    let bvh = render(
        &ctx,
        &s,
        dims,
        4,
        PathTracerOptions {
            use_bvh: true,
            ..Default::default()
        },
    );
    let brute = render(
        &ctx,
        &s,
        dims,
        4,
        PathTracerOptions {
            use_bvh: false,
            ..Default::default()
        },
    );
    // The soup must actually be visible (not an all-background image).
    let covered = bvh
        .chunks_exact(3)
        .filter(|p| (p[0] - 1.0).abs() > 1e-3)
        .count();
    assert!(covered > 96 * 96 / 4, "soup covers only {covered} pixels");
    let differing = bvh
        .iter()
        .zip(&brute)
        .filter(|(a, b)| (*a - *b).abs() > 1e-4)
        .count();
    assert!(
        differing * 1000 <= bvh.len(),
        "{differing}/{} values differ between BVH and brute force",
        bvh.len()
    );
}

#[test]
fn tiling_does_not_change_the_image() {
    let Some(ctx) = ctx() else { return };
    let s = Scene::cornell_box();
    let a = render(
        &ctx,
        &s,
        (70, 50, 5),
        4,
        PathTracerOptions {
            tile_size: 16,
            ..Default::default()
        },
    );
    let b = render(
        &ctx,
        &s,
        (70, 50, 5),
        4,
        PathTracerOptions {
            tile_size: 128,
            ..Default::default()
        },
    );
    assert_eq!(a, b, "tile size must not affect results");
}

#[test]
fn rendering_is_deterministic_and_seed_dependent() {
    let Some(ctx) = ctx() else { return };
    let s = Scene::cornell_box();
    let a = render(&ctx, &s, (32, 32, 11), 4, Default::default());
    let b = render(&ctx, &s, (32, 32, 11), 4, Default::default());
    let c = render(&ctx, &s, (32, 32, 12), 4, Default::default());
    assert_eq!(a, b, "same seed must give identical images");
    assert_ne!(a, c, "different seed must give a different image");
}

const GOLDEN_W: u32 = 128;
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/golden/cornell_128_mitsuba_32768spp.pfm"
);

fn golden() -> Option<Vec<f32>> {
    match glint_io::read_pfm(GOLDEN) {
        Ok((w, h, img)) if (w, h) == (GOLDEN_W, GOLDEN_W) => Some(img),
        Ok(_) => panic!("golden has unexpected size"),
        Err(e) => {
            assert!(
                std::env::var("GLINT_REQUIRE_GPU").as_deref() != Ok("1"),
                "golden image missing: {e}"
            );
            eprintln!("skipping: golden image unavailable: {e}");
            None
        }
    }
}

/// Error vs. reference must fall like N^-1/2 (slope -0.5 on log-log) until the
/// reference's own noise floor; a different slope indicates bias or a broken sampler.
#[test]
fn error_converges_with_inverse_sqrt_n_slope() {
    let Some(ctx) = ctx() else { return };
    let Some(reference) = golden() else { return };
    let scene = Scene::cornell_box();
    let ns = [16u32, 64, 256];
    let errs: Vec<f64> = ns
        .iter()
        .map(|&n| {
            let img = render(
                &ctx,
                &scene,
                (GOLDEN_W, GOLDEN_W, 21),
                n,
                Default::default(),
            );
            metrics::rmse(&img, &reference)
        })
        .collect();
    let slope = (errs[2].ln() - errs[0].ln()) / ((ns[2] as f64).ln() - (ns[0] as f64).ln());
    eprintln!("rmse at {ns:?} spp: {errs:.5?}; log-log slope {slope:.3}");
    assert!(
        (-0.58..=-0.42).contains(&slope),
        "slope {slope}, expected about -0.5"
    );
}

/// The Glint image must be statistically indistinguishable from Mitsuba's.
///
/// Per-pixel comparison is meaningless at this noise level, so images are
/// reduced to 16×16 block means. The Glint-vs-reference block RMS is then
/// compared with the RMS expected from noise alone, measured from two
/// independent Glint renders (`(a-b)/√2`). A ratio near 1 means no bias.
#[test]
fn cornell_box_matches_mitsuba_reference() {
    let Some(ctx) = ctx() else { return };
    let Some(reference) = golden() else { return };
    let scene = Scene::cornell_box();
    let spp = 1024;
    let a = render(
        &ctx,
        &scene,
        (GOLDEN_W, GOLDEN_W, 31),
        spp,
        Default::default(),
    );
    let b = render(
        &ctx,
        &scene,
        (GOLDEN_W, GOLDEN_W, 32),
        spp,
        Default::default(),
    );

    let grid = 16;
    let (ba, bb, br) = (
        metrics::block_means(&a, GOLDEN_W as usize, GOLDEN_W as usize, grid),
        metrics::block_means(&b, GOLDEN_W as usize, GOLDEN_W as usize, grid),
        metrics::block_means(&reference, GOLDEN_W as usize, GOLDEN_W as usize, grid),
    );
    let noise = metrics::rmse(&ba, &bb) / 2f64.sqrt();
    let err = metrics::rmse(&ba, &br);
    let ratio = err / noise;
    let (ma, mr) = (metrics::mean_rgb(&a), metrics::mean_rgb(&reference));
    eprintln!("block rmse vs ref {err:.5}, noise-only {noise:.5}, ratio {ratio:.2}");
    eprintln!("mean rgb glint {ma:.4?} reference {mr:.4?}");
    eprintln!(
        "full-res: rmse {:.4} relMSE {:.4} PSNR {:.2} dB SSIM {:.4}",
        metrics::rmse(&a, &reference),
        metrics::rel_mse(&a, &reference),
        metrics::psnr(&a, &reference, 1.0),
        metrics::ssim(&a, &reference, GOLDEN_W as usize, GOLDEN_W as usize, 1.0)
    );
    assert!(
        ratio < 1.5,
        "block error {ratio:.2}× the noise floor: renders differ systematically"
    );
    for c in 0..3 {
        let rel = (ma[c] - mr[c]).abs() / mr[c];
        assert!(
            rel < 0.01,
            "channel {c}: mean differs by {:.2}%",
            rel * 100.0
        );
    }
}

/// The GPU BSDF against Mitsuba 3: a convex rough conductor of unit Fresnel
/// seen head-on under a uniform environment. Only one bounce is involved, so the
/// centre of the sphere reads the directional albedo E(μ≈1). Mitsuba's
/// `roughconductor` gives 0.3115 at alpha 1 (roughness 1); see
/// `tests/scripts/ggx_albedo_mitsuba.py`. Energy loss is expected here: there is
/// no multiple-scattering compensation yet.
#[test]
fn rough_conductor_sphere_matches_mitsuba_directional_albedo() {
    let Some(ctx) = ctx() else { return };
    let mut scene = Scene::furnace_sphere(1.0);
    scene.materials[0].metallic = 1.0;
    scene.materials[0].roughness = 1.0;
    let (w, h) = (64u32, 64u32);
    let img = render(&ctx, &scene, (w, h, 9), 512, Default::default());
    // Centre 8×8 block: μ ≈ 0.99, so the reference is E(1) to within ~1%.
    let mut sum = 0.0f64;
    for y in 28..36 {
        for x in 28..36 {
            sum += px(&img, w, x, y)[0] as f64;
        }
    }
    let mean = sum / 64.0;
    eprintln!("rough conductor centre albedo {mean:.4} (Mitsuba 0.3115)");
    assert!(
        (mean - 0.3115).abs() < 0.02,
        "centre albedo {mean}, expected 0.3115 ± 0.02"
    );
}

/// Texture path end to end: a unit quad whose base-colour texture is solid red,
/// under a uniform environment of 1, must read exactly red. One bounce is
/// enough, and cosine sampling makes the estimate exact for every sample.
#[test]
fn textured_quad_samples_base_colour_texture() {
    let Some(ctx) = ctx() else { return };
    let size = glint_core::settings::TEXTURE_SIZE_PX as usize;
    let red: Vec<u8> = (0..size * size).flat_map(|_| [255u8, 0, 0, 255]).collect();
    let mut scene = Scene::new(glint_core::Camera {
        origin: [0.0, 0.0, 3.0],
        target: [0.0; 3],
        up: [0.0, 1.0, 0.0],
        vfov_deg: 30.0,
    });
    let m = scene.add_material([1.0; 3], [0.0; 3]);
    scene.materials[m as usize].base_tex = Some(0);
    scene.base_textures.push(red);
    scene.environment = [1.0; 3];
    let v = [
        [-1.0, -1.0, 0.0],
        [1.0, -1.0, 0.0],
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
    ];
    scene.triangles.push(glint_core::Triangle {
        v: [v[0], v[1], v[2]],
        material: m,
        n: None,
        uv: Some([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]),
    });
    scene.triangles.push(glint_core::Triangle {
        v: [v[0], v[2], v[3]],
        material: m,
        n: None,
        uv: Some([[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
    });
    let opts = PathTracerOptions {
        max_bounces: 1,
        ..Default::default()
    };
    let img = render(&ctx, &scene, (16, 16, 2), 8, opts);
    let c = px(&img, 16, 8, 8);
    assert!(
        (c[0] - 1.0).abs() < 1e-3 && c[1].abs() < 1e-3 && c[2].abs() < 1e-3,
        "{c:?}"
    );
}
