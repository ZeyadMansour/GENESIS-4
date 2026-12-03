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

## Walk diagnosis and the angle-difference constraint

Per-walk breakdown on visibility seeds (200k walks, floor point). The half-vector constraint converged
to a root for 98% of walks, but 96% of those roots were back-facing (the chain "enters" from inside the
sphere). Only 2% were valid chains. Of the light points, 87% had at least one valid chain, so most walk
failures are misses within solvable points, not missing solutions.

Two changes, following Zeltner et al. 2020 §4.4:

- **Angle-difference constraint (Eq. 12).** The incoming direction is refracted by Snell's law and
  compared with the actual outgoing direction in the vertex's spherical coordinates, with the polar axis
  on the propagation side. Back-facing roots disappear (0%). Total internal reflection uses the law of
  reflection as a smooth fallback, which avoids a singular Jacobian.
- **Newton backtracking line search.** Full Newton steps overshoot from random seeds. Halving the step
  until the residual decreases raises walk success for both constraints.

Paired walk success (same seeds, 200k): half-vector 8.7%, angle-difference 10.6%. A refraction-consistent
seed (x3 at the exit of the refracted ray through x2) did not help in either case.

## Biased SMS sweep, angle-difference constraint (Zeltner et al. 2020, Alg. 3)

Same setup as above (floor point (0.2, 0, 0), albedo 0.8, release build), 100k light samples per
row, against the 5M-sample brute-force reference (mean 0.89026). The table includes both constraints.

| Constraint | Budget M | Mean | Bias | Var/sample | Time/sample | var · t | Brute var·t ÷ this |
|---|---|---|---|---|---|---|---|
| Half-vector | 16 | 0.0492 | −0.841 | 0.034 | 94 µs | 3.2e-6 | 2.36 (invalid, mean is off) |
| Half-vector | 64 | 0.1584 | −0.732 | 0.108 | 399 µs | 4.3e-5 | 0.17 (invalid, mean is off) |
| Half-vector | 256 | 0.4697 | −0.421 | 0.195 | 1586 µs | 3.1e-4 | 0.024 (invalid, mean is off) |
| Angle-difference | 16 | 0.6788 | −0.211 | 0.140 | 663 µs | 9.3e-5 | 0.081 (invalid, mean is off) |
| Angle-difference | 64 | 0.8858 | −0.0045 | 0.0065 | 2572 µs | 1.7e-5 | 0.45 |
| Angle-difference | 256 | 0.8899 | −0.0004 | 0.0042 | 10066 µs | 4.3e-5 | 0.18 |

Brute force at 100k samples: var 77.7, 0.10 µs/sample, var·t 7.5e-6.

**Result.** The angle-difference constraint fixes the bias. At M=64 and M=256 the estimator is unbiased
within 0.5% and 0.04% of the reference, with per-sample variance about 10⁴× lower than brute force. The
remaining gap is cost: each sample takes 25–1300× longer than brute force, so at equal time the biased
estimator is still 2.2× (M=64) to 5.6× (M=256) less efficient. The best equal-time ratio is at M=64, which
is 0.45. This is a near miss, not a win. The constraint change is what made the estimator usable;
the walk cost per sample is now the limit.

## Walk cost (production walk)

Walk cost experiments, floor point, angle-difference constraint, 50k seeds:

- **Chord Newton** (Jacobian once per walk): success falls from 10.9% to 0.02%. Rejected.
- **Iteration cap 10** (instead of 40): success 8.7% vs 10.9%, cost per walk about a third lower.
- **Forward-difference Jacobian** (4 constraint evaluations instead of 8): same success at cap 10,
  about 22% cheaper per walk.

The production walk is now the forward-difference Newton walk with cap 10. Equal-time check of biased
SMS at M=64 (100k light samples, same reference and brute-force baseline as above):

| Walk | Mean | Bias | Var/sample | Time/sample | var · t | Brute var·t ÷ this |
|---|---|---|---|---|---|---|
| Central Newton, cap 40 | 0.8858 | −0.0045 | 0.0065 | 2572 µs | 1.7e-5 | 0.45 |
| Forward Newton, cap 10 (production) | 0.8812 | −0.0091 | 0.0083 | 1533 µs | 1.3e-5 | 0.66 |

Brute force: var 77.7, 0.11 µs/sample, var·t 8.4e-6.

**Result.** The cheaper walk improves equal-time efficiency by about 1.5× (brute/this 0.45 → 0.66), but the
biased estimator is still about 1.5× less efficient than brute force on this scene. It is now close
enough that the remaining gap may come from the sampler, not the walk: the brute-force baseline here is
uniform hemisphere sampling, which is much worse than cosine-weighted sampling, so the comparison in the
renderer may tip the other way. That comparison is next.

## Equal-time against cosine-weighted BSDF sampling

The renderer samples the BSDF cosine-weighted, so this is the baseline that matters for M6. It is
implemented at the floor point (`brute_cosine_estimate`): the Lambertian weight reduces to albedo times
transmittance times radiance on a hit. Same scene and albedo; 1M samples for the baseline, 100k for the
biased estimator.

| Estimator | Mean | Var/sample | Time/sample | var · t | Baseline var·t ÷ this |
|---|---|---|---|---|---|
| Cosine-weighted brute force (renderer baseline) | 0.8859 ± 0.0063 | 39.6 | 0.090 µs | 3.6e-6 | 1 |
| Biased SMS, angle-difference, M=64, production walk | 0.8812 | 0.0083 | 1510 µs | 1.3e-5 | 0.28 |

