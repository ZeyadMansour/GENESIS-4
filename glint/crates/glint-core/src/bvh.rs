//! Bounding volume hierarchy: binned SAH builder producing the flat node
//! layout traversed by `wgsl/common/trace.wgsl`.
//!
//! Layout: depth-first with siblings adjacent, so an interior node stores only
//! its left child index (`right = left + 1`). Triangles are reordered in place
//! so every leaf references a contiguous range.
//!
//! References: I. Wald, "On fast Construction of SAH-based Bounding Volume
//! Hierarchies", 2007 (binning); J. Bikker's "How to build a BVH" series
//! (node layout).

use crate::{gpu_types::GpuBvhNode, math::*, scene::Triangle};

/// Leaves never hold more triangles than this.
pub const MAX_LEAF_TRIS: usize = 4;
/// SAH bins per axis.
pub const SAH_BINS: usize = 16;
/// SAH cost of descending one node, relative to one triangle test.
pub const TRAVERSAL_COST: f32 = 1.0;

/// One node of the CPU-side tree, with exact f32 bounds. [`encode_tree`] produces the GPU form.
/// Interior (`count == 0`): children are `left_first` and `left_first + 1`. Leaf: triangles
/// `left_first .. left_first + count`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BvhNode {
    /// Bounds minimum.
    pub bmin: Vec3,
    /// First child (interior) or first triangle (leaf).
    pub left_first: u32,
    /// Bounds maximum.
    pub bmax: Vec3,
    /// Triangle count (0 for interior nodes).
    pub count: u32,
}

/// Axis-aligned bounding box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    /// Minimum corner.
    pub min: Vec3,
    /// Maximum corner.
    pub max: Vec3,
}

impl Aabb {
    /// The empty box (identity of [`Aabb::union`]).
    pub const EMPTY: Aabb = Aabb {
        min: [f32::INFINITY; 3],
        max: [f32::NEG_INFINITY; 3],
    };

    /// Smallest box containing both.
    pub fn union(self, o: Aabb) -> Aabb {
        Aabb {
            min: [0, 1, 2].map(|i| self.min[i].min(o.min[i])),
            max: [0, 1, 2].map(|i| self.max[i].max(o.max[i])),
        }
    }

    /// Surface area (0 for the empty box).
    pub fn area(&self) -> f32 {
        let e = sub(self.max, self.min);
        if e[0] < 0.0 || e[1] < 0.0 || e[2] < 0.0 {
            return 0.0;
        }
        2.0 * (e[0] * e[1] + e[1] * e[2] + e[2] * e[0])
    }

    /// Whether `o` lies inside `self` (with absolute tolerance `eps`).
    pub fn contains(&self, o: &Aabb, eps: f32) -> bool {
        (0..3).all(|i| o.min[i] >= self.min[i] - eps && o.max[i] <= self.max[i] + eps)
    }

    /// Bounds of a triangle.
    pub fn of_triangle(t: &Triangle) -> Aabb {
        t.v.iter()
            .fold(Aabb::EMPTY, |b, p| b.union(Aabb { min: *p, max: *p }))
    }
}

struct Builder<'a> {
    nodes: Vec<BvhNode>,
    order: Vec<u32>,
    bounds: &'a [Aabb],
    centroids: &'a [Vec3],
}

/// Build a BVH over `tris`, reordering them so leaves are contiguous.
/// Returns the flat node array (empty for an empty input).
pub fn build(tris: &mut Vec<Triangle>) -> Vec<BvhNode> {
    let n = tris.len();
    if n == 0 {
        return Vec::new();
    }
    let bounds: Vec<Aabb> = tris.iter().map(Aabb::of_triangle).collect();
    let centroids: Vec<Vec3> = bounds
        .iter()
        .map(|b| scale(add(b.min, b.max), 0.5))
        .collect();
    let mut b = Builder {
        nodes: vec![BvhNode::default()],
        order: (0..n as u32).collect(),
        bounds: &bounds,
        centroids: &centroids,
    };
    b.subdivide(0, 0, n);
    let reordered: Vec<Triangle> = b.order.iter().map(|&i| tris[i as usize]).collect();
    *tris = reordered;
    b.nodes
}

