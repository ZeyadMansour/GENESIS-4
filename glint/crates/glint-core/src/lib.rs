//! # glint-core
//!
//! CPU-side foundation of the Glint path tracer: render settings, the
//! GPU-shared uniform layouts, and (from M1 onward) scene representation,
//! BVH construction and sampling tables.
//!
//! Every struct in [`gpu_types`] is mirrored by a WGSL struct of the same name
//! in `glint-shaders/wgsl`. Their size and alignment are asserted by layout
//! tests in `glint-shaders` (which reflect the WGSL with `naga`), so CPU and GPU
//! can never silently drift apart.

pub mod gpu_types;
pub mod hash;
pub mod settings;

pub use gpu_types::{FrameUniforms, HashParams};
pub use settings::RenderSettings;
