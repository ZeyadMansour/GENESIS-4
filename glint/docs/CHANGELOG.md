# Changelog

## M0 — Foundation (2026-12-01)

* Cargo workspace with the eight crates from the brief (§5.1) under `glint/`.
* WGSL preprocessor: `#include` (once-only), `#define`, `#ifdef/#ifndef/#else/#endif`,
  plus a line map for errors in the original source. Shaders are embedded at build time.
* naga validation of every kernel in every define variant, and CPU/WGSL struct layout tests.
* `GpuContext`: capability detection, raised storage limits, device-lost and
  uncaptured-error tracking, error scopes, and async readback on both targets.
* Hash self-test kernel, bit-exact against the CPU on native (lavapipe/Vulkan)
  and in Chromium (SwiftShader WebGPU), using watchdog-safe chunked dispatch
  with dynamic uniform offsets.
* Hello renderer: compute-rasterised, jittered progressive accumulation into an
  f32 buffer, plus a resolve/present pass (sRGB OETF applied in-shader for UNORM canvases).
* `glint` CLI: `info`, `selftest`, `hello`.
* TypeScript API (`Glint.create`, `selfTest`, `start/stop/reset`, `readPixel`,
  `dispose`, automatic device-loss recovery) and demo page.
* CI: fmt, clippy (`-D warnings`, native and wasm32), tests with GPU required
  on lavapipe, license audit, CLI render artifact, WASM release build, and a
  headless Chromium WebGPU smoke test.