impl Builder<'_> {
    fn subdivide(&mut self, node: usize, first: usize, count: usize) {
        let range = first..first + count;
        let bb = self.order[range.clone()]
            .iter()
            .fold(Aabb::EMPTY, |a, &i| a.union(self.bounds[i as usize]));
        self.nodes[node].bmin = bb.min;
        self.nodes[node].bmax = bb.max;

        let make_leaf = |s: &mut Self| {
            s.nodes[node].left_first = first as u32;
            s.nodes[node].count = count as u32;
        };
        if count == 1 {
            return make_leaf(self);
        }

        let split = self.best_split(first, count, &bb);
        let mid = match split {
            Some((axis, pos, cost)) => {
                // Leaf if splitting does not pay off and the leaf is small enough.
                if count <= MAX_LEAF_TRIS && cost >= count as f32 {
                    return make_leaf(self);
                }
                let m = self.partition(first, count, axis, pos);
                if m == first || m == first + count {
                    self.median_split(first, count, &bb)
                } else {
                    m
                }
            }
            None => {
                if count <= MAX_LEAF_TRIS {
                    return make_leaf(self);
                }
                self.median_split(first, count, &bb)
            }
        };

        let left = self.nodes.len();
        self.nodes.push(BvhNode::default());
        self.nodes.push(BvhNode::default());
        self.nodes[node].left_first = left as u32;
        self.nodes[node].count = 0;
        self.subdivide(left, first, mid - first);
        self.subdivide(left + 1, mid, first + count - mid);
    }

    /// Best binned-SAH split as `(axis, position, relative cost)`.
    fn best_split(&self, first: usize, count: usize, node_box: &Aabb) -> Option<(usize, f32, f32)> {
        let idx = &self.order[first..first + count];
        let cb = idx.iter().fold(Aabb::EMPTY, |a, &i| {
            let c = self.centroids[i as usize];
            a.union(Aabb { min: c, max: c })
        });
        let parent_area = node_box.area().max(f32::MIN_POSITIVE);
        let mut best: Option<(usize, f32, f32)> = None;
        for axis in 0..3 {
            let (lo, hi) = (cb.min[axis], cb.max[axis]);
            if hi - lo < 1e-9 {
                continue;
            }
            let k = SAH_BINS as f32 / (hi - lo);
            let mut bin_box = [Aabb::EMPTY; SAH_BINS];
            let mut bin_cnt = [0usize; SAH_BINS];
            for &i in idx {
                let b = (((self.centroids[i as usize][axis] - lo) * k) as usize).min(SAH_BINS - 1);
                bin_cnt[b] += 1;
                bin_box[b] = bin_box[b].union(self.bounds[i as usize]);
            }
            // Sweep: area*count for the left side of each plane, then the right.
            let mut left_cost = [0.0f32; SAH_BINS - 1];
            let (mut acc, mut n) = (Aabb::EMPTY, 0usize);
            for p in 0..SAH_BINS - 1 {
                acc = acc.union(bin_box[p]);
                n += bin_cnt[p];
                left_cost[p] = acc.area() * n as f32;
            }
            let (mut acc, mut n) = (Aabb::EMPTY, 0usize);
            for p in (0..SAH_BINS - 1).rev() {
                acc = acc.union(bin_box[p + 1]);
                n += bin_cnt[p + 1];
                let cost = TRAVERSAL_COST + (left_cost[p] + acc.area() * n as f32) / parent_area;
                if best.is_none_or(|b| cost < b.2) {
                    best = Some((axis, lo + (p + 1) as f32 / k, cost));
                }
            }
        }
        best
    }

    /// Partition `order[first..first+count]` by centroid < pos on `axis`.
    fn partition(&mut self, first: usize, count: usize, axis: usize, pos: f32) -> usize {
        let (mut i, mut j) = (first, first + count);
        while i < j {
            if self.centroids[self.order[i] as usize][axis] < pos {
                i += 1;
            } else {
                j -= 1;
                self.order.swap(i, j);
            }
        }
        i
    }

    /// Fallback: sort by centroid on the longest axis and split in half.
    fn median_split(&mut self, first: usize, count: usize, bb: &Aabb) -> usize {
        let e = sub(bb.max, bb.min);
        let axis = if e[0] >= e[1] && e[0] >= e[2] {
            0
        } else if e[1] >= e[2] {
            1
        } else {
            2
        };
        let cents = self.centroids;
        self.order[first..first + count]
            .sort_by(|&a, &b| cents[a as usize][axis].total_cmp(&cents[b as usize][axis]));
        first + count / 2
    }
}

