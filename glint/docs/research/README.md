# Research notes

One write-up per technique (brief §5.6): manifold NEE, path guiding, neural
importance sampling, and the denoiser. Each note covers the method and its
citations, the WebGPU-specific design, the validation against reference, and
equal-time / equal-sample convergence comparisons against the baseline.

## M6 summary

Scene: `glass-water-caustic`. Metric: per-pixel luminance variance over the
floor region under the water sphere (24 seeds; software adapter timings).

| Technique | Note | Unbiased (vs baseline, 16 × 512 spp) | Equal spp | Equal time |
|---|---|---|---|---|
| Manifold NEE (planar, MIS) | [manifold-nee.md](manifold-nee.md) | +0.3σ | 6.47× | **3.1–3.4×** software; ≈4.6× iPhone (derived) |
| Path guiding | [path-guiding.md](path-guiding.md) | −0.4σ | 0.93× | 0.43× software; ≈0.47× iPhone |
| MNEE + guiding | both | +1.1σ | 5.52× | 2.24× software; ≈2.3× iPhone |

M6's acceptance criterion (measurable equal-time variance reduction on the
glass-and-water caustic scene) is met by manifold NEE. Path guiding is
implemented and unbiased but does not help on this scene; the note records why
and what might change that.
