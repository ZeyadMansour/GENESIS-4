# Benchmarks

## Methodology (applies from M1)

* Report hardware (GPU, driver, OS, browser version) with every number.
* Warm up for 2 s before measuring; report the median of 5 runs.
* Metrics: rays/s (primary + secondary), ms per sample per megapixel, peak GPU
  memory, BVH build time, scene load time.
* Native numbers use `glint bench` (M1+) with `timestamp-query` where
  available. Web numbers come from the demo's benchmark mode.
* Software adapters (lavapipe, SwiftShader) are for correctness only and must
  never be quoted as performance.

## M0 sanity numbers (software adapter, correctness only)

| Run | Adapter | Result |
|---|---|---|
| `glint selftest` (1,048,576 hashes) | lavapipe (LLVM 20, Mesa 25.2.8), Vulkan | 0 mismatches, ~30 ms total incl. compile + readback |
| `glint hello` 640×360 × 64 spp | lavapipe | ~108 ms |
| browser self-test (1,048,576 hashes) | Chromium headless, SwiftShader WebGPU | 0 mismatches, ~92 ms |
