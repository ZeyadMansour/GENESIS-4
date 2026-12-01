# Glint

A browser-native, physically based, progressive **path tracer** built on
**WebGPU**. Rust core (compiled natively and to WASM), WGSL shaders and a thin
TypeScript API.

> Status: **M2 — first slice** (NEE + MIS, GGX BSDF, glTF import, ACES). M2 is not
> complete: see [`docs/reports/M2.md`](docs/reports/M2.md) for what remains.
> Previously: **M1 — Minimal path tracer** complete. A progressive, BVH-accelerated
> diffuse path tracer renders the Cornell box on native and in the browser and
> agrees with Mitsuba 3 (see [`docs/validation.md`](docs/validation.md)).
> Reports: [`M0`](docs/reports/M0.md), [`M1`](docs/reports/M1.md). Next: M2.

## Layout

```
crates/
  glint-core      scene, BVH, CPU intersection, metrics, GPU-shared structs, hashing
  glint-gpu       wgpu device, capabilities, device-loss, kernels, readback
  glint-shaders   WGSL sources + #include/#define/#ifdef preprocessor + naga validation
  glint-spectral  spectral rendering (M3)
  glint-denoise   denoisers (M5)
  glint-io        PNG output (glTF/HDRI/EXR from M2)
  glint-web       wasm-bindgen bindings
  glint-cli       `glint` native CLI
web/              TypeScript API (src/glint.ts) + demo + browser smoke test
docs/             BRIEF.md (standing brief), architecture, web, benchmarks, reports, research
scripts/          build-web.sh, third_party.py
```

## Quick start

Native (needs a Vulkan/Metal/DX12 GPU, or Mesa lavapipe):

```sh
cargo run -p glint-cli -- info        # adapter, features, limits
cargo run -p glint-cli -- selftest    # GPU vs CPU hash kernel, bit-exact
cargo run -p glint-cli -- hello --out hello.png --samples 64
cargo run --release -p glint-cli -- render --scene cornell --spp 256 --out cornell.png
cargo run --release -p glint-cli -- compare a.pfm b.pfm   # RMSE, relMSE, PSNR, SSIM
tests/scripts/fetch_assets.sh && cargo run --release -p glint-cli -- render --gltf tests/assets/DamagedHelmet.glb --light 4 --tonemap aces --out helmet.png
GLINT_REQUIRE_GPU=1 cargo test --workspace
```

Browser (Chrome/Edge 113+):

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130   # must match Cargo.lock
cd web && npm install
npm run wasm          # or wasm:release
npm run dev           # http://localhost:5173
```

## Using the API (M0 surface)

```ts
import { Glint } from './glint';
const glint = await Glint.create(canvas, { onProgress: ({ samples }) => {} });
console.log(glint.capabilities);
await glint.selfTest();      // { passed, mismatches, ms, ... }
glint.start();               // time-budgeted progressive loop
glint.reset(); glint.stop(); glint.dispose();
```

Device loss is recovered automatically (the engine rebuilds on the same
canvas). `loadScene`, `setEnvironment`, camera and export arrive in M2–M7.

## Licence

MIT OR Apache-2.0. Dependencies: [`THIRD_PARTY.md`](THIRD_PARTY.md).
