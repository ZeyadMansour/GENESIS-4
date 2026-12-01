//! CPU/GPU struct layout tests (brief §10): every `#[repr(C)]` struct in
//! `glint_core::gpu_types` must have exactly the size and member offsets naga
//! computes for its WGSL twin.
#![cfg(not(target_arch = "wasm32"))]

use glint_core::settings::{IMAGE_WORKGROUP_SIZE, LINEAR_WORKGROUP_SIZE};
use glint_shaders::{Defines, preprocess, validate};

/// (WGSL struct name, Rust size, Rust field offsets) for every shared struct.
fn shared_structs() -> Vec<(&'static str, usize, Vec<usize>)> {
    use glint_core::{
        CameraUniforms, FrameUniforms, GpuBvhNode, GpuMaterial, GpuSphere, GpuTriangle, HashParams,
        PathParams,
    };
    use std::mem::{offset_of, size_of};
    vec![
        (
            "CameraUniforms",
            size_of::<CameraUniforms>(),
            vec![
                offset_of!(CameraUniforms, origin),
                offset_of!(CameraUniforms, tan_half_fov),
                offset_of!(CameraUniforms, right),
                offset_of!(CameraUniforms, aspect),
                offset_of!(CameraUniforms, up),
                offset_of!(CameraUniforms, _p0),
                offset_of!(CameraUniforms, forward),
                offset_of!(CameraUniforms, _p1),
            ],
        ),
        (
            "PathParams",
            size_of::<PathParams>(),
            vec![
                offset_of!(PathParams, width),
                offset_of!(PathParams, height),
                offset_of!(PathParams, frame_index),
                offset_of!(PathParams, seed),
                offset_of!(PathParams, tile_x),
                offset_of!(PathParams, tile_y),
                offset_of!(PathParams, tile_w),
                offset_of!(PathParams, tile_h),
                offset_of!(PathParams, max_bounces),
                offset_of!(PathParams, rr_start_bounce),
                offset_of!(PathParams, sphere_count),
                offset_of!(PathParams, tri_count),
                offset_of!(PathParams, env),
                offset_of!(PathParams, flags),
            ],
        ),
        (
            "GpuBvhNode",
            size_of::<GpuBvhNode>(),
            vec![
                offset_of!(GpuBvhNode, bmin),
                offset_of!(GpuBvhNode, left_first),
                offset_of!(GpuBvhNode, bmax),
                offset_of!(GpuBvhNode, count),
            ],
        ),
        (
            "GpuTriangle",
            size_of::<GpuTriangle>(),
            vec![
                offset_of!(GpuTriangle, v0),
                offset_of!(GpuTriangle, material),
                offset_of!(GpuTriangle, e1),
                offset_of!(GpuTriangle, _p0),
                offset_of!(GpuTriangle, e2),
                offset_of!(GpuTriangle, _p1),
            ],
        ),
        (
            "GpuSphere",
            size_of::<GpuSphere>(),
            vec![
                offset_of!(GpuSphere, center),
                offset_of!(GpuSphere, radius),
                offset_of!(GpuSphere, material),
                offset_of!(GpuSphere, _p0),
                offset_of!(GpuSphere, _p1),
                offset_of!(GpuSphere, _p2),
            ],
        ),
        (
            "GpuMaterial",
            size_of::<GpuMaterial>(),
            vec![
                offset_of!(GpuMaterial, albedo),
                offset_of!(GpuMaterial, _p0),
                offset_of!(GpuMaterial, emission),
                offset_of!(GpuMaterial, _p1),
            ],
        ),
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