/// Top-level BVH over instance bounds (median split on the longest centroid
/// axis). Leaves hold one instance: `count = 1` and `left_first` is the instance
/// index (not offset). Interior children are adjacent, as in the BLAS layout.
/// Indices are relative to the returned array.
pub fn build_tlas(bounds: &[Aabb]) -> Vec<BvhNode> {
    if bounds.is_empty() {
        return Vec::new();
    }
    let centroids: Vec<Vec3> = bounds
        .iter()
        .map(|b| scale(add(b.min, b.max), 0.5))
        .collect();
    let mut order: Vec<u32> = (0..bounds.len() as u32).collect();
    let mut nodes = vec![BvhNode::default()];
    tlas_subdivide(
        &mut nodes,
        &mut order,
        bounds,
        &centroids,
        0,
        0,
        bounds.len(),
    );
    nodes
}

fn tlas_subdivide(
    nodes: &mut Vec<BvhNode>,
    order: &mut [u32],
    bounds: &[Aabb],
    centroids: &[Vec3],
    node: usize,
    first: usize,
    count: usize,
) {
    let bb = order[first..first + count]
        .iter()
        .fold(Aabb::EMPTY, |a, &i| a.union(bounds[i as usize]));
    nodes[node].bmin = bb.min;
    nodes[node].bmax = bb.max;
    if count == 1 {
        nodes[node].left_first = order[first];
        nodes[node].count = 1;
        return;
    }
    let cb = order[first..first + count]
        .iter()
        .fold(Aabb::EMPTY, |a, &i| {
            let c = centroids[i as usize];
            a.union(Aabb { min: c, max: c })
        });
    let e = sub(cb.max, cb.min);
    let axis = if e[0] >= e[1] && e[0] >= e[2] {
        0
    } else if e[1] >= e[2] {
        1
    } else {
        2
    };
    order[first..first + count]
        .sort_by(|&a, &b| centroids[a as usize][axis].total_cmp(&centroids[b as usize][axis]));
    let half = count / 2;
    let left = nodes.len();
    nodes.push(BvhNode::default());
    nodes.push(BvhNode::default());
    nodes[node].left_first = left as u32;
    nodes[node].count = 0;
    tlas_subdivide(nodes, order, bounds, centroids, left, first, half);
    tlas_subdivide(
        nodes,
        order,
        bounds,
        centroids,
        left + 1,
        first + half,
        count - half,
    );
}

/// SAH cost of a built tree (lower is better); used for benchmarking builders.
pub fn sah_cost(nodes: &[BvhNode]) -> f32 {
    if nodes.is_empty() {
        return 0.0;
    }
    let area = |n: &BvhNode| {
        Aabb {
            min: n.bmin,
            max: n.bmax,
        }
        .area()
    };
    let root = area(&nodes[0]).max(f32::MIN_POSITIVE);
    nodes
        .iter()
        .map(|n| {
            if n.count > 0 {
                area(n) * n.count as f32
            } else {
                area(n) * TRAVERSAL_COST
            }
        })
        .sum::<f32>()
        / root
}

// ---- GPU encoding ------------------------------------------------------------------

/// Largest 16-bit fraction.
const Q_MAX: f32 = 65535.0;

/// Frame of a tree: lower corner and extent of its root box. Padded by 1e-4 of the largest
/// coordinate or extent, so that f32 rounding in the decoder never shrinks a box.
pub fn frame_for(root: Aabb) -> ([f32; 3], [f32; 3]) {
    let mut scale = 1e-6f32;
    for k in 0..3 {
        scale = scale
            .max(root.max[k] - root.min[k])
            .max(root.min[k].abs())
            .max(root.max[k].abs());
    }
    let pad = 1e-4 * scale;
    let lo = [0, 1, 2].map(|k| root.min[k] - pad);
    let hi = [0, 1, 2].map(|k| root.max[k] + pad);
    (lo, [0, 1, 2].map(|k| hi[k] - lo[k]))
}

/// Encodes a built tree for the GPU: two frame records (lower corner, then extent, as f32 bits),
/// then the nodes. The frame records sit at `base`, so the root is `base + 2`. Interior children
/// are rebased to `base + 2` and leaf ranges by `tri_base`.
pub fn encode_tree(local: &[BvhNode], base: u32, tri_base: u32) -> Vec<GpuBvhNode> {
    let Some(root) = local.first() else {
        return Vec::new();
    };
    let (lo, ext) = frame_for(Aabb {
        min: root.bmin,
        max: root.bmax,
    });
    let record = |v: [f32; 3]| GpuBvhNode {
        a: v[0].to_bits(),
        b: v[1].to_bits(),
        c: v[2].to_bits(),
        d: 0,
    };
    let mut out = vec![record(lo), record(ext)];
    for n in local {
        let mut m = *n;
        if m.count > 0 {
            m.left_first += tri_base;
        } else {
            m.left_first += base + 2;
        }
        assert!(m.left_first < 1 << 29, "BVH index exceeds 29 bits");
        out.push(quantize(&m, lo, ext));
    }
    out
}

