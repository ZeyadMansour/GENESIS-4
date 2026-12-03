# Manifold next-event estimation for a glass-sphere caustic (M6, stage 2)

Status: CPU reference implemented and validated (`glint-core/src/manifold.rs`). Equal-time
variance reduction is **not** achieved by this estimator yet. The GPU port is not started.

## Method

Chain: x1 (diffuse floor point, fixed), x2 (sphere entry), x3 (sphere exit), y (light point, sampled).

- **Constraint.** Half-vector constraint of Jakob & Marschner 2012, Eqs. 6–7, at each of x2 and x3,
  projected to the tangent plane. Its zeros are the refractive chains. Newton's method on the sphere
  surfaces, with the Jacobian by central differences (Jakob & Marschner 2012, Eq. 2; Zeltner et al. 2020,
  Eq. 2).
- **Physical validity.** A converged root is accepted only if the chain enters from outside, leaves from
  inside, and both interactions obey Snell's law in the direction the chain follows. The half-vector form
  alone also admits back-facing roots (Zeltner et al. 2020, §4.4).
- **Generalized geometry factor.** G(x1 ↔ x2 ↔ x3 ↔ y) = |det P2 A⁻¹ B| · G(x1 ↔ x2) (Jakob & Marschner
  2012, Eq. 9). A = ∂C/∂(x2, x3), B = ∂C/∂y, G(x1 ↔ x2) = |n1·ω||n2·ω|/d².
- **Estimator.** Per light sample y: f_d/π · T · G · L_e · A_light · ⟨1/p_s⟩, where T = (1−R2)(1−R3).
  ⟨1/p_s⟩ is the geometric rediscovery count: fresh walks until one returns to the solution s found
  by the first walk (Zeltner et al. 2020, Alg. 2). This is unbiased for any seed distribution that
  reaches every solution.
- **Seeds.** x2 is where a uniform hemisphere ray from x1 meets the sphere. x3 is where a uniform
  downward ray from y meets the sphere. Uniform seeds over the whole sphere were tried first and
  failed (below).

## Validation

| Check | Result |
|---|---|
| Constructed chain is a root of C (residual) | < 1e-9 (test `constructed_chain_is_a_valid_root`) |
| Newton walks converge to valid chains | yes (test `walks_converge_to_valid_refractive_chains`) |
| G against finite-difference motion of the solution | rel. error < 1e-3 (test `generalized_geometry_matches_finite_difference_of_solution_map`) |
| Solid-angle identity dω/dA_y = G/cos1 | 0.132915 numeric vs 0.132913 analytic (test `solid_angle_relation_holds`) |
| Brute-force chains found by walks, visibility seeds | 15 of 15 (test `walks_find_brute_chains`) |
| Brute-force chains found by walks, uniform seeds | 1 of 15 in 20 000 walks each |
| Unbiasedness, floor point (0.2, 0, 0) | MNEE 0.8924 ± 0.0690 (400k samples), brute 0.8952 ± 0.0040 (5M) |
| Unbiasedness, floor point (0.3, 0, 0.1) | MNEE 2.1067 ± 0.1325 (400k), brute 2.2393 ± 0.0060 (5M) |

The MNEE expectation agrees with brute force within one standard error at both points.

## Equal-time result (negative)

Single-thread CPU, floor point (0.2, 0, 0), 200k samples each, albedo 0.8 (`checks::equal_time_efficiency_at_floor_centre`):

| Estimator | Mean | Variance / sample | Time / sample | var · t |
|---|---|---|---|---|
| MNEE (this work) | 0.7245 | 1382.7 | 15.7 µs | 2.16e-2 |
| Brute force, uniform hemisphere | 0.8735 | 78.4 | 0.11 µs | 8.56e-6 |

At equal time the MNEE estimator is about 2500× worse in var · t. The brute-force baseline here is uniform
hemisphere sampling, not the renderer's cosine-weighted BSDF sampling, so this is not yet the M6 baseline.
The GPU megakernel baseline is measured separately (`tests/caustic.rs`).

## Diagnosis

1. **Seeds.** Uniform seeds over the sphere almost never converge to the caustic chains: 1 of 15 brute-force
   chains was found in 20 000 walks. Visibility seeds fixed this (15 of 15).
2. **Variance of the rediscovery count.** ⟨1/p⟩ is geometric, so its variance grows like 1/p². With
   visibility seeds the per-walk success probability is still small (order 1e-3 measured with uniform
   seeds; not re-measured with visibility seeds), so single samples cost hundreds of walks and their
   contributions have heavy tails.
3. **Estimator choice.** The paper's unbiased variant (Alg. 2) pays this cost by design. Its biased variant
   (Alg. 3, Eq. 8) bounds the trial budget M and trades a small energy loss for much lower variance. That is
   the variant the paper reports for equal-time gains, so it is the next thing to try.

## Biased SMS sweep (Zeltner et al. 2020, Alg. 3)

Implemented as written in the paper (§4.3, Alg. 3): per light sample, run M walks from fresh seeds,
cluster the converged chains into unique solutions, and sum f · G · T · L_e · A over the unique set with
no reciprocal-probability weight. Floor point (0.2, 0, 0), albedo 0.8, 200k light samples per budget,
release build, compared against a 5M-sample brute-force reference (mean 0.89026).

| Budget M | Mean | Bias vs reference | Var/sample | Time/sample | var · t | Brute var·t ÷ this |
|---|---|---|---|---|---|---|
| 4 | 0.00349 | −0.8868 | 0.0024 | 20.5 µs | 4.8e-8 | 156 |
| 16 | 0.01351 | −0.8768 | 0.0093 | 81.7 µs | 7.6e-7 | 9.9 |
| 64 | 0.04959 | −0.8407 | 0.0353 | 340 µs | 1.2e-5 | 0.63 |
| 256 | 0.16573 | −0.7245 | 0.1133 | 1376 µs | 1.6e-4 | 0.048 |

Brute force at 200k samples: var 78.4, 0.10 µs/sample, var·t 7.5e-6.

**Result: negative.** The estimator is energy-losing: at M=256 it recovers under 19% of the reference.
The mean rises by roughly 3–4× per 4× increase in M, so most light samples never find the caustic
chain within the budget. The very low variance is real, but it is the variance of a value that is
mostly zero. The var·t ratios near 1 (M=64) are not an efficiency win, because the estimate is wrong by
94%. No budget gives an accurate estimate, so the equal-time comparison is not valid.

**Diagnosis.** The bottleneck is per-walk success probability, not the weighting. Both the biased and the
unbiased estimators depend on walks converging to the caustic chain. Until that success rate improves,
any SMS variant under-samples this scene.

## Next steps

- Measure per-walk success probability with visibility seeds, and find what limits it.
- Improve seeding (for example, aim the seed at the light sample more tightly, or add a second
  walk pass) and re-run the Alg. 3 sweep to see whether bias falls to a usable level.
- Only after an equal-time win on the CPU reference: port to WGSL, add the toggle, and add the GPU
  comparison in `glint-gpu/tests/caustic.rs`.

## References

- Jakob, W. & Marschner, S. 2012. Manifold Exploration. ACM TOG 31(4), article 58. Eqs. 2, 5–9.
- Zeltner, T., Georgiev, I. & Jakob, W. 2020. Specular Manifold Sampling for Rendering High-Frequency
  Caustics and Glints. ACM TOG 39(4), article 149. Eqs. 1–12, Algs. 1–3.
- Hanika, J., Droske, M. & Fascione, L. 2015. Manifold Next Event Estimation. (Not read; its formulas are
  not used here.)
