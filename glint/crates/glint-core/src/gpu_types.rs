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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_uniforms_size() {
        assert_eq!(std::mem::size_of::<FrameUniforms>(), 16);
        assert_eq!(std::mem::align_of::<FrameUniforms>(), 4);
    }
}
