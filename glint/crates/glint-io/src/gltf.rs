//! glTF 2.0 import (M2). Loads triangle primitives with their node transforms
//! and the metallic-roughness and emissive **factors**. Textures are not sampled
//! yet: texture-driven materials render with their factor values only (see
//! `docs/reports/M2.md`).
//!
//! Spec: Khronos glTF 2.0 (https://registry.khronos.org/glTF/specs/2.0/).

use std::path::Path;

use glint_core::{Camera, Scene, math::*};

/// glTF import failure.
#[derive(Debug, thiserror::Error)]
pub enum GltfError {
    /// Parsing or buffer loading failed.
    #[error("gltf: {0}")]
    Gltf(#[from] gltf::Error),
    /// The file has no triangle geometry.
    #[error("no triangle geometry found in {0}")]
    Empty(String),
}

/// Column-major 4×4 transform applied to points.
fn transform_point(m: &[[f32; 4]; 4], p: Vec3) -> Vec3 {
    [0, 1, 2].map(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2] + m[3][i])
}

/// Determinant of the upper-left 3×3 block (negative means mirrored).
fn det3(m: &[[f32; 4]; 4]) -> f32 {
    let a = |c: usize, r: usize| m[c][r];
    a(0, 0) * (a(1, 1) * a(2, 2) - a(2, 1) * a(1, 2))
        - a(1, 0) * (a(0, 1) * a(2, 2) - a(2, 1) * a(0, 2))
        + a(2, 0) * (a(0, 1) * a(1, 2) - a(1, 1) * a(0, 2))
}

/// Material key for deduplication (glTF material index, or the default).
#[derive(PartialEq, Eq, Hash, Clone, Copy)]
struct Key(Option<usize>);

/// Loaded scene plus its world-space bounds.
pub struct GltfScene {
    /// Triangles and materials; the camera and lights are set by [`GltfScene::frame`].
    pub scene: Scene,
    /// Minimum corner of the world-space bounds.
    pub bounds_min: Vec3,
    /// Maximum corner of the world-space bounds.
    pub bounds_max: Vec3,
}

/// Load every triangle primitive of the default scene (or of all scenes if none
/// is marked default). Non-triangle primitives are skipped.
pub fn load(path: impl AsRef<Path>) -> Result<GltfScene, GltfError> {
    let path = path.as_ref();
    let file = gltf::Gltf::open(path)?;
    let buffers = gltf::import_buffers(&file.document, path.parent(), file.blob)?;

    let mut scene = Scene::new(Camera {
        origin: [0.0, 0.0, 1.0],
        target: [0.0; 3],
        up: [0.0, 1.0, 0.0],
        vfov_deg: 30.0,
    });
    let mut materials: std::collections::HashMap<Key, u32> = Default::default();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);

    let roots: Vec<gltf::Node> = match file.document.default_scene() {
        Some(s) => s.nodes().collect(),
        None => file
            .document
            .scenes()
            .flat_map(|s| s.nodes().collect::<Vec<_>>())
            .collect(),
    };
    let mut stack: Vec<(gltf::Node, [[f32; 4]; 4])> =
        roots.into_iter().map(|n| (n, identity())).collect();
    while let Some((node, parent)) = stack.pop() {
        let local = node.transform().matrix();
        let world = mul(&parent, &local);
        for child in node.children() {
            stack.push((child, world));
        }
        let Some(mesh) = node.mesh() else { continue };
        let flip = det3(&world) < 0.0;
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let pos: Vec<Vec3> = positions.map(|p| transform_point(&world, p)).collect();
            let idx: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..pos.len() as u32).collect(),
            };
            let key = Key(prim.material().index());
            let mat = match materials.get(&key) {
                Some(&m) => m,
                None => {
                    let m = prim.material();
                    let pbr = m.pbr_metallic_roughness();
                    let bc = pbr.base_color_factor();
                    let emissive = m.emissive_factor();
                    let id = scene.materials.len() as u32;
                    scene.materials.push(glint_core::Material {
                        albedo: [bc[0], bc[1], bc[2]],
                        // An emissive texture masks where light is emitted. Textures are
                        // not sampled yet, so an emissive factor that is texture-masked
                        // would light the whole surface: drop it until textures land.
                        // KHR_materials_emissive_strength is not read yet either.
                        emission: if m.emissive_texture().is_some() {
                            [0.0; 3]
                        } else {
                            emissive
                        },
                        metallic: pbr.metallic_factor(),
                        roughness: pbr.roughness_factor(),
                        specular: 0.5,
                    });
                    materials.insert(key, id);
                    id
                }
            };
            for tri in idx.chunks_exact(3) {
                let mut v = [
                    pos[tri[0] as usize],
                    pos[tri[1] as usize],
                    pos[tri[2] as usize],
                ];
                if flip {
                    v.swap(1, 2);
                }
                for p in &v {
                    for c in 0..3 {
                        lo[c] = lo[c].min(p[c]);
                        hi[c] = hi[c].max(p[c]);
                    }
                }
                scene
                    .triangles
                    .push(glint_core::Triangle { v, material: mat });
            }
        }
    }
    if scene.triangles.is_empty() {
        return Err(GltfError::Empty(path.display().to_string()));
    }
    Ok(GltfScene {
        scene,
        bounds_min: lo,
        bounds_max: hi,
    })
}

impl GltfScene {
    /// Set a camera that frames the bounds from the front-right, and add a
    /// square overhead area light of the given radiance (the scene's only light
    /// source). The environment is set to `env` (dim studio fill).
    pub fn frame(&mut self, light_radiance: f32, env: f32) {
        let (lo, hi) = (self.bounds_min, self.bounds_max);
        let c = scale(add(lo, hi), 0.5);
        let r = length(sub(hi, lo)).max(1e-3) * 0.5;
        let dir = normalize([0.45, 0.35, 1.0]);
        self.scene.camera = Camera {
            origin: add(c, scale(dir, r * 3.0)),
            target: c,
            up: [0.0, 1.0, 0.0],
            vfov_deg: 26.0,
        };
        let light_y = hi[1] + 0.6 * r;
        let h = 1.2 * r;
        let light_mat = self.scene.add_material([0.0; 3], [light_radiance; 3]);
        let q = [
            [c[0] - h, light_y, c[2] - h],
            [c[0] + h, light_y, c[2] - h],
            [c[0] + h, light_y, c[2] + h],
            [c[0] - h, light_y, c[2] + h],
        ];
        self.scene.add_quad_facing(q, c, light_mat);
        self.scene.environment = [env; 3];
    }
}

fn identity() -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// `a · b` for column-major matrices.
fn mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_mul() {
        let m = mul(&identity(), &identity());
        assert_eq!(m, identity());
        assert!((det3(&identity()) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn mirror_has_negative_determinant() {
        let mut m = identity();
        m[0][0] = -1.0;
        assert!(det3(&m) < 0.0);
    }
}
