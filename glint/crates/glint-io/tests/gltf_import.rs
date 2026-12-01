//! glTF import integration test. Runs on `tests/assets/DamagedHelmet.glb`
//! (fetch with `tests/scripts/fetch_assets.sh`); skipped when it is absent,
//! unless `GLINT_REQUIRE_ASSETS=1` (set in CI when the assets are present).

use std::path::PathBuf;

fn helmet() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/assets/DamagedHelmet.glb");
    if p.exists() {
        return Some(p);
    }
    assert!(
        std::env::var("GLINT_REQUIRE_ASSETS").as_deref() != Ok("1"),
        "GLINT_REQUIRE_ASSETS=1 but {} is missing",
        p.display()
    );
    eprintln!("skipping: run tests/scripts/fetch_assets.sh");
    None
}

#[test]
fn damaged_helmet_loads_with_expected_geometry() {
    let Some(path) = helmet() else { return };
    let g = glint_io::gltf::load(&path).unwrap();
    // 46,356 indices = 15,452 triangles (the sample has no separate index stream to drop).
    let n = g.scene.triangles.len();
    assert_eq!(n, 15_452, "triangle count");
    // Metallic-roughness factors are read (the helmet is a metal).
    assert!(g.scene.materials.iter().any(|m| m.metallic > 0.5));
    // Its emissive factor is multiplied by an emissive texture, which is now sampled.
    assert!(
        g.scene
            .materials
            .iter()
            .any(|m| m.emissive_tex.is_some() && m.emission.iter().any(|&e| e > 0.0))
    );
    assert!(!g.scene.emissive_textures.is_empty());
    for c in 0..3 {
        assert!(g.bounds_min[c].is_finite() && g.bounds_max[c] > g.bounds_min[c]);
    }
}

#[test]
fn framed_helmet_has_a_single_overhead_emitter() {
    let Some(path) = helmet() else { return };
    let mut g = glint_io::gltf::load(&path).unwrap();
    g.frame(4.0, 0.05);
    let gpu = g.scene.to_gpu();
    // The overhead quad (two triangles) plus the helmet's emissive panels.
    assert!(
        gpu.emitters.len() >= 2 + 1000,
        "emitters {}",
        gpu.emitters.len()
    );
    assert!(gpu.light_area > 0.0);
}
