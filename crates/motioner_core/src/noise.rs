//! Deterministic 2D gradient noise and fractional Brownian motion (T-DSL-0011).
//!
//! Both functions are pure `f64` arithmetic over integer hashing: no lookup
//! tables seeded from the OS, no platform intrinsics and no wall clock, so the
//! same input gives the same bits on every platform.  The gradient noise is
//! Perlin's construction with a splitmix64-style hash; its output is in
//! `-1.0..=1.0` after the unit-gradient normalization.

/// Deterministic 2D gradient noise in `-1.0..=1.0`.
///
/// `seed` selects the field; changing it decorrelates the whole plane.
#[must_use]
pub fn noise2(x: f64, y: f64, seed: u32) -> f64 {
    if !x.is_finite() || !y.is_finite() {
        return 0.0;
    }
    let x0 = x.floor();
    let y0 = y.floor();
    let xf = x - x0;
    let yf = y - y0;
    // Perlin gradients are clamped to a small integer domain; very large
    // coordinates still hash deterministically through the wrapping integer.
    #[allow(clippy::cast_possible_truncation)] // integer lattice index, bounded by the f64 grid
    let xi = x0 as i64;
    #[allow(clippy::cast_possible_truncation)]
    let yi = y0 as i64;

    let n00 = gradient(hash2(xi, yi, seed), xf, yf);
    let n10 = gradient(hash2(xi.wrapping_add(1), yi, seed), xf - 1.0, yf);
    let n01 = gradient(hash2(xi, yi.wrapping_add(1), seed), xf, yf - 1.0);
    let n11 = gradient(
        hash2(xi.wrapping_add(1), yi.wrapping_add(1), seed),
        xf - 1.0,
        yf - 1.0,
    );

    let u = fade(xf);
    let v = fade(yf);
    let top = lerp(n00, n10, u);
    let bottom = lerp(n01, n11, u);
    // Unit-length gradients have a 2D range of +/-0.7071; scale to +/-1.
    lerp(top, bottom, v) * std::f64::consts::SQRT_2
}

/// Fractional Brownian motion over [`noise2`], in `-1.0..=1.0`.
///
/// `octaves` is clamped to `1..=12`; `lacunarity` must be positive and `gain`
/// finite (non-finite values fall back to the defaults).  The result is the
/// amplitude-weighted mean, so adding octaves does not change the overall
/// scale.
#[must_use]
pub fn fbm2(x: f64, y: f64, seed: u32, octaves: u32, lacunarity: f64, gain: f64) -> f64 {
    if !x.is_finite() || !y.is_finite() {
        return 0.0;
    }
    let octaves = octaves.clamp(1, 12);
    let lacunarity = if lacunarity.is_finite() && lacunarity > 0.0 {
        lacunarity
    } else {
        2.0
    };
    let gain = if gain.is_finite() && gain > 0.0 {
        gain
    } else {
        0.5
    };
    let mut sum = 0.0;
    let mut amplitude = 1.0;
    let mut frequency = 1.0;
    let mut total = 0.0;
    for octave in 0..octaves {
        let octave_seed = seed.wrapping_add(octave.wrapping_mul(0x9E37_79B9));
        sum += amplitude * noise2(x * frequency, y * frequency, octave_seed);
        total += amplitude;
        frequency *= lacunarity;
        amplitude *= gain;
    }
    if total > 0.0 {
        sum / total
    } else {
        0.0
    }
}

/// Quintic fade `6t^5 - 15t^4 + 10t^3` (zero first and second derivatives).
fn fade(t: f64) -> f64 {
    t * t * t * t.mul_add(t * 6.0 - 15.0, 10.0)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// splitmix64-inspired integer hash mixed with the seed.
#[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
fn hash2(x: i64, y: i64, seed: u32) -> u32 {
    let mut h = u64::from(seed) ^ 0x9E37_79B9_7F4A_7C15;
    h ^= (x as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= (y as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (h ^ (h >> 31)) as u32
}

/// One of eight unit-ish gradients selected by the low hash bits.
fn gradient(hash: u32, x: f64, y: f64) -> f64 {
    match hash & 7 {
        0 => (x + y) * std::f64::consts::FRAC_1_SQRT_2,
        1 => (-x + y) * std::f64::consts::FRAC_1_SQRT_2,
        2 => (x - y) * std::f64::consts::FRAC_1_SQRT_2,
        3 => (-x - y) * std::f64::consts::FRAC_1_SQRT_2,
        4 => x,
        5 => -x,
        6 => y,
        _ => -y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_deterministic_and_seeded() {
        let a = noise2(0.25, 0.75, 7);
        let b = noise2(0.25, 0.75, 7);
        assert_eq!(a.to_bits(), b.to_bits());
        assert_ne!(a.to_bits(), noise2(0.25, 0.75, 8).to_bits());
        // Integer lattice points are exactly zero for this gradient set.
        assert_eq!(noise2(3.0, -2.0, 0).to_bits(), 0.0f64.to_bits());
    }

    #[test]
    fn noise_is_continuous_and_bounded() {
        let mut previous = noise2(0.0, 0.5, 1);
        for step in 1..=1000 {
            let x = f64::from(step) / 100.0;
            let value = noise2(x, 0.5, 1);
            assert!(value.abs() <= 1.0, "noise {value} out of range at {x}");
            assert!((value - previous).abs() < 0.25, "jump at {x}");
            previous = value;
        }
    }

    #[test]
    fn fbm_octaves_stay_bounded_and_deterministic() {
        let a = fbm2(0.3, -0.7, 3, 5, 2.0, 0.5);
        let b = fbm2(0.3, -0.7, 3, 5, 2.0, 0.5);
        assert_eq!(a.to_bits(), b.to_bits());
        assert!(a.abs() <= 1.0);
        assert_ne!(a.to_bits(), fbm2(0.3, -0.7, 4, 5, 2.0, 0.5).to_bits());
    }

    #[test]
    fn pinned_values_do_not_drift() {
        // Bit patterns are part of the MDF contract: a platform change that
        // moves these must be a deliberate spec bump.
        assert_eq!(noise2(0.25, 0.75, 7).to_bits(), 13_823_589_281_435_947_036);
        assert_eq!(
            fbm2(0.3, -0.7, 3, 5, 2.0, 0.5).to_bits(),
            13_812_980_924_112_478_779
        );
    }
}