/// Quantizes one node into the frame `(lo, ext)`. Minima round down and maxima round up, each by
/// one extra step, so the decoded box contains the exact one even after f32 rounding in the decoder
/// (which is far below one step).
pub fn quantize(n: &BvhNode, lo: [f32; 3], ext: [f32; 3]) -> GpuBvhNode {
    let q = |v: f32, k: usize, up: bool| -> u32 {
        let t = (v as f64 - lo[k] as f64) / ext[k] as f64 * Q_MAX as f64;
        let t = if up { t.ceil() + 1.0 } else { t.floor() - 1.0 };
        t.clamp(0.0, Q_MAX as f64) as u32
    };
    let mn = [q(n.bmin[0], 0, false), q(n.bmin[1], 1, false), q(n.bmin[2], 2, false)];
    let mx = [q(n.bmax[0], 0, true), q(n.bmax[1], 1, true), q(n.bmax[2], 2, true)];
    assert!(n.count < 8, "leaf count does not fit in 3 bits");
    GpuBvhNode {
        a: mn[0] | mn[1] << 16,
        b: mn[2] | mx[0] << 16,
        c: mx[1] | mx[2] << 16,
        d: n.left_first | n.count << 29,
    }
}

/// Decodes the box of a quantized node in the frame `(lo, ext)`. The shader computes the same
/// expression (`lo + q * (ext / 65535)`), so CPU and GPU traverse identical boxes.
pub fn decode_box(n: &GpuBvhNode, lo: [f32; 3], ext: [f32; 3]) -> Aabb {
    let k = ext.map(|e| e * (1.0 / Q_MAX));
    let qmin = [n.a & 0xffff, n.a >> 16, n.b & 0xffff];
    let qmax = [n.b >> 16, n.c & 0xffff, n.c >> 16];
    Aabb {
        min: [0, 1, 2].map(|i| lo[i] + qmin[i] as f32 * k[i]),
        max: [0, 1, 2].map(|i| lo[i] + qmax[i] as f32 * k[i]),
    }
}

/// Frame `(lo, ext)` of the tree whose frame records start at `root`.
pub fn frame_at(nodes: &[GpuBvhNode], root: usize) -> ([f32; 3], [f32; 3]) {
    let (a, b) = (nodes[root], nodes[root + 1]);
    (
        [a.a, a.b, a.c].map(f32::from_bits),
        [b.a, b.b, b.c].map(f32::from_bits),
    )
}

#[cfg(test)]
mod quantized_tests {
    use super::tests::{soup, Rng};
    use super::*;
    use crate::intersect::{closest_triangle_brute, closest_triangle_bvh_q};

