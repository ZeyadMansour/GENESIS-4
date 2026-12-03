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

## Next steps

- Implement Zeltner et al. 2020 Alg. 3 (biased SMS) with a fixed trial budget M, and measure equal-time
  variance against the same brute-force reference and against the GPU caustic baseline.
- Measure per-walk success probability with visibility seeds.
- Only after an equal-time win on the CPU reference: port to WGSL, add the toggle, and add the GPU
  comparison in `glint-gpu/tests/caustic.rs`.

## References

- Jakob, W. & Marschner, S. 2012. Manifold Exploration. ACM TOG 31(4), article 58. Eqs. 2, 5–9.
- Zeltner, T., Georgiev, I. & Jakob, W. 2020. Specular Manifold Sampling for Rendering High-Frequency
  Caustics and Glints. ACM TOG 39(4), article 149. Eqs. 1–12, Algs. 1–3.
- Hanika, J., Droske, M. & Fascione, L. 2015. Manifold Next Event Estimation. (Not read; its formulas are
  not used here.)
