//! # glint-spectral
//!
//! Spectral rendering support (milestone M3). This is the first slice:
//!
//! * CIE 1931 colour matching functions (Wyman, Sloan & Shirley 2013, the
//!   multi-lobe analytic fit, no tables).
//! * XYZ to linear sRGB (D65).
//! * Hero-wavelength sampling (Wilkie et al. 2014), stratified over the visible range.
//! * Cauchy dispersion, n(λ) = A + B / λ².
//!
//! Still to come in M3: sigmoid RGB uplifting tables (Jakob & Hanika 2019),
//! dielectric transmission with per-wavelength IOR, and the GPU kernels.

/// Shortest wavelength Glint samples, in nanometres.
pub const LAMBDA_MIN_NM: f32 = 360.0;
/// Longest wavelength Glint samples, in nanometres.
pub const LAMBDA_MAX_NM: f32 = 830.0;
/// Wavelengths carried per path with hero-wavelength sampling.
pub const HERO_WAVELENGTHS: usize = 4;

/// Asymmetric Gaussian used by the CMF fit: σ depends on the side of the peak.
fn lobe(lambda: f32, mu: f32, sigma_lo: f32, sigma_hi: f32) -> f32 {
    let s = if lambda < mu { sigma_lo } else { sigma_hi };
    let t = (lambda - mu) / s;
    (-0.5 * t * t).exp()
}

/// CIE 1931 2° colour matching functions (x̄, ȳ, z̄) at `lambda_nm`.
/// Multi-lobe analytic fit of Wyman, Sloan & Shirley (2013).
pub fn cie_xyz(lambda_nm: f32) -> [f32; 3] {
    let l = lambda_nm;
    let x = 1.056 * lobe(l, 599.8, 37.9, 31.0) + 0.362 * lobe(l, 442.0, 16.0, 26.7)
        - 0.065 * lobe(l, 501.1, 20.4, 26.2);
    let y = 0.821 * lobe(l, 568.8, 46.9, 40.5) + 0.286 * lobe(l, 530.9, 16.3, 31.1);
    let z = 1.217 * lobe(l, 437.0, 11.8, 36.0) + 0.681 * lobe(l, 459.0, 26.0, 13.8);
    [x, y, z]
}

/// CIE XYZ to linear sRGB (D65 white point, IEC 61966-2-1 matrix).
pub fn xyz_to_linear_srgb(xyz: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = xyz;
    [
        3.240_454_2 * x - 1.537_138_5 * y - 0.498_531_4 * z,
        -0.969_266 * x + 1.876_010_8 * y + 0.041_556 * z,
        0.055_643_4 * x - 0.204_025_9 * y + 1.057_225_2 * z,
    ]
}

/// Hero wavelengths for one path (Wilkie et al. 2014). `u` in [0, 1) picks the
/// first wavelength uniformly over the visible range; the others are spaced
/// evenly around the range, wrapping, so each is uniformly distributed on its own.
/// Each returned wavelength has pdf `1 / (LAMBDA_MAX_NM - LAMBDA_MIN_NM)`.
pub fn hero_wavelengths(u: f32) -> [f32; HERO_WAVELENGTHS] {
    let range = LAMBDA_MAX_NM - LAMBDA_MIN_NM;
    let step = range / HERO_WAVELENGTHS as f32;
    let first = LAMBDA_MIN_NM + u.clamp(0.0, 1.0) * range;
    std::array::from_fn(|i| {
        let mut l = first + i as f32 * step;
        if l >= LAMBDA_MAX_NM {
            l -= range;
        }
        l
    })
}

/// Index of refraction from the Cauchy equation n(λ) = A + B / λ², with λ in
/// nanometres and B in µm². Good across the visible range for common glasses.
pub fn cauchy_ior(a: f32, b_um2: f32, lambda_nm: f32) -> f32 {
    let l_um = lambda_nm * 1e-3;
    a + b_um2 / (l_um * l_um)
}

/// ∫ȳ dλ over the visible range, for the fit above. Dividing the spectral XYZ
/// estimate by this makes a unit constant spectrum have Y = 1.
pub const CMF_NORM_Y: f32 = 106.922;

/// Per-channel gains that map the equal-energy spectrum (E) to sRGB white, so that
/// a constant spectrum renders neutral. Derived from E's XYZ with the D65 matrix.
pub const WHITE_BALANCE: [f32; 3] = [0.833_147, 1.052_965, 1.100_963];

