//! M5 neural denoiser gates.
//!
//! 1. The GPU convolution chain reproduces the PyTorch forward pass recorded in
//!    `tests/data/denoise_nn_testvec.bin` (same weights, same 10-channel input).
//! 2. On the Cornell box (not in the training distribution) the neural denoiser improves on the
//!    noisy input it was given, and is compared against the fallback denoiser.
//!
//! Skips when no adapter is available, as the other GPU tests do.

use glint_core::{RenderSettings, Scene, metrics};
use glint_gpu::neural::{Weights, infer_raw};
use glint_gpu::{ContextOptions, GpuContext, PathTracer, PathTracerOptions};

const W: u32 = 128;
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/golden/cornell_128_mitsuba_32768spp.pfm"
);
const TESTVEC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/denoise_nn_testvec.bin"
);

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

/// Display transform used for comparisons (Reinhard then 2.2 gamma).
fn display(img: &[f32]) -> Vec<f32> {
    img.iter()
        .map(|&x| {
            let v = x.max(0.0);
            (v / (1.0 + v)).powf(1.0 / 2.2)
        })
        .collect()
}

/// Parse `GLNT` test vector: (w, h, input H*W*10, expected H*W*3), little-endian f32.
fn read_testvec(bytes: &[u8]) -> (u32, u32, Vec<f32>, Vec<f32>) {
    assert_eq!(&bytes[..4], b"GLNT", "not a test vector");
    let rd = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    assert_eq!(rd(4), 1, "unsupported test vector version");
    let (w, h) = (rd(8), rd(12));
    let n_in = (w * h * 10) as usize;
    let n_out = (w * h * 3) as usize;
    let floats: Vec<f32> = bytes[16..]
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    assert_eq!(floats.len(), n_in + n_out, "test vector size mismatch");
    (w, h, floats[..n_in].to_vec(), floats[n_in..].to_vec())
}

#[test]
fn gpu_convolution_matches_pytorch_forward_pass() {
    let Some(ctx) = ctx() else { return };
    let weights = Weights::embedded().expect("embedded weights");
    let bytes = std::fs::read(TESTVEC).expect("tests/data/denoise_nn_testvec.bin");
    let (w, h, input, expected) = read_testvec(&bytes);

    // `infer_raw` returns the residual; the network output adds back the noisy RGB input.
    let residual = pollster::block_on(infer_raw(&ctx, &weights, &input, w, h)).unwrap();
    {
        let e = ctx.take_errors();
        assert!(e.is_empty(), "GPU errors: {e:?}");
    }
    let mut max_err = 0f32;
    for p in 0..(w * h) as usize {
        for c in 0..3 {
            let got = input[p * 10 + c] + residual[p * 3 + c];
            max_err = max_err.max((got - expected[p * 3 + c]).abs());
        }
    }
    eprintln!("GPU vs PyTorch max abs error: {max_err:.2e}");
    assert!(
        max_err < 1e-3,
        "GPU output deviates from PyTorch by {max_err}"
    );
}

#[test]
fn neural_denoiser_improves_on_cornell_and_reports_fallback() {
    let Some(ctx) = ctx() else { return };
    let reference = match glint_io::read_pfm(GOLDEN) {
        Ok((gw, gh, img)) if (gw, gh) == (W, W) => img,
        _ => {
            eprintln!("skipping: golden image unavailable");
            return;
        }
    };
    let settings = RenderSettings {
        width: W,
        height: W,
        seed: 41,
    };
    let opts = PathTracerOptions {
        denoise: true,
        denoise_neural: true,
        ..Default::default()
    };
    let mut pt =
        pollster::block_on(PathTracer::new(&ctx, &Scene::cornell_box(), settings, opts)).unwrap();
    pt.render_samples(&ctx, 16);
    let noisy = pollster::block_on(pt.read_image(&ctx)).unwrap();
    let fallback = pollster::block_on(pt.denoised(&ctx)).unwrap();
    let neural = pollster::block_on(pt.denoised_neural(&ctx)).unwrap();
    {
        let e = ctx.take_errors();
        assert!(e.is_empty(), "GPU errors: {e:?}");
    }
    assert!(
        neural.iter().all(|v| v.is_finite()),
        "non-finite neural output"
    );

    let r = display(&reference);
    let n = W as usize;
    let score = |img: &[f32]| {
        let d = display(img);
        (metrics::psnr(&d, &r, 1.0), metrics::ssim(&d, &r, n, n, 1.0))
    };
    let (p_noisy, s_noisy) = score(&noisy);
    let (p_fb, s_fb) = score(&fallback);
    // `denoised_neural` already returns display values (Reinhard + gamma), so it is not re-mapped.
    let (p_nn, s_nn) = (
        metrics::psnr(&neural, &r, 1.0),
        metrics::ssim(&neural, &r, n, n, 1.0),
    );
    eprintln!("16 spp Cornell (display domain):");
    eprintln!("  noisy    PSNR {p_noisy:.2} dB  SSIM {s_noisy:.4}");
    eprintln!("  fallback PSNR {p_fb:.2} dB  SSIM {s_fb:.4}");
    eprintln!("  neural   PSNR {p_nn:.2} dB  SSIM {s_nn:.4}");
    assert!(
        p_nn > p_noisy,
        "neural denoiser does not beat the noisy input"
    );
}

