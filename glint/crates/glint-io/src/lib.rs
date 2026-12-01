//! # glint-io
//!
//! Asset import/export. M0: resolving an accumulation buffer to 8-bit sRGB and
//! writing PNG. M2 adds glTF 2.0 + extensions and HDRI; M2/M7 add EXR and
//! 16-bit PNG.

/// I/O failure.
#[derive(Debug, thiserror::Error)]
pub enum IoError {
    /// Encoder/decoder error.
    #[error("image: {0}")]
    Image(#[from] image::ImageError),
    /// Buffer did not match the stated dimensions.
    #[error("buffer has {got} texels, expected {expected}")]
    SizeMismatch {
        /// Texels supplied.
        got: usize,
        /// width * height.
        expected: usize,
    },
}

/// IEC 61966-2-1 sRGB OETF for one channel (CPU twin of `common/color.wgsl`).
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Resolve an accumulation buffer (`rgb` = radiance sum, `a` = sample count)
/// to display-ready 8-bit sRGB RGBA, clamping to `[0,1]` (M0 tone map).
pub fn resolve_accum_to_srgb8(accum: &[[f32; 4]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(accum.len() * 4);
    for px in accum {
        let n = px[3].max(1.0);
        for c in &px[..3] {
            let v = linear_to_srgb((c / n).clamp(0.0, 1.0));
            out.push((v * 255.0 + 0.5) as u8);
        }
        out.push(255);
    }
    out
}

/// Write an 8-bit RGBA PNG.
pub fn write_png_rgba8(
    path: impl AsRef<std::path::Path>,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), IoError> {
    let expected = (width * height) as usize;
    if rgba.len() != expected * 4 {
        return Err(IoError::SizeMismatch {
            got: rgba.len() / 4,
            expected,
        });
    }
    image::save_buffer(path, rgba, width, height, image::ColorType::Rgba8)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_endpoints() {
        assert_eq!(linear_to_srgb(0.0), 0.0);
        assert!((linear_to_srgb(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn resolve_divides_by_samples() {
        let out = resolve_accum_to_srgb8(&[[4.0, 0.0, 2.0, 4.0]]);
        assert_eq!(out, vec![255, 0, 188, 255]);
    }
}