/// Spectral XYZ estimate (normalised by `CMF_NORM_Y`) to white-balanced linear sRGB.
pub fn spectral_xyz_to_rgb(xyz: [f32; 3]) -> [f32; 3] {
    let rgb = xyz_to_linear_srgb(xyz);
    [
        rgb[0] * WHITE_BALANCE[0],
        rgb[1] * WHITE_BALANCE[1],
        rgb[2] * WHITE_BALANCE[2],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn integrate(f: impl Fn(f32) -> [f32; 3]) -> [f64; 3] {
        let mut s = [0.0f64; 3];
        let mut l = LAMBDA_MIN_NM;
        while l <= LAMBDA_MAX_NM {
            let v = f(l);
            for c in 0..3 {
                s[c] += v[c] as f64;
            }
            l += 1.0;
        }
        s
    }

    #[test]
    fn range_is_sane() {
        const { assert!(LAMBDA_MIN_NM < LAMBDA_MAX_NM) };
    }

    #[test]
    fn cmf_peaks_where_expected() {
        // ȳ peaks near 555 nm at about 1.0; x̄ peaks near 600 nm; z̄ near 445 nm.
        let y555 = cie_xyz(555.0)[1];
        assert!((y555 - 1.0).abs() < 0.03, "y(555) = {y555}");
        let x_peak = (360..=830)
            .map(|l| cie_xyz(l as f32)[0])
            .fold(0.0f32, f32::max);
        assert!((cie_xyz(600.0)[0] - x_peak).abs() < 0.05);
        assert!(cie_xyz(450.0)[2] > cie_xyz(520.0)[2]);
    }

    #[test]
    fn equal_energy_spectrum_is_equal_energy_chromaticity() {
        // A flat spectrum (equal energy) has chromaticity (1/3, 1/3).
        let [x, y, z] = integrate(cie_xyz);
        let sum = x + y + z;
        assert!((x / sum - 1.0 / 3.0).abs() < 0.005, "x = {}", x / sum);
        assert!((y / sum - 1.0 / 3.0).abs() < 0.005, "y = {}", y / sum);
    }

    #[test]
    fn d65_white_maps_to_srgb_white() {
        // Normalised D65 white point (X, Y, Z) = (0.9505, 1, 1.089) is sRGB white.
        let rgb = xyz_to_linear_srgb([0.9505, 1.0, 1.089]);
        for c in rgb {
            assert!((c - 1.0).abs() < 0.01, "{rgb:?}");
        }
    }

    #[test]
    fn hero_wavelengths_are_stratified_and_in_range() {
        let range = LAMBDA_MAX_NM - LAMBDA_MIN_NM;
        for u in [0.0f32, 0.1, 0.5, 0.9, 0.999] {
            let w = hero_wavelengths(u);
            for &l in &w {
                assert!((LAMBDA_MIN_NM..LAMBDA_MAX_NM).contains(&l), "{w:?}");
            }
            // Pairwise spacing modulo the range is range / 4.
            let mut gaps: Vec<f32> = w.iter().map(|&l| (l - w[0]).rem_euclid(range)).collect();
            gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
            for (i, g) in gaps.iter().enumerate() {
                assert!((g - i as f32 * range / 4.0).abs() < 1e-3, "{w:?}");
            }
        }
    }

    #[test]
    fn bk7_cauchy_matches_sodium_d_line() {
        // BK7 (A = 1.5046, B = 0.00420 µm²) has n ≈ 1.5168 at 589 nm.
        let n = cauchy_ior(1.5046, 0.00420, 589.0);
        assert!((n - 1.5168).abs() < 0.001, "n = {n}");
        // Blue refracts more strongly than red (normal dispersion).
        assert!(cauchy_ior(1.5046, 0.00420, 430.0) > cauchy_ior(1.5046, 0.00420, 680.0));
    }

    #[test]
    fn normalisation_constants_match_the_fit() {
        let [_, y, _] = integrate(cie_xyz);
        assert!(((y as f32) - CMF_NORM_Y).abs() / CMF_NORM_Y < 1e-3, "{y}");
        let [x, _, z] = integrate(cie_xyz);
        let white = spectral_xyz_to_rgb([(x / y) as f32, 1.0, (z / y) as f32]);
        for c in white {
            assert!((c - 1.0).abs() < 1e-3, "{white:?}");
        }
    }
}

/// Sigmoid-polynomial reflectance spectrum (Jakob & Hanika 2019): s(λ) = σ(c0·t² + c1·t + c2),
/// with t = (λ − 360) / 470 and σ(x) = ½ + x / (2√(1 + x²)), so 0 < s < 1.
pub fn sigmoid_spectrum(c: [f32; 3], lambda_nm: f32) -> f32 {
    let t = (lambda_nm - LAMBDA_MIN_NM) / (LAMBDA_MAX_NM - LAMBDA_MIN_NM);
    let x = c[0] * t * t + c[1] * t + c[2];
    0.5 + x / (2.0 * (1.0 + x * x).sqrt())
}

/// RGB (white-balanced, linear sRGB) that a spectrum reflects under the equal-energy
/// white light used throughout Glint. Integrates the CMFs at 1 nm steps.
pub fn spectrum_rgb(c: [f32; 3]) -> [f32; 3] {
    let mut xyz = [0.0f32; 3];
    let mut l = LAMBDA_MIN_NM;
    while l <= LAMBDA_MAX_NM {
        let cm = cie_xyz(l);
        let s = sigmoid_spectrum(c, l);
        for k in 0..3 {
            xyz[k] += cm[k] * s;
        }
        l += 1.0;
    }
    spectral_xyz_to_rgb(xyz.map(|v| v / CMF_NORM_Y))
}

/// Coefficients whose spectrum reflects the RGB `rgb` (each component in [0, 1]).
/// Greys use the closed form; other colours are fitted with Levenberg–Marquardt.
pub fn uplift(rgb: [f32; 3]) -> [f32; 3] {
    let target = rgb.map(|v| v.clamp(1e-4, 0.9999));
    let mean = (target[0] + target[1] + target[2]) / 3.0;
    let grey = |g: f32| {
        let d = g - 0.5;
        [0.0, 0.0, 2.0 * d / (1.0 - 4.0 * d * d).sqrt()]
    };
    let spread = target.iter().fold(0.0f32, |m, &v| m.max((v - mean).abs()));
    if spread < 1e-4 {
        return grey(mean);
    }
    let mut c = grey(mean);
    let residual = |c: [f32; 3]| {
        let r = spectrum_rgb(c);
        [r[0] - target[0], r[1] - target[1], r[2] - target[2]]
    };
    let norm2 = |r: [f32; 3]| r.iter().map(|v| v * v).sum::<f32>();
    let mut r = residual(c);
    let mut mu = 1e-3f32;
    for _ in 0..60 {
        if norm2(r) < 1e-10 {
            break;
        }
        // Jacobian by central differences.
        let h = 1e-3f32;
        let mut jac = [[0.0f32; 3]; 3]; // jac[k] = d r / d c_k
        for k in 0..3 {
            let mut cp = c;
            let mut cm = c;
            cp[k] += h;
            cm[k] -= h;
            let (rp, rm) = (residual(cp), residual(cm));
            for i in 0..3 {
                jac[k][i] = (rp[i] - rm[i]) / (2.0 * h);
            }
        }
        // Normal equations (JᵀJ + μ·diag) δ = −Jᵀ r, solved by Cramer's rule.
        let mut a = [[0.0f32; 3]; 3];
        let mut b = [0.0f32; 3];
        for k in 0..3 {
            for m in 0..3 {
                a[k][m] = (0..3).map(|i| jac[k][i] * jac[m][i]).sum::<f32>();
            }
            a[k][k] += mu;
            b[k] = -(0..3).map(|i| jac[k][i] * r[i]).sum::<f32>();
        }
        let det = |m: [[f32; 3]; 3]| {
            m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
                - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
                + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
        };
        let d = det(a);
        if d.abs() < 1e-20 {
            break;
        }
        let mut delta = [0.0f32; 3];
        for col in 0..3 {
            let mut m = a;
            for row in 0..3 {
                m[row][col] = b[row];
            }
            delta[col] = det(m) / d;
        }
        let cand = [c[0] + delta[0], c[1] + delta[1], c[2] + delta[2]];
        let rc = residual(cand);
        if norm2(rc) < norm2(r) {
            c = cand;
            r = rc;
            mu = (mu * 0.3).max(1e-9);
        } else {
            mu *= 10.0;
            if mu > 1e8 {
                break;
            }
        }
    }
    c
}

#[cfg(test)]
mod uplift_tests {
    use super::*;

    #[test]
    fn greys_round_trip_exactly() {
        for g in [0.05f32, 0.18, 0.5, 0.77, 0.95] {
            let c = uplift([g; 3]);
            let back = spectrum_rgb(c);
            for v in back {
                assert!((v - g).abs() < 1e-3, "grey {g}: {back:?}");
            }
        }
    }

    #[test]
    fn spectrum_stays_in_unit_interval() {
        let c = uplift([0.9, 0.2, 0.1]);
        for l in (360..=830).step_by(10) {
            let s = sigmoid_spectrum(c, l as f32);
            assert!((0.0..=1.0).contains(&s), "{s} at {l} nm");
        }
    }

    #[test]
    fn coloured_targets_round_trip() {
        let mut worst = 0.0f32;
        for &r in &[0.1f32, 0.4, 0.7, 0.9] {
            for &g in &[0.1f32, 0.4, 0.7, 0.9] {
                for &b in &[0.1f32, 0.4, 0.7, 0.9] {
                    let target = [r, g, b];
                    let back = spectrum_rgb(uplift(target));
                    for k in 0..3 {
                        worst = worst.max((back[k] - target[k]).abs());
                    }
                }
            }
        }
        eprintln!("worst uplift round-trip error: {worst:.5}");
        assert!(worst < 0.01, "worst error {worst}");
    }
}
