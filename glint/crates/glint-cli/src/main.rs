//! `glint` — native CLI for development, validation and benchmarking.
//!
//! ```text
//! glint info                       adapter, backend, features and limits
//! glint selftest [--count N] [--seed S]
//!                                  GPU hash kernel vs CPU, bit-exact
//! glint render [--scene NAME] [--width W] [--height H] [--spp N] [--bounces N]
//!              [--brute] [--tile T] [--out F.png] [--pfm F.pfm]
//!                                  path trace a built-in scene
//! glint compare TEST.pfm REF.pfm   RMSE, relMSE, PSNR, SSIM, mean RGB
//! glint scene-dump NAME [--width W] [--height H] [--bounces N]
//!                                  scene JSON for the Mitsuba reference script
//! glint hello [--out F] [--samples N] [--width W] [--height H] [--seed S]
//!                                  render the M0 triangle to PNG
//! ```
//! Logging: `RUST_LOG=info glint ...`. Backend override: `WGPU_BACKEND=vulkan`.

use std::{process::ExitCode, time::Instant};

use glint_core::RenderSettings;
use glint_core::{Scene, metrics, settings::DEFAULT_MAX_BOUNCES};
use glint_gpu::{
    ContextOptions, GpuContext, GpuError, PathTracer, PathTracerOptions, hello::HelloRenderer,
    selftest,
};

const USAGE: &str = "usage: glint <info|selftest|hello|render|compare|scene-dump> [options]\n\
  render:   --scene cornell|furnace|furnace-0.5|furnace-inside (default cornell)\n\
            --width W --height H --spp N --bounces N --tile T --brute --no-nee --wavefront\n\
            --gltf FILE (glTF scene, framed with an overhead light; --light L --env E)\n\
            --tonemap clamp|aces\n\
            --hdri FILE.hdr (equirectangular environment, importance sampled) | --sky\n\
            --out FILE.png --pfm FILE.pfm\n\
  compare:  TEST.pfm REF.pfm\n\
  scene-dump: NAME [--width W --height H --bounces N]\n\
  selftest: --count N (default 1048576) --seed S\n\
  hello:    --out FILE (default hello.png) --samples N (default 64)\n\
            --width W --height H --seed S";

/// Minimal `--flag value` parser (keeps the CLI dependency-free).
struct Args(Vec<String>);

impl Args {
    fn has(&self, flag: &str) -> bool {
        self.0.iter().any(|a| a == flag)
    }

    fn opt(&self, flag: &str) -> Option<&str> {
        let i = self.0.iter().position(|a| a == flag)?;
        self.0.get(i + 1).map(String::as_str)
    }

    fn get<T: std::str::FromStr>(&self, flag: &str, default: T) -> Result<T, String> {
        match self.0.iter().position(|a| a == flag) {
            None => Ok(default),
            Some(i) => self
                .0
                .get(i + 1)
                .ok_or(format!("{flag} needs a value"))?
                .parse()
                .map_err(|_| format!("invalid value for {flag}")),
        }
    }
}

/// Applies `--conductor R`: every material becomes a metal with roughness R
/// (metallic 1, albedo as F0). Used for the Mitsuba conductor comparison.
fn apply_conductor(args: &Args, materials: &mut [glint_core::Material]) -> Result<(), String> {
    let Some(v) = args.opt("--conductor") else {
        return Ok(());
    };
    let r: f32 = v
        .parse()
        .map_err(|_| "--conductor expects a roughness in [0, 1]".to_string())?;
    for m in materials.iter_mut() {
        m.metallic = 1.0;
        m.roughness = r;
        // Constant factors only: texture-driven metallic/roughness would differ from Mitsuba's constant metal.
        m.mr_tex = None;
    }
    Ok(())
}

