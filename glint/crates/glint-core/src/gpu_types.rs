//! `#[repr(C)]` structs uploaded to the GPU. Each one has a WGSL twin with the
//! same name and field order; `glint-shaders` tests assert matching layouts.

use bytemuck::{Pod, Zeroable};

use crate::settings::RenderSettings;

/// Per-frame uniforms. WGSL twin: `FrameUniforms` in `wgsl/common/frame.wgsl`.
///
/// Layout: 4 × u32 = 16 bytes, 16-byte aligned (uniform buffer rules).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct FrameUniforms {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Progressive frame index (accumulated sample count before this frame).
    pub frame_index: u32,
    /// Explicit RNG seed.
    pub seed: u32,
}

impl FrameUniforms {
    /// Build uniforms for `frame_index` from the application settings.
    pub fn new(settings: &RenderSettings, frame_index: u32) -> Self {
        Self {
            width: settings.width,
            height: settings.height,
            frame_index,
            seed: settings.seed,
        }
    }
}

/// Parameters of the `kernels/hash_test.wgsl` self-test kernel. WGSL twin:
/// `HashParams`. 16 bytes; bound with a dynamic offset (one slot per chunk).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct HashParams {
    /// Total number of values to produce.
    pub count: u32,
    /// Seed XORed into each index before hashing.
    pub seed: u32,
    /// Index of the first element covered by this dispatch chunk.
    pub offset: u32,
    /// Padding to 16 bytes.
    pub _pad: u32,
}

/// Camera uniforms. WGSL twin: `CameraUniforms`. 64 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct CameraUniforms {
    /// Eye position.
    pub origin: [f32; 3],
    /// `tan(vfov / 2)`.
    pub tan_half_fov: f32,
    /// Unit vector to the right of the image.
    pub right: [f32; 3],
    /// Image aspect ratio (width / height).
    pub aspect: f32,
    /// Unit vector to the top of the image.
    pub up: [f32; 3],
    /// Padding.
    pub _p0: u32,
    /// Unit viewing direction.
    pub forward: [f32; 3],
    /// Padding.
    pub _p1: u32,
}

/// Path tracer parameters for one tile dispatch. WGSL twin: `PathParams`.
/// 64 bytes; bound with a dynamic offset (one slot per tile).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct PathParams {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Index of the sample being added (0 clears the accumulation buffer).
    pub frame_index: u32,
    /// Explicit RNG seed.
    pub seed: u32,
    /// Tile origin x (pixels).
    pub tile_x: u32,
    /// Tile origin y (pixels).
    pub tile_y: u32,
    /// Tile width (pixels).
    pub tile_w: u32,
    /// Tile height (pixels).
    pub tile_h: u32,
    /// Maximum number of scattering events per path.
    pub max_bounces: u32,
    /// Bounce index from which Russian roulette starts.
    pub rr_start_bounce: u32,
    /// Number of spheres.
    pub sphere_count: u32,
    /// Number of triangles.
    pub tri_count: u32,
    /// Constant environment radiance.
    pub env: [f32; 3],
    /// Bit flags, see [`PathParams::FLAG_USE_BVH`].
    pub flags: u32,
}

impl PathParams {
    /// Traverse the BVH (otherwise brute-force over all triangles).
    pub const FLAG_USE_BVH: u32 = 1;
}

/// One node of the flattened BVH. WGSL twin: `GpuBvhNode`. 32 bytes.
///
/// Interior (`count == 0`): children are nodes `left_first` and
/// `left_first + 1`. Leaf (`count > 0`): triangles
/// `left_first .. left_first + count` of the (reordered) triangle buffer.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Pod, Zeroable)]
pub struct GpuBvhNode {
    /// Bounds minimum.
    pub bmin: [f32; 3],
    /// First child (interior) or first triangle (leaf).
    pub left_first: u32,
    /// Bounds maximum.
    pub bmax: [f32; 3],
    /// Triangle count (0 for interior nodes).
    pub count: u32,
}

/// Triangle in vertex + edge form. WGSL twin: `GpuTriangle`. 48 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct GpuTriangle {
    /// First vertex.
    pub v0: [f32; 3],
    /// Material index.
    pub material: u32,
    /// `v1 - v0`.
    pub e1: [f32; 3],
    /// Padding.
    pub _p0: u32,
    /// `v2 - v0`.
    pub e2: [f32; 3],
    /// Padding.
    pub _p1: u32,
}

impl From<&crate::scene::Triangle> for GpuTriangle {
    fn from(t: &crate::scene::Triangle) -> Self {
        Self {
            v0: t.v[0],
            material: t.material,
            e1: crate::math::sub(t.v[1], t.v[0]),
            _p0: 0,
            e2: crate::math::sub(t.v[2], t.v[0]),
            _p1: 0,
        }
    }
}

/// Sphere. WGSL twin: `GpuSphere`. 32 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct GpuSphere {
    /// Centre.
    pub center: [f32; 3],
    /// Radius.
    pub radius: f32,
    /// Material index.
    pub material: u32,
    /// Padding.
    pub _p0: u32,
    /// Padding.
    pub _p1: u32,
    /// Padding.
    pub _p2: u32,
}

/// Diffuse + emissive material. WGSL twin: `GpuMaterial`. 32 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct GpuMaterial {
    /// Diffuse albedo.
    pub albedo: [f32; 3],
    /// Padding.
    pub _p0: u32,
    /// Emitted radiance.
    pub emission: [f32; 3],
    /// Padding.
    pub _p1: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_uniforms_size() {
        assert_eq!(std::mem::size_of::<FrameUniforms>(), 16);
        assert_eq!(std::mem::align_of::<FrameUniforms>(), 4);
        assert_eq!(std::mem::size_of::<CameraUniforms>(), 64);
        assert_eq!(std::mem::size_of::<PathParams>(), 64);
        assert_eq!(std::mem::size_of::<GpuBvhNode>(), 32);
        assert_eq!(std::mem::size_of::<GpuTriangle>(), 48);
        assert_eq!(std::mem::size_of::<GpuSphere>(), 32);
        assert_eq!(std::mem::size_of::<GpuMaterial>(), 32);
    }
}
