//! CPU/GPU struct layout tests (brief §10): every `#[repr(C)]` struct in
//! `glint_core::gpu_types` must have exactly the size and member offsets naga
//! computes for its WGSL twin.
#![cfg(not(target_arch = "wasm32"))]

use glint_core::settings::{IMAGE_WORKGROUP_SIZE, LINEAR_WORKGROUP_SIZE};
use glint_shaders::{Defines, preprocess, validate};

/// (WGSL struct name, Rust size, Rust field offsets) for every shared struct.
fn shared_structs() -> Vec<(&'static str, usize, Vec<usize>)> {
    use glint_core::{FrameUniforms, HashParams};
    use std::mem::{offset_of, size_of};
    vec![
        (
            "HashParams",
            size_of::<HashParams>(),
            vec![
                offset_of!(HashParams, count),
                offset_of!(HashParams, seed),
                offset_of!(HashParams, offset),
                offset_of!(HashParams, _pad),
            ],
        ),
        (
            "FrameUniforms",
            size_of::<FrameUniforms>(),
            vec![
                offset_of!(FrameUniforms, width),
                offset_of!(FrameUniforms, height),
                offset_of!(FrameUniforms, frame_index),
                offset_of!(FrameUniforms, seed),
            ],
        ),
    ]
}

#[test]
fn rust_and_wgsl_layouts_match() {
    let defines = Defines::with_engine_constants(IMAGE_WORKGROUP_SIZE, LINEAR_WORKGROUP_SIZE);
    let modules: Vec<naga::Module> = glint_shaders::kernel_files()
        .map(|k| validate(&preprocess(k, &defines).unwrap()).unwrap())
        .collect();

    for (name, rust_size, rust_offsets) in shared_structs() {
        let (module, handle, ty) = modules
            .iter()
            .find_map(|m| {
                m.types
                    .iter()
                    .find(|(_, t)| t.name.as_deref() == Some(name))
                    .map(|(h, t)| (m, h, t))
            })
            .unwrap_or_else(|| panic!("WGSL struct {name} not found in any kernel"));
        let mut layouter = naga::proc::Layouter::default();
        layouter.update(module.to_ctx()).unwrap();
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("{name} is not a struct");
        };
        assert_eq!(*span as usize, rust_size, "{name}: size mismatch");
        assert_eq!(layouter[handle].size as usize, rust_size);
        let wgsl_offsets: Vec<usize> = members.iter().map(|m| m.offset as usize).collect();
        assert_eq!(
            wgsl_offsets, rust_offsets,
            "{name}: member offsets mismatch"
        );
    }
}
