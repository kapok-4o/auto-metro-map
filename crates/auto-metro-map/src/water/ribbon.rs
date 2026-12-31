//! A circular fillet has tangent setback r tan(turn / 2). Use the same
//! tangencies for the painted stroke, type placement and bank checks.
use super::*;

pub(super) fn unit(v: Point) -> Point {
    mul(v, 1. / norm2(v).sqrt().max(1e-12))
}

impl Width {
    pub(super) fn factor(self) -> f64 {
        match self {
            Self::Wide => 3.2,
            Self::Narrow => 2.2,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Bend {
    pub enter: Point,
    pub exit: Point,
    pub sweep: bool,
    angle: f64,
}

pub(super) fn bends(line: &[Point], radius: f64) -> Option<Vec<Bend>> {
    let mut out = Vec::new();
    for (i, &p) in line.iter().enumerate() {
        let mut corner = Bend { enter: p, exit: p, sweep: false, angle: 0. };
        if i > 0 && i + 1 < line.len() {
            let a = unit(sub(p, line[i - 1]));
            let b = unit(sub(line[i + 1], p));
            let cos = dot(a, b);
            if cos < -0.999999 {
                return None;
            }
            if cos < 0.999999 {
                let cut = radius * ((1. - cos) / (1. + cos)).sqrt();
                corner = Bend {
                    enter: sub(p, mul(a, cut)),
                    exit: add(p, mul(b, cut)),
                    sweep: cross(a, b) > 0.,
                    angle: crate::math::acos(cos),
                };
            }
        }
        if let Some(&Bend { exit, .. }) = out.last() {
            if dot(sub(corner.enter, exit), unit(sub(p, line[i - 1]))) < -1e-8 {
                return None;
            }
        }
        out.push(corner);
    }
    Some(out)
}

pub(super) fn sample(line: &[Point], radius: f64) -> Option<Vec<Point>> {
    let corners = bends(line, radius)?;
    let mut result = vec![line[0]];
    for (i, c) in corners.iter().enumerate().skip(1) {
        result.push(c.enter);
        if c.angle > 0. {
            let dir = unit(sub(line[i], line[i - 1]));
            let sign = if c.sweep { 1. } else { -1. };
            let v = mul([dir[1], -dir[0]], sign * radius);
            let center = sub(c.enter, v);
            let steps = (c.angle * 12.).ceil() as usize;
            for j in 1..steps {
                let (s, t) = crate::math::sin_cos(sign * c.angle * j as f64 / steps as f64);
                result.push(add(center, [t * v[0] - s * v[1], s * v[0] + t * v[1]]));
            }
            result.push(c.exit);
        }
    }
    result.dedup();
    Some(result)
}

// Extend only a free tail already two cells beyond the outermost track.
// If that last strip is occupied by type, the round cap stays in place.
pub(super) fn paint(d: &mut String, line: &[Point], scale: f64, band: f64) -> Option<Vec<[Point; 2]>> {
    if line.len() < 2 {
        return None;
    }
    let turns = bends(line, band / scale)?;
    let [x, y] = mul(line[0], scale);
    let _ = write!(d, "M{x:.5} {y:.5}");
    let mut runs = Vec::new();
    for &[a, b] in turns.array_windows() {
        let [x, y] = mul(b.enter, scale);
        let _ = write!(d, "L{x:.5} {y:.5}");
        runs.push([mul(a.exit, scale), [x, y]]);
        if b.angle > 0. {
            let [x, y] = mul(b.exit, scale);
            let _ = write!(d, "A{band:.5} {band:.5} 0 0 {} {x:.5} {y:.5}", u8::from(b.sweep));
        }
    }
    Some(runs)
}
