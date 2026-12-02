//! M6 caustic measurements on the `glass-water-caustic` scene.
//!
//! Brief §5.6 asks for an equal-time comparison against the baseline. For each configuration
//! this test renders K independent seeds at S samples per pixel and reports:
//!   * `var`: the mean over a floor region under the water sphere of the per-pixel variance
//!     across seeds (luminance, unbiased, K − 1 denominator);
//!   * `t`: wall-clock seconds per run (render + readback, after pipeline creation);
//!   * `eff = var · t`: the equal-time efficiency figure, lower is better, since variance per
//!     unit time scales as var·t for the same estimator;
//!   * `bias`: mean over the same region of (run mean − reference), where the reference is a
//!     long render with a separate seed.
//!
//! Ignored by default (renders many samples). Run with:
//!   cargo test -q --release -p glint-gpu --test caustic -- --ignored --nocapture
//! Environment: GLINT_CAUSTIC_SPP (default 64), GLINT_CAUSTIC_SEEDS (default 8),
//! GLINT_CAUSTIC_REF_SPP (default 2048). Timings on the software adapter are indicative only.

use std::time::Instant;

use glint_core::{RenderSettings, Scene};
use glint_gpu::{ContextOptions, GpuContext, PathTracer, PathTracerOptions};

const W: usize = 128;
/// Floor region under the water sphere, in pixels: x0, y0 (inclusive) to x1, y1 (exclusive).
const ROI: (usize, usize, usize, usize) = (48, 74, 80, 88);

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

fn env_u32(name: &str, default: u32) -> u32 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Render one seed at `spp` samples. Returns the image (RGB f32) and seconds for render + readback.
fn render(ctx: &GpuContext, seed: u32, spp: u32, opts: &PathTracerOptions) -> (Vec<f32>, f64) {
    let scene = Scene::glass_water_caustic();
    let mut pt = pollster::block_on(PathTracer::new(
        ctx,
        &scene,
        RenderSettings {
            width: W as u32,
            height: W as u32,
            seed,
        },
        opts.clone(),
    ))
    .unwrap();
    let t0 = Instant::now();
    pt.render_samples(ctx, spp);
    let img = pollster::block_on(pt.read_image(ctx)).unwrap();
    (img, t0.elapsed().as_secs_f64())
}

/// Luminance of pixel `i` (RGB f32 layout, row-major).
fn lum(img: &[f32], i: usize) -> f32 {
    0.2126 * img[3 * i] + 0.7152 * img[3 * i + 1] + 0.0722 * img[3 * i + 2]
}

fn roi_indices() -> Vec<usize> {
    let (x0, y0, x1, y1) = ROI;
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| y * W + x))
        .collect()
}

#[test]
#[ignore]
fn caustic_baseline_equal_time() {
    let Some(ctx) = ctx() else { return };
    let spp = env_u32("GLINT_CAUSTIC_SPP", 64);
    let seeds = env_u32("GLINT_CAUSTIC_SEEDS", 8);
    let ref_spp = env_u32("GLINT_CAUSTIC_REF_SPP", 2048);
    let opts = PathTracerOptions::default();
    let idx = roi_indices();

    // Reference: one long render with a seed outside the measured set.
    let (reference, ref_secs) = render(&ctx, 9_999, ref_spp, &opts);
    let ref_lum: Vec<f32> = idx.iter().map(|&i| lum(&reference, i)).collect();
    let ref_mean = ref_lum.iter().sum::<f32>() / ref_lum.len() as f32;
    eprintln!("reference: {ref_spp} spp in {ref_secs:.2} s, ROI mean luminance {ref_mean:.4}");

    let mut runs = Vec::new();
    let mut secs = 0.0;
    for seed in 0..seeds {
        let (img, t) = render(&ctx, seed, spp, &opts);
        secs += t;
        runs.push(img);
    }
    let t_run = secs / seeds as f64;

    // Per-pixel mean and unbiased variance across seeds, averaged over the ROI.
    let mut var_sum = 0.0f64;
    let mut bias_sum = 0.0f64;
    for (k, &i) in idx.iter().enumerate() {
        let vals: Vec<f32> = runs.iter().map(|r| lum(r, i)).collect();
        let mean = vals.iter().sum::<f32>() / vals.len() as f32;
        let var =
            vals.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / (vals.len() - 1) as f32;
        var_sum += var as f64;
        bias_sum += (mean - ref_lum[k]) as f64;
    }
    let n = idx.len() as f64;
    let var = var_sum / n;
    let bias = bias_sum / n;
    eprintln!(
        "baseline: {spp} spp × {seeds} seeds | var {var:.5} | t {t_run:.4} s/run | eff var·t {:.6} | bias {bias:+.5}",
        var * t_run
    );
    assert!(ctx.take_errors().is_empty());
}