    #[test]
    fn decoded_boxes_contain_exact_boxes_and_traversal_matches_brute() {
        for n in [1usize, 5, 300, 3000] {
            let mut tris = soup(n, 7 + n as u64);
            let local = build(&mut tris);
            let gpu = encode_tree(&local, 0, 0);
            let (lo, ext) = frame_at(&gpu, 0);
            for (i, ln) in local.iter().enumerate() {
                let q = decode_box(&gpu[i + 2], lo, ext);
                for k in 0..3 {
                    assert!(q.min[k] <= ln.bmin[k] && q.max[k] >= ln.bmax[k], "node {i} axis {k}");
                }
            }
            let mut r = Rng(99 + n as u64);
            for _ in 0..400 {
                let o = r.vec(-7.0, 7.0);
                let d = normalize(r.vec(-1.0, 1.0));
                let a = closest_triangle_brute(&tris, o, d, f32::INFINITY);
                let b = closest_triangle_bvh_q(&gpu, 0, &tris, o, d, f32::INFINITY);
                match (a, b) {
                    (None, None) => {}
                    (Some((_, ta)), Some((_, tb))) => {
                        assert!((ta - tb).abs() <= 1e-4 * (1.0 + ta), "t {ta} vs {tb}")
                    }
                    (x, y) => panic!("hit mismatch: brute {x:?} quantized {y:?}"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intersect::*;

    /// Deterministic xorshift for test data (no `rand` dependency).
    pub(crate) struct Rng(pub u64);
    impl Rng {
        pub fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }
        pub fn vec(&mut self, lo: f32, hi: f32) -> Vec3 {
            [0, 1, 2].map(|_| lo + (hi - lo) * self.next())
        }
    }

    pub(crate) fn soup(n: usize, seed: u64) -> Vec<Triangle> {
        let mut r = Rng(seed);
        (0..n)
            .map(|_| {
                let c = r.vec(-5.0, 5.0);
                Triangle {
                    tan: None,
                    n: None,
                    uv: None,
                    v: [0, 1, 2].map(|_| add(c, r.vec(-0.6, 0.6))),
                    material: 0,
                }
            })
            .collect()
    }

    #[test]
    fn every_triangle_reachable_exactly_once_and_bounds_nest() {
        for n in [1usize, 2, 3, 7, 100, 2000] {
            let mut tris = soup(n, 42 + n as u64);
            let nodes = build(&mut tris);
            let mut seen = vec![0u32; n];
            let mut stack = vec![0usize];
            while let Some(i) = stack.pop() {
                let node = nodes[i];
                let nb = Aabb {
                    min: node.bmin,
                    max: node.bmax,
                };
                if node.count > 0 {
                    assert!(node.count as usize <= MAX_LEAF_TRIS.max(1));
                    for t in node.left_first..node.left_first + node.count {
                        seen[t as usize] += 1;
                        assert!(nb.contains(&Aabb::of_triangle(&tris[t as usize]), 1e-5));
                    }
                } else {
                    for c in [node.left_first as usize, node.left_first as usize + 1] {
                        let cb = Aabb {
                            min: nodes[c].bmin,
                            max: nodes[c].bmax,
                        };
                        assert!(nb.contains(&cb, 1e-5), "child bounds escape parent");
                        stack.push(c);
                    }
                }
            }
            assert!(seen.iter().all(|&c| c == 1), "n={n}: {seen:?}");
        }
    }

    #[test]
    fn bvh_matches_brute_force_on_random_rays() {
        let mut tris = soup(1500, 7);
        let nodes = build(&mut tris);
        let mut r = Rng(99);
        let (mut hits, mut total) = (0, 0);
        for _ in 0..4000 {
            let o = r.vec(-8.0, 8.0);
            let d = normalize(sub(r.vec(-4.0, 4.0), o));
            let a = closest_triangle_brute(&tris, o, d, f32::INFINITY);
            let b = closest_triangle_bvh(&nodes, &tris, o, d, f32::INFINITY);
            total += 1;
            match (a, b) {
                (None, None) => {}
                (Some((_, ta)), Some((_, tb))) => {
                    hits += 1;
                    assert!(
                        (ta - tb).abs() <= 1e-5 * ta.max(1.0),
                        "t mismatch {ta} vs {tb}"
                    );
                }
                other => panic!("hit/miss disagreement: {other:?}"),
            }
        }
        assert!(
            hits > total / 10,
            "test rays should hit often ({hits}/{total})"
        );
    }

    #[test]
    fn sah_beats_median_split_quality() {
        let mut tris = soup(3000, 5);
        let nodes = build(&mut tris);
        // A tree over 3000 tris must be far cheaper than the flat leaf (cost = N).
        assert!(
            sah_cost(&nodes) < 3000.0 / 20.0,
            "cost {}",
            sah_cost(&nodes)
        );
    }

    #[test]
    fn tlas_leaves_cover_every_instance_once() {
        let boxes: Vec<Aabb> = (0..500)
            .map(|i| {
                let c = [i as f32 * 0.7 - 100.0, (i % 13) as f32, (i % 7) as f32];
                Aabb {
                    min: sub(c, [0.5; 3]),
                    max: add(c, [0.5; 3]),
                }
            })
            .collect();
        let nodes = build_tlas(&boxes);
        let mut seen = vec![0u32; boxes.len()];
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let n = nodes[i];
            let nb = Aabb {
                min: n.bmin,
                max: n.bmax,
            };
            if n.count > 0 {
                seen[n.left_first as usize] += 1;
                assert!(nb.contains(&boxes[n.left_first as usize], 1e-5));
            } else {
                for c in [n.left_first as usize, n.left_first as usize + 1] {
                    assert!(nb.contains(
                        &Aabb {
                            min: nodes[c].bmin,
                            max: nodes[c].bmax
                        },
                        1e-5
                    ));
                    stack.push(c);
                }
            }
        }
        assert!(seen.iter().all(|&c| c == 1));
    }

    #[test]
    fn empty_and_degenerate_inputs() {
        assert!(build(&mut Vec::new()).is_empty());
        // 50 identical triangles: centroid extent is zero on every axis.
        let t = soup(1, 1)[0];
        let mut tris = vec![t; 50];
        let nodes = build(&mut tris);
        let total: u32 = nodes.iter().filter(|n| n.count > 0).map(|n| n.count).sum();
        assert_eq!(total, 50);
    }
}