Reference mean from the uniform brute force (5M samples): 0.8903. The cosine baseline agrees within 1σ.

**Result.** Against the renderer's own sampling, biased SMS at M=64 is about 3.5× less efficient at equal
time. Its variance per sample is about 4,800× lower, but each sample costs about 17,000× more, so the cost
dominates. On this scene the manifold estimator does not beat the renderer's baseline. M6's acceptance
criterion (measurable equal-time variance reduction over baseline on the glass-and-water caustic) is not
met by these experiments.

## Walk-cost levers tried after the cosine comparison

- **Broyden updates** (Jacobian once, then rank-one secant updates per step): success 0% at cap 10 and
  0.5% at cap 20, against about 9–11% for forward Newton. The updates are applied in tangent coordinates
  that change between iterations, which likely breaks the secant model. Rejected.
- **Analytic Jacobian**: not implemented. Counting constraint evaluations per iteration (forward Jacobian
  4, residual 1, line search at least 1), removing the Jacobian's 4 would give at most about 1.7× per walk.
  The gap to the cosine baseline is about 3.5×, so the analytic Jacobian cannot close it on its own.

## Table-seeded biased SMS (conditional result)

Walks are seeded from solutions precomputed for a 9×9 grid of light points (128 unique solutions in total,
found with 300 walks per grid point). Each light sample's walks start from its nearest grid point's
solutions. Same floor point, 50k light samples per row; table build excluded from the per-sample time:

| Sampler | Mean | Bias | Var/sample | Time/sample | var · t |
|---|---|---|---|---|---|
| Table-seeded, M=16 | 0.88983 | −0.0004 | 0.0043 | 104 µs | 4.4e-7 |
| Table-seeded, M=64 | 0.88972 | −0.0005 | 0.0042 | 418 µs | 1.8e-6 |
| Fresh-seeded, M=16 | 0.6445 | −0.246 | 0.155 | 391 µs | 6.1e-5 |
| Fresh-seeded, M=64 | 0.8826 | −0.0076 | 0.0076 | 1554 µs | 1.2e-5 |

Table build: 0.59 s for 81 grid points, excluded above.

**Caveat, and why this is conditional.** The table depends on the shading point `x1`, so it must be rebuilt
for each floor point. Amortising the build over N light samples at that point gives, with the measured
numbers, time-weighted variance (var · total time) ≈ 4.5e-7 + 2.5e-3/N, against the cosine baseline's
3.6e-6 (which does not depend on N). Taking N ≈ 64, the samples a renderer would typically take at one
pixel, the table costs about 11× more than the baseline. It only wins for N of order 1000 at the current
build cost. A cheaper build (fewer walks per grid point) or sharing one table across nearby shading points
could change that. Neither has been measured.

**Result.** The table-seeded sampler is unbiased within noise at both budgets and about 8× more efficient
than the cosine baseline per sample, but only with the build cost amortised over about a thousand samples
per shading point. At renderer-typical per-point counts it loses. This is the strongest manifold result so
far and the first to beat the baseline at all, but it is not a practical win yet.

## Table build cost (amortisation test)

Table-seeded biased SMS at M=16, 20k light samples per row, floor point. Build time is amortised over 64
samples per shading point, as a renderer would with 64 samples per pixel:

| Walks per grid point | Build | Solutions | Bias | Sample time | Amortised time | var · t (amortised) |
|---|---|---|---|---|---|---|
| 20 | 0.035 s | 78 | −0.149 | 72 µs | 617 µs | 6.7e-5 |
| 40 | 0.068 s | 98 | −0.043 | 86 µs | 1155 µs | 3.9e-5 |
| 100 | 0.179 s | 116 | −0.003 | 96 µs | 2893 µs | 1.2e-5 |
| 300 | 0.619 s | 128 | −0.001 | 85 µs | 9755 µs | 4.1e-5 |

Cosine-weighted brute force baseline: var·t 3.6e-6.

**Result.** Cheaper tables miss solutions and become biased. The cheapest table that is accurate (100 walks per
grid point) still loses 3.2× to the baseline at 64 samples per shading point. The table-seeded sampler is
therefore not a win for a renderer at realistic sample counts. The only regime where it wins is about 1000
samples per shading point, which is not the renderer's operating point. Sharing one table across nearby
floor points was not tested. That is the only lever left, and it is a new, untested assumption.

## Conclusion (M6)

On the glass-and-water caustic scene, with the measurements above, no manifold sampler beats the renderer's
cosine-weighted baseline at equal time at realistic samples per point. The best per-sample result (table-seeded,
about 8× better) does not survive amortisation. M6 is recorded as a negative result on this scene. The
CPU reference, walk diagnostics and equal-time comparisons are all committed and reproducible from the
tests named above. The GPU port and renderer toggle were not started, since the CPU result does not justify
them.

## Next steps

- None on this scene unless the decision changes. Options that would reopen M6: test a table shared across
  nearby floor points, or a sampler outside this family.
- Only after an equal-time win on the CPU reference: port to WGSL, add the toggle, and add the GPU
  comparison in `glint-gpu/tests/caustic.rs`.

## References

- Jakob, W. & Marschner, S. 2012. Manifold Exploration. ACM TOG 31(4), article 58. Eqs. 2, 5–9.
- Zeltner, T., Georgiev, I. & Jakob, W. 2020. Specular Manifold Sampling for Rendering High-Frequency
  Caustics and Glints. ACM TOG 39(4), article 149. Eqs. 1–12, Algs. 1–3.
- Hanika, J., Droske, M. & Fascione, L. 2015. Manifold Next Event Estimation. (Not read; its formulas are
  not used here.)