/// Applies `--cam ex,ey,ez:tx,ty,tz` (vertical fov kept) to a framed camera.
fn apply_cam_override(args: &Args, camera: &mut glint_core::Camera) -> Result<(), String> {
    let Some(spec) = args.opt("--cam") else {
        return Ok(());
    };
    let nums: Vec<f32> = spec
        .split([',', ':'])
        .map(|v| v.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("--cam expects ex,ey,ez:tx,ty,tz, got '{spec}'"))?;
    if nums.len() != 6 {
        return Err(format!("--cam expects six numbers, got {}", nums.len()));
    }
    camera.origin = [nums[0], nums[1], nums[2]];
    camera.target = [nums[3], nums[4], nums[5]];
    Ok(())
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = argv.first().cloned() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let args = Args(argv[1..].to_vec());
    let result = pollster::block_on(run(&cmd, &args));
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn context() -> Result<GpuContext, GpuError> {
    GpuContext::new(&ContextOptions {
        allow_software: true,
        ..Default::default()
    })
    .await
}

async fn run(cmd: &str, args: &Args) -> Result<bool, String> {
    match cmd {
        "info" => {
            let ctx = context().await.map_err(|e| e.to_string())?;
            println!("{}", ctx.caps.summary());
            Ok(true)
        }
        "selftest" => {
            let count: u32 = args.get("--count", 1 << 20)?;
            let seed: u32 = args.get("--seed", glint_core::settings::DEFAULT_SEED)?;
            let ctx = context().await.map_err(|e| e.to_string())?;
            let t = Instant::now();
            let r = selftest::run_hash_selftest(&ctx, count, seed)
                .await
                .map_err(|e| e.to_string())?;
            println!(
                "selftest on {} ({}): {} values, {} dispatch(es), {} mismatches, {:.1} ms",
                ctx.caps.adapter_name,
                ctx.caps.backend,
                r.count,
                r.dispatches,
                r.mismatches,
                t.elapsed().as_secs_f64() * 1e3
            );
            if let Some((i, g, c)) = r.first_mismatch {
                println!("first mismatch at {i}: gpu={g:#010x} cpu={c:#010x}");
            }
            println!("{}", if r.passed() { "PASS" } else { "FAIL" });
            Ok(r.passed())
        }
        "hello" => {
            let d = RenderSettings::default();
            let settings = RenderSettings {
                width: args.get("--width", d.width)?,
                height: args.get("--height", d.height)?,
                seed: args.get("--seed", d.seed)?,
            };
            let samples: u32 = args.get("--samples", 64)?;
            let out: String = args.get("--out", "hello.png".to_string())?;
            let ctx = context().await.map_err(|e| e.to_string())?;
            let mut r = HelloRenderer::new(&ctx, settings, None)
                .await
                .map_err(|e| e.to_string())?;
            let t = Instant::now();
            r.render_samples(&ctx, samples);
            let accum = r.read_accum(&ctx).await.map_err(|e| e.to_string())?;
            let ms = t.elapsed().as_secs_f64() * 1e3;
            let rgba = glint_io::resolve_accum_to_srgb8(&accum);
            glint_io::write_png_rgba8(&out, settings.width, settings.height, &rgba)
                .map_err(|e| e.to_string())?;
            println!(
                "wrote {out}: {}x{} @ {samples} spp in {ms:.1} ms on {} ({})",
                settings.width, settings.height, ctx.caps.adapter_name, ctx.caps.backend
            );
            let errs = ctx.take_errors();
            if !errs.is_empty() {
                return Err(format!("GPU errors: {errs:?}"));
            }
            Ok(true)
        }
        "render" => {
            let (name, mut scene) = match args.opt("--gltf") {
                Some(path) => {
                    let mut g = glint_io::gltf::load(path).map_err(|e| e.to_string())?;
                    let light: f32 = args.get("--light", 40.0)?;
                    let env: f32 = args.get("--env", 0.05)?;
                    g.frame(light, env);
                    (path.to_string(), g.scene)
                }
                None => {
                    let name: String = args.get("--scene", "cornell".to_string())?;
                    let scene = Scene::builtin(&name).ok_or(format!(
                        "unknown scene '{name}' (try {:?})",
                        Scene::BUILTIN_NAMES
                    ))?;
                    (name, scene)
                }
            };
            if args.has("--diffuse-only") {
                // Lambert materials only: lets Glint and Mitsuba (whose BSDFs differ) be compared.
                for m in scene.materials.iter_mut() {
                    m.metallic = 0.0;
                    m.roughness = 1.0;
                    m.specular = 0.0;
                }
            }
            if let Some(v) = args.opt("--flat-albedo") {
                // Constant albedo, textures removed: isolates transport from texture shading.
                let a: f32 = v
                    .parse()
                    .map_err(|_| "--flat-albedo expects a number".to_string())?;
                for m in scene.materials.iter_mut() {
                    m.albedo = [a; 3];
                    m.base_tex = None;
                }
            }
            apply_conductor(args, &mut scene.materials)?;
            apply_cam_override(args, &mut scene.camera)?;
            if let Some(path) = args.opt("--hdri") {
                scene.envmap = Some(glint_io::hdr::read_hdr(path).map_err(|e| e.to_string())?);
            } else if args.has("--sky") {
                // Sun high in the sky, towards +x and +z (procedural clear sky).
                scene.envmap = Some(glint_core::envmap::EnvMap::procedural_sky(
                    512,
                    256,
                    [0.5, 0.8, 0.3],
                    40.0,
                ));
            }
            let tonemap = match args.get("--tonemap", "clamp".to_string())?.as_str() {
                "clamp" => glint_io::Tonemap::Clamp,
                "aces" => glint_io::Tonemap::Aces,
                "agx" => glint_io::Tonemap::Agx,
                other => return Err(format!("unknown tonemap '{other}' (clamp|aces|agx)")),
            };
            let d = RenderSettings::default();
            let settings = RenderSettings {
                width: args.get("--width", 256)?,
                height: args.get("--height", 256)?,
                seed: args.get("--seed", d.seed)?,
            };
            let spp: u32 = args.get("--spp", 64)?;
            // --preview: two bounces; --ray-traced: one bounce (direct light, no GI).
            // --bounces overrides either (see PathTracerOptions::preview / ray_traced).
            let default_bounces = if args.has("--ray-traced") {
                PathTracerOptions::ray_traced().max_bounces
            } else if args.has("--preview") {
                PathTracerOptions::preview().max_bounces
            } else {
                DEFAULT_MAX_BOUNCES
            };
            let opts = PathTracerOptions {
                max_bounces: args.get("--bounces", default_bounces)?,
                use_bvh: !args.has("--brute"),
                use_nee: !args.has("--no-nee"),
                wavefront: args.has("--wavefront"),
                spectral: args.has("--spectral"),
                count_rays: args.has("--count-rays"),
                // --no-mips samples only level 0, for isolating mip selection in comparisons.
                mipmaps: !args.has("--no-mips"),
                tile_size: args.get("--tile", glint_core::settings::DEFAULT_TILE_SIZE_PX)?,
                ..Default::default()
            };
            let ctx = context().await.map_err(|e| e.to_string())?;
            let mut pt = PathTracer::new(&ctx, &scene, settings, opts)
                .await
                .map_err(|e| e.to_string())?;
            pt.clear_ray_counts(&ctx);
            let t = Instant::now();
            pt.render_samples(&ctx, spp);
            let img = pt.read_image(&ctx).await.map_err(|e| e.to_string())?;
            let ms = t.elapsed().as_secs_f64() * 1e3;
            let rays = if opts.count_rays {
                Some(pt.ray_count(&ctx).await.map_err(|e| e.to_string())?)
            } else {
                None
            };
            if args.has("--json") {
                // One machine-readable line for benchmark tables (see docs/benchmarks.md).
                let mode = if opts.wavefront {
                    "wavefront"
                } else {
                    "megakernel"
                };
                let mpx_spp_s = settings.pixel_count() as f64 * spp as f64 / (ms / 1e3) / 1e6;
                // Rays are reported only when counted (megakernel, --count-rays).
                let rays_field = match rays {
                    Some(n) => format!(",\"rays\":{n},\"rays_per_s\":{:.0}", n as f64 / (ms / 1e3)),
                    None => String::new(),
                };
                println!(
                    "{{\"scene\":\"{name}\",\"width\":{},\"height\":{},\"spp\":{spp},\"bounces\":{},\"mode\":\"{mode}\",\"spectral\":{},\"tile\":{},\"ms\":{ms:.3},\"mpx_spp_per_s\":{mpx_spp_s:.3}{rays_field},\"adapter\":\"{}\",\"backend\":\"{}\"}}",
                    settings.width,
                    settings.height,
                    opts.max_bounces,
                    opts.spectral,
                    opts.tile_size,
                    ctx.caps.adapter_name,
                    ctx.caps.backend
                );
            } else {
                println!(
                    "{name}: {}x{} @ {spp} spp, {} tiles/sample, {} rendered in {ms:.0} ms on {} ({})",
                    settings.width,
                    settings.height,
                    pt.tile_count(),
                    if opts.use_bvh { "BVH" } else { "brute force" },
                    ctx.caps.adapter_name,
                    ctx.caps.backend
                );
            }
            if let Some(path) = args.opt("--out") {
                let exposure: f32 = args.get("--exposure", 1.0)?;
                let accum: Vec<[f32; 4]> = img
                    .chunks_exact(3)
                    .map(|p| [p[0] * exposure, p[1] * exposure, p[2] * exposure, 1.0])
                    .collect();
                let rgba = glint_io::resolve_accum_to_srgb8_with(&accum, tonemap);
                glint_io::write_png_rgba8(path, settings.width, settings.height, &rgba)
                    .map_err(|e| e.to_string())?;
            }
            if let Some(path) = args.opt("--pfm") {
                glint_io::write_pfm(path, settings.width, settings.height, &img)
                    .map_err(|e| e.to_string())?;
            }
            let errs = ctx.take_errors();
            if !errs.is_empty() {
                return Err(format!("GPU errors: {errs:?}"));
            }
            Ok(true)
        }
        "compare" => {
            let (a, b) = match (args.0.first(), args.0.get(1)) {
                (Some(a), Some(b)) => (a, b),
                _ => return Err(USAGE.to_string()),
            };
            let (wa, ha, ia) = glint_io::read_pfm(a).map_err(|e| e.to_string())?;
            let (wb, hb, ib) = glint_io::read_pfm(b).map_err(|e| e.to_string())?;
            if (wa, ha) != (wb, hb) {
                return Err(format!("size mismatch: {wa}x{ha} vs {wb}x{hb}"));
            }
            let (m_t, m_r) = (metrics::mean_rgb(&ia), metrics::mean_rgb(&ib));
            println!("rmse     {:.6}", metrics::rmse(&ia, &ib));
            println!("rel_mse  {:.6}", metrics::rel_mse(&ia, &ib));
            println!("psnr     {:.2} dB (peak 1.0)", metrics::psnr(&ia, &ib, 1.0));
            println!(
                "ssim     {:.4}",
                metrics::ssim(&ia, &ib, wa as usize, ha as usize, 1.0)
            );
            println!("mean rgb test {m_t:.4?}  ref {m_r:.4?}");
            Ok(true)
        }
        "export-mitsuba" => {
            // Glint scene -> Mitsuba-readable directory (see glint_io::mitsuba).
            let path = args
                .opt("--gltf")
                .ok_or("export-mitsuba needs --gltf FILE")?;
            let dir = args.opt("--dir").ok_or("export-mitsuba needs --dir DIR")?;
            let mut g = glint_io::gltf::load(path).map_err(|e| e.to_string())?;
            g.frame(args.get("--light", 4.0)?, args.get("--env", 0.05)?);
            // Same camera as the Glint render, so the two references see one view.
            apply_conductor(args, &mut g.scene.materials)?;
            apply_cam_override(args, &mut g.scene.camera)?;
            if args.has("--diffuse-only") {
                for m in g.scene.materials.iter_mut() {
                    m.metallic = 0.0;
                    m.roughness = 1.0;
                    m.specular = 0.0;
                }
            }
            if let Some(v) = args.opt("--flat-albedo") {
                let a: f32 = v
                    .parse()
                    .map_err(|_| "--flat-albedo expects a number".to_string())?;
                for m in g.scene.materials.iter_mut() {
                    m.albedo = [a; 3];
                    m.base_tex = None;
                }
            }
            let (w, h) = (args.get("--width", 256u32)?, args.get("--height", 256u32)?);
            glint_io::mitsuba::export(&g.scene, dir, w, h).map_err(|e| e.to_string())?;
            println!("exported {} triangles to {dir}", g.scene.triangles.len());
            Ok(true)
        }
        "scene-dump" => {
            let name = args.0.first().ok_or(USAGE)?;
            let scene = Scene::builtin(name).ok_or(format!("unknown scene '{name}'"))?;
            print!(
                "{}",
                scene.to_json(
                    args.get("--width", 256)?,
                    args.get("--height", 256)?,
                    args.get("--bounces", DEFAULT_MAX_BOUNCES)?
                )
            );
            Ok(true)
        }
        _ => Err(format!("unknown command '{cmd}'\n{USAGE}")),
    }
}
