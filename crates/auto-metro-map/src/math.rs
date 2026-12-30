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
    use super::{exp, hypot, ln, powf};
    use std::f64::consts::{FRAC_1_SQRT_2, LN_2, SQRT_2};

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

    #[test]
    fn logarithm_keeps_the_rounding_at_the_mantissa_cutoff() {
        // At 2^(5/2), reducing the mantissa one step earlier changes the last bit.
        let x = 4. * SQRT_2;
        let expected = 2.5 * LN_2;
        assert_eq!(ln(x), expected);
        assert!(ln(x.next_down()) <= expected && expected <= ln(x.next_up()));
    }

    #[test]
    fn special_values_keep_their_sign_and_category() {
        for zero in [0., -0.] {
            assert_eq!(ln(zero), f64::NEG_INFINITY);
            assert_eq!(exp(zero), 1.);
            assert_eq!(powf(zero, 2.4).to_bits(), 0);
            assert_eq!(powf(zero, -1.), f64::INFINITY);
            assert_eq!(powf(0.75, zero), 1.);
        }
        for x in [-1., f64::NEG_INFINITY, f64::NAN] {
            assert!(ln(x).is_nan());
            assert!(powf(x, 0.5).is_nan());
        }
        assert_eq!(ln(f64::INFINITY), f64::INFINITY);
        assert_eq!(ln(1.), 0.);
        assert_eq!(ln(f64::MAX), 1024. * LN_2);
        assert_eq!(exp(f64::NEG_INFINITY).to_bits(), 0);
        assert_eq!(exp(f64::INFINITY), f64::INFINITY);
        assert_eq!(exp(f64::from_bits(1)), 1.);
        assert!(exp(f64::NAN).is_nan());
        assert!(powf(0.5, f64::NAN).is_nan());
        assert_eq!(powf(1., 2.4), 1.);
    }

    // A single significand bit below the normal range, a biased exponent above it.
    fn power_of_two(n: i32) -> f64 {
        if n < -1022 {
            f64::from_bits(1_u64 << (n + 1074))
        } else {
            f64::from_bits(((n + 1023) as u64) << 52)
        }
    }

    #[test]
    fn logarithms_track_binary_powers_and_their_neighbors() {
        for n in -1074..=1023 {
            let power = power_of_two(n);
            let expected = f64::from(n) * LN_2;
            let tolerance = 2. * f64::EPSILON * expected.abs().max(1.);
            let inputs = [power.next_down(), power, power.next_up()];
            let logs = inputs.map(ln);
            assert!(logs.is_sorted(), "ln around 2^{n}: {logs:?}");
            for (x, y) in inputs.into_iter().zip(logs) {
                if x > 0. {
                    // d/(1+d) <= ln(1+d) <= d, even for widely spaced subnormals.
                    let d = (x - power) / power;
                    let bounds = d / (1. + d) - tolerance..=d + tolerance;
                    assert!(bounds.contains(&(y - expected)), "ln({x:?}) = {y:?} next to 2^{n}");
                }
            }
        }
    }

    #[test]
    fn exponentials_track_binary_powers_and_their_neighbors() {
        fn check(x: f64, expected: f64) {
            let values = [x.next_down(), x, x.next_up()].map(exp);
            assert!(values.is_sorted(), "exp around {x:?}: {values:?}");
            // Rounding x and stepping one float away perturb exp(x) by O(|x|) ulps.
            let tolerance = 3. * f64::EPSILON * x.abs().max(1.);
            for actual in values {
                assert!((actual / expected - 1.).abs() <= tolerance, "exp near {x:?} = {actual:?}, expected {expected:?}");
            }
        }

        for n in -1074..=1023 {
            let power = power_of_two(n);
            check(f64::from(n) * LN_2, power);
            // The nearest exponent switches at n + 1/2. Below this range
            // the spacing of subnormals dominates the relative error.
            if n >= -1023 {
                check((f64::from(n) + 0.5) * LN_2, power * SQRT_2);
            }
        }
    }

    #[test]
    fn exponentials_cross_underflow_and_overflow_at_adjacent_inputs() {
        // After rounding, these products are the last inputs below half
        // the smallest subnormal and below overflow, respectively.
        let low = -1075. * LN_2;
        assert_eq!(exp(-746.).to_bits(), 0);
        assert_eq!(exp(low).to_bits(), 0);
        assert_eq!(exp(low.next_up()).to_bits(), 1);
        assert_eq!(exp(-745.).to_bits(), 1);
        let high = 1024. * LN_2;
        assert!((power_of_two(1023)..=f64::MAX).contains(&exp(high)));
        assert_eq!(exp(high.next_up()), f64::INFINITY);
        assert_eq!(exp(710.), f64::INFINITY);

        assert_eq!(powf(2., -1075.).to_bits(), 0);
        assert_eq!(powf(2., -1074.).to_bits(), 1);
        assert_eq!(powf(2., 1025.), f64::INFINITY);
        assert!((powf(power_of_two(-1074), 0.5) / power_of_two(-537) - 1.).abs() < 1e-13);
    }

    fn check_rational_powers(bases: impl IntoIterator<Item = f64>, p: i32, q: i32) {
        // (x^(p/q))^q = x^p. Use only multiplication for the integer powers.
        let product = |x: f64, n| (0..n).fold(1., |y, _| y * x);
        let exponent = f64::from(p) / f64::from(q);
        let mut previous = 0.;
        for x in bases {
            let y = powf(x, exponent);
            assert!(previous < y, "powf({x}, {exponent}) = {y:?}");
            let error = (product(y, q) / product(x, p) - 1.).abs();
            assert!(error <= 8. * f64::EPSILON * f64::from(p + q), "powf({x}, {exponent}) identity error {error}");
            previous = y;
        }
    }

    #[test]
    fn paper_ratios_and_colour_channels_follow_fractional_powers() {
        let ratios = [0.5, 9. / 16., 0.62, 0.625, FRAC_1_SQRT_2, 0.75, 1., 1.25, 4. / 3., SQRT_2, 16. / 9., 2.];
        // Square roots, squares and the 0.22, 1.12 and 1.22 paper fitting exponents.
        for (p, q) in [(1, 2), (2, 1), (11, 50), (28, 25), (61, 50)] {
            check_rational_powers(ratios, p, q);
        }
        // The nonlinear sRGB branch starts at channel 11. Check gamma 2.2 and 2.4.
        for p in [11, 12] {
            let channels = (11..=255).map(|v| (f64::from(v) / 255. + 0.055) / 1.055);
            check_rational_powers(channels, p, 5);
        }
    }
}
