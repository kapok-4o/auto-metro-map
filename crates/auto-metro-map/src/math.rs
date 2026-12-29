//! A one-ulp difference in a distance or angle can change which move the
//! router accepts. Use the same Rust implementations on every target.
//! The importer also needs the same distances when merging platforms.

use std::f64::consts::{FRAC_2_PI, FRAC_PI_2, FRAC_PI_4, LN_2, LOG2_E, PI, SQRT_2, TAU};

// Reduce the angles used by the layout to [-pi/4, pi/4]. Keep the low
// part of pi/2 when subtracting a quadrant near a multiple of pi/2.
pub(crate) fn sin_cos(x: f64) -> (f64, f64) {
    let x = if x.abs() > 1024. { x % TAU } else { x };
    let q = (x * FRAC_2_PI).round();
    let high = (-q).mul_add(FRAC_PI_2, x);
    let low = q * 6.123233995736766e-17;
    let r = high - low;
    let dr = (high - r) - low;
    let z = -r * r;
    // Through degrees 19 and 18 the first omitted terms are below 4e-20.
    let (mut s, mut c) = (1., 1.);
    for i in (2..=9).rev() {
        let n = f64::from(2 * i);
        s = 1. + z * s / (n * (n + 1.));
        if i > 2 {
            c = 1. + z * c / (n * (n - 1.));
        }
    }
    // Keep the rounding errors of the leading terms. One bit of
    // longitude scale can change the starting grid for a whole city.
    let head = 1. + z * 0.5;
    let tail = (1. - head) + z * 0.5 + (-r).mul_add(r, -z) * 0.5;
    let c = head + (tail + z * z / 24. * c - dr * r);
    let s = r + (r * z / 6. * s + dr * c);
    match q as i32 & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

pub fn cos(x: f64) -> f64 {
    sin_cos(x).1
}

#[cfg(test)]
pub(crate) fn sin(x: f64) -> f64 {
    sin_cos(x).0
}

pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    let (a, b) = (y.abs(), x.abs());
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    let mut z = if a == b { f64::from(a != 0.) } else { a.min(b) / a.max(b) };
    // Reflect about the diagonal so the series argument never exceeds tan(pi/8).
    let diagonal = z > SQRT_2 - 1.;
    if diagonal {
        z = (z - 1.) / (z + 1.);
    }
    let mut sum = 0.;
    for k in (0..=20).rev() {
        sum = 1. / f64::from(2 * k + 1) - z * z * sum;
    }
    let mut t = z * sum;
    if diagonal {
        t += FRAC_PI_4;
    }
    if a > b {
        t = FRAC_PI_2 - t;
    }
    if x.is_sign_negative() {
        t = PI - t;
    }
    t.copysign(y)
}

pub(crate) fn acos(x: f64) -> f64 {
    atan2(((1. - x) * (1. + x)).sqrt(), x)
}

// Layout costs use ln for positive ratios and exp for acceptance
// probabilities. Reducing by powers of two bounds both Taylor series.
pub(crate) fn ln(x: f64) -> f64 {
    if x == 0. {
        return f64::NEG_INFINITY;
    }
    if x < 0. {
        return f64::NAN;
    }
    if !x.is_finite() {
        return x;
    }
    if x < f64::MIN_POSITIVE {
        return ln(x * (1_u64 << 52) as f64) - 52. * LN_2;
    }
    let mut n = (x.to_bits() >> 52) as i32 - 1023;
    let mut m = f64::from_bits((x.to_bits() & ((1 << 52) - 1)) | 1f64.to_bits());
    if m > SQRT_2 {
        m *= 0.5;
        n += 1;
    }
    // ln(m) = 2 atanh((m-1)/(m+1)).
    let z = (m - 1.) / (m + 1.);
    let mut sum = 0.;
    for k in (0..=10).rev() {
        sum = 1. / f64::from(2 * k + 1) + z * z * sum;
    }
    f64::from(n) * LN_2 + 2. * z * sum
}