#[test]
fn neural_pipeline_on_training_distribution_scene() {
    // Same generator and seed as the first held-out scene (seed 100000) used for training, so the
    // expected behaviour is the PyTorch held-out score rather than an out-of-distribution one.
    let Some(ctx) = ctx() else { return };
    let scene = Scene::random_room(100_000);
    let settings = RenderSettings {
        width: W,
        height: W,
        seed: 2 * 100_000 + 1,
    };
    let opts = PathTracerOptions {
        denoise: true,
        denoise_neural: true,
        ..Default::default()
    };
    let mut pt = pollster::block_on(PathTracer::new(&ctx, &scene, settings, opts)).unwrap();
    pt.render_samples(&ctx, 16);
    let noisy = pollster::block_on(pt.read_image(&ctx)).unwrap();
    let neural = pollster::block_on(pt.denoised_neural(&ctx)).unwrap();
    assert!(ctx.take_errors().is_empty());

    let ref_settings = RenderSettings {
        width: W,
        height: W,
        seed: 2 * 100_000 + 2,
    };
    let mut rp = pollster::block_on(PathTracer::new(
        &ctx,
        &scene,
        ref_settings,
        PathTracerOptions::default(),
    ))
    .unwrap();
    rp.render_samples(&ctx, 384);
    let reference = pollster::block_on(rp.read_image(&ctx)).unwrap();

    let r = display(&reference);
    let n = W as usize;
    let (dn, dz) = (display(&noisy), neural.clone());
    eprintln!(
        "training-distribution scene: PSNR noisy {:.2} dB -> neural {:.2} dB; SSIM {:.4} -> {:.4}",
        metrics::psnr(&dn, &r, 1.0),
        metrics::psnr(&dz, &r, 1.0),
        metrics::ssim(&dn, &r, n, n, 1.0),
        metrics::ssim(&dz, &r, n, n, 1.0),
    );
}

#[test]
fn cpu_packed_input_isolates_gpu_io_kernels() {
    // Build the 10-channel input on the CPU from the same features the dataset used, run the
    // conv chain, and compare with the GPU pack/finish path. Localises a bug to pack/finish.
    let Some(ctx) = ctx() else { return };
    let weights = Weights::embedded().expect("embedded weights");
    let scene = Scene::random_room(100_000);
    let settings = RenderSettings {
        width: W,
        height: W,
        seed: 2 * 100_000 + 1,
    };
    let opts = PathTracerOptions {
        denoise: true,
        denoise_neural: true,
        ..Default::default()
    };
    let mut pt = pollster::block_on(PathTracer::new(&ctx, &scene, settings, opts)).unwrap();
    pt.render_samples(&ctx, 16);
    let f = pollster::block_on(pt.features(&ctx)).unwrap();
    let gpu = pollster::block_on(pt.denoised_neural(&ctx)).unwrap();

    let disp = |x: f32| {
        let v = x.max(0.0);
        (v / (1.0 + v)).powf(1.0 / 2.2)
    };
    let p = (W * W) as usize;
    let mut input = vec![0f32; p * 10];
    for i in 0..p {
        for c in 0..3 {
            input[i * 10 + c] = disp(f.noisy[i * 3 + c]);
            input[i * 10 + 3 + c] = f.albedo[i * 3 + c];
            input[i * 10 + 6 + c] = f.normal[i * 3 + c] * 0.5 + 0.5;
        }
        let d = f.depth[i];
        input[i * 10 + 9] = d / (1.0 + d);
    }
    let residual = pollster::block_on(infer_raw(&ctx, &weights, &input, W, W)).unwrap();
    let cpu: Vec<f32> = (0..p * 3)
        .map(|k| input[(k / 3) * 10 + k % 3] + residual[k])
        .collect();

    let max_gap = cpu
        .iter()
        .zip(&gpu)
        .map(|(a, b)| (a - b).abs())
        .fold(0f32, f32::max);
    let gpu_res_first: Vec<f32> = gpu.iter().take(6).copied().collect();
    let cpu_first: Vec<f32> = cpu.iter().take(6).copied().collect();
    eprintln!("CPU-packed vs GPU neural max gap {max_gap:.4}");
    eprintln!("first pixels GPU {gpu_res_first:?}");
    eprintln!("first pixels CPU {cpu_first:?}");
    assert!(
        max_gap < 1e-4,
        "GPU pack/finish deviates from the CPU reference by {max_gap}"
    );
    assert!(ctx.take_errors().is_empty());
}

