// common/rng.wgsl
// Per-invocation random stream: a PCG32 generator (LCG state + PCG-RXS-M-XS
// output permutation). Deterministic: the stream depends only on
// (seed, frame_index, pixel).
// Inputs: seed, frame index, pixel index. Outputs: floats in [0,1).
// Invariant: no shared state; each invocation owns its u32 state.
// Source: O'Neill 2014 (PCG); Jarzynski & Olano, JCGT 2020.

#include "common/hash.wgsl"

fn rng_init(pixel: u32, frame: u32, seed: u32) -> u32 {
    return pcg_hash(pixel ^ pcg_hash(frame + pcg_hash(seed)));
}

fn rng_next(state: ptr<function, u32>) -> f32 {
    let s = *state * 747796405u + 2891336453u;
    *state = s;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return u32_to_unit_f32((w >> 22u) ^ w);
}
