//! # glint-spectral
//!
//! Spectral rendering support (milestone M3): hero-wavelength sampling
//! (Wilkie et al. 2014), sigmoid-polynomial RGB uplifting tables (Jakob &
//! Hanika 2019), CIE 1931 colour matching and output colour spaces.
//!
//! M0 only defines the visible range constants used across the engine.

/// Shortest wavelength Glint samples, in nanometres.
pub const LAMBDA_MIN_NM: f32 = 360.0;
/// Longest wavelength Glint samples, in nanometres.
pub const LAMBDA_MAX_NM: f32 = 830.0;
/// Wavelengths carried per path with hero-wavelength sampling.
pub const HERO_WAVELENGTHS: usize = 4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_is_sane() {
        const { assert!(LAMBDA_MIN_NM < LAMBDA_MAX_NM) };
    }
}
