//! Reflection of the filled track outline, including corners between stations.

use super::{norm, sub, Point, Report, EPS};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RingShape {
    /// Index in the measured network's line order.
    pub line: usize,
    pub stops: usize,
    pub centre: Point,
    pub width: f64,
    pub symmetry: f64,
}

// Integral of max(a - b, 0) for two linear functions over a unit strip.
// A change of sign leaves a triangle instead of a trapezoid.
fn positive(a: Point, b: Point) -> f64 {
    let [x, y] = sub(a, b);
    let (lo, hi) = (x.min(y), x.max(y));
    if hi <= 0. {
        0.
    } else if lo >= 0. {
        (lo + hi) / 2.
    } else {
        hi * hi / (2. * (hi - lo))
    }
}

fn overlap(points: &[Point], axis: usize, centre: f64) -> f64 {
    // Slice parallel to the reflection direction. Between two vertex
    // heights the boundary order of a simple polygon cannot change.
    let mut levels: Vec<_> = points.iter().map(|p| p[1 - axis]).collect();
    levels.sort_by(f64::total_cmp);
    levels.dedup();
    let mut cuts = Vec::new();
    let (mut area, mut common) = (0., 0.);
    for &[low, high] in levels.array_windows() {
        cuts.clear();
        for (&p, &q) in points.iter().zip(points.iter().cycle().skip(1)) {
            let (y, z) = (p[1 - axis], q[1 - axis]);
            if y.min(z) <= low && y.max(z) >= high {
                cuts.push([low, high].map(|h| p[axis] - centre + (q[axis] - p[axis]) * ((h - y) / (z - y))));
            }
        }
        cuts.sort_unstable_by(|a, b| (a[0] + a[1]).total_cmp(&(b[0] + b[1])));
        // A concave outline can have several disjoint intervals per slice.
        // Integrate |[a,b] ∩ [c,d]| by subtracting the two tails of
        // each interval. This also splits at crossings of reflected edges.
        for &[a, b] in cuts.as_chunks::<2>().0 {
            area += (high - low) * positive(b, a);
            for &[left, right] in cuts.as_chunks::<2>().0 {
                let (c, d) = (right.map(|x| -x), left.map(|x| -x));
                common += (high - low) * (positive(b, c) - positive(a, c) - positive(b, d) + positive(a, d));
            }
        }
    }
    if area <= EPS {
        return 0.;
    }
    (common / (2. * area - common)).clamp(0., 1.)
}

pub(super) fn record(report: &mut Report, line: usize, stops: usize, points: &[Point]) {
    let bounds = [0, 1].map(|axis| {
        let values = points.iter().map(|p| p[axis]);
        [values.clone().fold(f64::INFINITY, f64::min), values.fold(f64::NEG_INFINITY, f64::max)]
    });
    let centre = bounds.map(|[lo, hi]| (lo + hi) / 2.);
    let width = bounds[0][1] - bounds[0][0];
    let symmetry = overlap(points, 0, centre[0]).min(overlap(points, 1, centre[1]));
    report.ring_symmetry = report.ring_symmetry.min(symmetry);
    for other in &report.ring_shapes {
        let span = width.min(other.width);
        if span > EPS {
            report.ring_centres = report.ring_centres.max(norm(sub(centre, other.centre)) / span);
        }
    }
    report.ring_shapes.push(RingShape { line, stops, centre, width, symmetry });
}
