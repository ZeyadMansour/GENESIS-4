//! `glint` — native CLI for development, validation and benchmarking.
//!
//! ```text
//! glint info                       adapter, backend, features and limits
//! glint selftest [--count N] [--seed S]
//!                                  GPU hash kernel vs CPU, bit-exact
//! glint hello [--out F] [--samples N] [--width W] [--height H] [--seed S]
//!                                  render the M0 triangle to PNG
//! ```
//! Logging: `RUST_LOG=info glint ...`. Backend override: `WGPU_BACKEND=vulkan`.

use std::{process::ExitCode, time::Instant};

use glint_core::RenderSettings;
use glint_gpu::{ContextOptions, GpuContext, GpuError, hello::HelloRenderer, selftest};

const USAGE: &str = "usage: glint <info|selftest|hello> [options]\n\
  selftest: --count N (default 1048576) --seed S\n\
  hello:    --out FILE (default hello.png) --samples N (default 64)\n\
            --width W --height H --seed S";

/// Minimal `--flag value` parser (keeps the CLI dependency-free).
struct Args(Vec<String>);

impl Args {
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
        _ => Err(format!("unknown command '{cmd}'\n{USAGE}")),
    }
}