pub(crate) fn exp(x: f64) -> f64 {
    if x < -746. {
        return 0.;
    }
    if x > 710. {
        return f64::INFINITY;
    }
    let n = (x * LOG2_E).round();
    let r = (-n).mul_add(LN_2, x) - n * 2.3190468138462996e-17;
    let mut sum = 1.;
    for k in (1..=14).rev() {
        sum = 1. + r * sum / f64::from(k);
    }
    let scale = |i: i32| f64::from_bits(((1023 + i) as u64) << 52);
    let high = (n as i32).clamp(-1022, 1023);
    sum * scale(n as i32 - high) * scale(high)
}

// Positive finite bases are used for paper proportions, projection scales,
// and colour channels. Keep the same rounding in native and Wasm layouts.
pub(crate) fn powf(x: f64, exponent: f64) -> f64 {
    exp(ln(x) * exponent)
}

/// Euclidean length with a fixed order of rounding, even on targets without
/// hardware fused multiply-add. Round the larger square first, then add the
/// smaller square without rounding it separately.
pub fn hypot(x: f64, y: f64) -> f64 {
    let (small, large) = if x.abs() < y.abs() { (x, y) } else { (y, x) };
    if small == 0. && large.is_finite() && large.abs() < 1e150 && (large.abs() >= 1e-150 || large == 0.) {
        return large.abs();
    }
    // Keep the sum of squares normal and finite. Outside this range the
    // general implementation scales the operands before squaring.
    if (1e-150..1e150).contains(&large.abs()) && small.is_finite() {
        small.mul_add(small, large * large).sqrt()
    } else if x.is_infinite() || y.is_infinite() {
        f64::INFINITY
    } else if !small.is_finite() || !large.is_finite() {
        f64::NAN
    } else if large == 0. {
        0.
    } else {
        let scale = f64::from_bits((1023 + 600) << 52);
        if large.abs() < 1. {
            hypot(x * scale, y * scale) / scale
        } else {
            hypot(x / scale, y / scale) * scale
        }
    }
}

// The only integer powers in the layout have a fixed multiplication order.
pub(crate) fn square(x: f64) -> f64 {
    x * x
}

pub(crate) fn fourth(x: f64) -> f64 {
    square(square(x))
}

#[cfg(test)]
mod tests {
    use super::hypot;

    #[test]
    fn london_distances_use_the_same_rounding_in_both_directions() {
        // First differing lengths in graph construction and shape planning.
        for (x, y, expected) in [
            (0x4084_1ecc_7bfc_d78c, 0x4093_2037_7af6_4764, 0x4095_9c3c_119c_de60),
            (0x4065_bea2_0595_8694, 0x4080_e5a7_a637_27da, 0x4081_c001_e162_4280),
        ] {
            let (x, y) = (f64::from_bits(x), f64::from_bits(y));
            assert_eq!(hypot(x, y).to_bits(), expected);
            assert_eq!(hypot(-y, x).to_bits(), expected);
        }
    }

    #[test]
    fn projection_and_rotations_keep_their_precision() {
        // A one-bit change here used to put Paris on a different grid.
        assert_eq!(super::cos(0.8524987427537719).to_bits(), 0x3fe50f2fc3f03d89);
        for i in -180..=180 {
            let x = f64::from(i).to_radians();
            let (s, c) = super::sin_cos(x);
            assert!((s * s + c * c - 1.).abs() < 5e-16);
            assert!((super::atan2(s, c) - x).abs() < 9e-16);
            assert!((super::exp(super::ln(4. + x)) - (4. + x)).abs() < 3e-15);
        }
    }

    #[test]
    fn lengths_survive_extreme_scales() {
        for x in [f64::from_bits(1), f64::MIN_POSITIVE, 1e-200, 1e200, f64::MAX] {
            assert_eq!(hypot(x, 0.), x);
        }
        assert_eq!(hypot(-0., 0.).to_bits(), 0);
        assert_eq!(hypot(f64::INFINITY, f64::NAN), f64::INFINITY);
        assert!(hypot(1., f64::NAN).is_nan());
    }
}
