// Spectral helpers (M3). CPU twins: glint_spectral (cmf fit, hero sampling, Cauchy,
// white balance), which the tests check against these constants.

const LAMBDA_MIN: f32 = 360.0;
const LAMBDA_MAX: f32 = 830.0;
// ∫ȳ dλ over the visible range (glint_spectral::CMF_NORM_Y).
const CMF_NORM_Y: f32 = 106.922;
// Per-channel white balance so the equal-energy spectrum maps to sRGB white.
const WHITE_BALANCE: vec3<f32> = vec3<f32>(0.833147, 1.052965, 1.100963);

fn cie_lobe(l: f32, mu: f32, sigma_lo: f32, sigma_hi: f32) -> f32 {
    let s = select(sigma_hi, sigma_lo, l < mu);
    let t = (l - mu) / s;
    return exp(-0.5 * t * t);
}

// CIE 1931 colour matching functions at wavelength l (nm), Wyman et al. 2013.
fn cie_xyz(l: f32) -> vec3<f32> {
    let x = 1.056 * cie_lobe(l, 599.8, 37.9, 31.0) + 0.362 * cie_lobe(l, 442.0, 16.0, 26.7)
        - 0.065 * cie_lobe(l, 501.1, 20.4, 26.2);
    let y = 0.821 * cie_lobe(l, 568.8, 46.9, 40.5) + 0.286 * cie_lobe(l, 530.9, 16.3, 31.1);
    let z = 1.217 * cie_lobe(l, 437.0, 11.8, 36.0) + 0.681 * cie_lobe(l, 459.0, 26.0, 13.8);
    return vec3<f32>(x, y, z);
}

// Cauchy index n = a + b / λ²; b in µm², l in nm.
fn cauchy_ior(a: f32, b_um2: f32, l_nm: f32) -> f32 {
    let l_um = l_nm * 1e-3;
    return a + b_um2 / (l_um * l_um);
}

// Hero wavelengths (Wilkie et al. 2014) from one uniform sample u in [0, 1).
fn hero_wavelengths(u: f32) -> vec4<f32> {
    let range = LAMBDA_MAX - LAMBDA_MIN;
    let first = LAMBDA_MIN + clamp(u, 0.0, 1.0) * range;
    var out = vec4<f32>(0.0);
    for (var i = 0u; i < 4u; i++) {
        var l = first + f32(i) * range / 4.0;
        if (l >= LAMBDA_MAX) {
            l -= range;
        }
        out[i] = l;
    }
    return out;
}

// Spectral XYZ estimate (already normalised by CMF_NORM_Y) to white-balanced linear sRGB.
fn spectral_xyz_to_rgb(xyz: vec3<f32>) -> vec3<f32> {
    let x = xyz.x;
    let y = xyz.y;
    let z = xyz.z;
    let rgb = vec3<f32>(
        3.2404542 * x - 1.5371385 * y - 0.4985314 * z,
        -0.9692660 * x + 1.8760108 * y + 0.0415560 * z,
        0.0556434 * x - 0.2040259 * y + 1.0572252 * z,
    );
    return rgb * WHITE_BALANCE;
}

// Albedo spectrum at each hero wavelength from the material's sigmoid-polynomial
// coefficients (CPU twin glint_spectral::sigmoid_spectrum, t = (λ − 360) / 470).
fn spec_factor(c: vec3<f32>, l: vec4<f32>) -> vec4<f32> {
    var out = vec4<f32>(0.0);
    for (var i = 0u; i < 4u; i++) {
        let t = (l[i] - LAMBDA_MIN) / (LAMBDA_MAX - LAMBDA_MIN);
        let x = c.x * t * t + c.y * t + c.z;
        out[i] = 0.5 + x / (2.0 * sqrt(1.0 + x * x));
    }
    return out;
}