/// Held-out builtin scenes (same seeds and references as the fallback's held-out test). Neural
/// output is compared against the fallback and the noisy input. Ignored: renders 1024 spp.
#[test]
#[ignore]
fn heldout_scenes_neural_vs_fallback() {
    let Some(ctx) = ctx() else { return };
    for name in ["furnace-inside", "glass-edge", "glass-prism"] {
        let scene = Scene::builtin(name).expect("builtin scene");
        let opts = PathTracerOptions {
            denoise: true,
            denoise_neural: true,
            ..Default::default()
        };
        let settings = RenderSettings {
            width: W,
            height: W,
            seed: 78,
        };
        let mut pt = pollster::block_on(PathTracer::new(&ctx, &scene, settings, opts)).unwrap();
        pt.render_samples(&ctx, 16);
        let noisy = pollster::block_on(pt.read_image(&ctx)).unwrap();
        let fallback = pollster::block_on(pt.denoised(&ctx)).unwrap();
        let neural = pollster::block_on(pt.denoised_neural(&ctx)).unwrap();

        let ref_settings = RenderSettings {
            width: W,
            height: W,
            seed: 77,
        };
        let mut rp = pollster::block_on(PathTracer::new(
            &ctx,
            &scene,
            ref_settings,
            PathTracerOptions::default(),
        ))
        .unwrap();
        rp.render_samples(&ctx, 1024);
        let reference = pollster::block_on(rp.read_image(&ctx)).unwrap();
        assert!(ctx.take_errors().is_empty());

        let r = display(&reference);
        let n = W as usize;
        let dn = display(&noisy);
        let df = display(&fallback);
        eprintln!(
            "{name:<15} PSNR noisy {:.2} | fallback {:.2} | neural {:.2} dB; \
             SSIM {:.4} | {:.4} | {:.4}",
            metrics::psnr(&dn, &r, 1.0),
            metrics::psnr(&df, &r, 1.0),
            metrics::psnr(&neural, &r, 1.0),
            metrics::ssim(&dn, &r, n, n, 1.0),
            metrics::ssim(&df, &r, n, n, 1.0),
            metrics::ssim(&neural, &r, n, n, 1.0),
        );
    }
}

/// Writes display-domain RGB float32 images (128x128, row-major, little-endian) for FLIP scoring:
/// `<scene>_{reference,noisy,fallback,neural}.f32` into `GLINT_DUMP_DIR`. Ignored: renders 1024 spp.
#[test]
#[ignore]
fn dump_heldout_images_for_flip() {
    let Some(ctx) = ctx() else { return };
    let Ok(dir) = std::env::var("GLINT_DUMP_DIR") else {
        eprintln!("skipping: GLINT_DUMP_DIR not set");
        return;
    };
    let mut scenes: Vec<(&str, Scene)> = vec![("cornell", Scene::cornell_box())];
    for name in ["furnace-inside", "glass-edge", "glass-prism"] {
        scenes.push((name, Scene::builtin(name).expect("builtin scene")));
    }
    let write = |path: String, img: &[f32]| {
        let bytes: Vec<u8> = img.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(path, bytes).unwrap();
    };
    for (name, scene) in scenes {
        let opts = PathTracerOptions {
            denoise: true,
            denoise_neural: true,
            ..Default::default()
        };
        let settings = RenderSettings {
            width: W,
            height: W,
            seed: 78,
        };
        let mut pt = pollster::block_on(PathTracer::new(&ctx, &scene, settings, opts)).unwrap();
        pt.render_samples(&ctx, 16);
        let noisy = pollster::block_on(pt.read_image(&ctx)).unwrap();
        let fallback = pollster::block_on(pt.denoised(&ctx)).unwrap();
        let neural = pollster::block_on(pt.denoised_neural(&ctx)).unwrap();
        let ref_settings = RenderSettings {
            width: W,
            height: W,
            seed: 77,
        };
        let mut rp = pollster::block_on(PathTracer::new(
            &ctx,
            &scene,
            ref_settings,
            PathTracerOptions::default(),
        ))
        .unwrap();
        rp.render_samples(&ctx, 1024);
        let reference = pollster::block_on(rp.read_image(&ctx)).unwrap();
        write(format!("{dir}/{name}_reference.f32"), &display(&reference));
        write(format!("{dir}/{name}_noisy.f32"), &display(&noisy));
        write(format!("{dir}/{name}_fallback.f32"), &display(&fallback));
        write(format!("{dir}/{name}_neural.f32"), &neural);
    }
    assert!(ctx.take_errors().is_empty());
}
