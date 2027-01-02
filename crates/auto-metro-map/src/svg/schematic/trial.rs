//! Clearance envelopes for the shared Classic/Transit layout search.
//! These bounds also determine the saved grid, font size and line breaks.
//! Never use them to paint or audit a finished schematic.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Stop,
    Hub,
    End,
}

pub(super) struct Envelope {
    kind: Kind,
    pub(super) spine: Vec<Point>,
    extra: f64,
    pub(super) drift: Point,
}

fn mean(points: &[Point]) -> Point {
    points.iter().fold([0.; 2], |a, &b| along(a, b, 1.)).map(|v| v / points.len() as f64)
}

// Monotone chain. Collinear interior points must not turn a capsule into
// a polygon, even on a diagonal with rounded coordinates.
fn hull(mut points: Vec<Point>, u: f64) -> (Vec<Point>, f64) {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup_by(|a, b| distance(*a, *b) < u * 0.001);
    if points.len() <= 2 {
        return (points, 0.);
    }
    let mut outline = Vec::new();
    for _ in 0..2 {
        let start = outline.len();
        for &p in &points {
            while outline.len() >= start + 2 {
                let a = outline[outline.len() - 2];
                let b = outline[outline.len() - 1];
                if dot(right(delta(b, a)), delta(p, a)) > 1e-7 * u * u {
                    break;
                }
                outline.pop();
            }
            outline.push(p);
        }
        outline.pop();
        points.reverse();
    }
    let mut length = 0.;
    let mut axis = [1., 0.];
    for &a in &outline {
        for &b in &outline {
            if distance(a, b) > length {
                length = distance(a, b);
                axis = direction(a, b);
            }
        }
    }
    let (lo, hi) = outline
        .iter()
        .map(|&p| dot(p, right(axis)))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
    if hi - lo > 0.55 * length && length < 3.25 * u {
        let center = mean(&outline);
        let extra = outline.iter().map(|&p| distance(center, p)).fold(0., f64::max);
        (vec![center], extra)
    } else {
        (outline, 0.)
    }
}

impl Envelope {
    pub(super) fn new(kind: Kind, anchor: Point, points: Vec<Point>, original: Vec<Point>, u: f64) -> Self {
        if points.is_empty() {
            return Self { kind, spine: vec![anchor], extra: 0., drift: [0.; 2] };
        }
        if kind != Kind::Hub {
            let drift = delta(mean(&points), mean(&original));
            return Self { kind, spine: vec![along(anchor, drift, 1.)], extra: 0., drift };
        }
        // An outer lane can carry more services than its opposite.
        // Use the two outlines, so service multiplicity cannot bias the centre.
        let before = mean(&hull(original, u).0);
        let (mut spine, extra) = hull(points, u);
        let drift = delta(mean(&spine), before);
        // The placement pass may have slid the platform along the track
        // to clear a non-stopping service. Keep that placement, even for a
        // hub consisting of several former islands. Only merging moves it.
        let shift = delta(anchor, before);
        for point in &mut spine {
            *point = along(*point, shift, 1.);
        }
        Self { kind, spine, extra, drift }
    }

    // Keep the platform slide only if the final serving lanes still reach
    // the marker. Translate the existing outline without changing its size.
    pub(super) fn align(&mut self, station: &MapStation, contacts: &[(usize, Point)], u: f64) {
        let gap = |point| self.edges().map(|(a, b)| point_distance(point, a, b)).fold(f64::INFINITY, f64::min);
        let mut nearest = f64::INFINITY;
        let mut farthest: f64 = 0.;
        for &line in &station.lines {
            let d = contacts.iter().filter(|c| c.0 == line).map(|c| gap(c.1)).fold(f64::INFINITY, f64::min);
            nearest = nearest.min(d);
            farthest = farthest.max(d);
        }
        if nearest <= 0.3 * u && farthest <= self.radius(u) {
            return;
        }
        let points: Vec<_> = contacts.iter().filter(|c| station.lines.contains(&c.0)).map(|c| c.1).collect();
        if points.is_empty() {
            return;
        }
        let center = mean(&hull(points.clone(), u).0);
        let target = if self.spine.len() == 1 {
            // A round hub between two offset pairs can be centred in the
            // gap. Prefer the actual contact closest to the bundle centre.
            *points.iter().min_by(|&&a, &&b| distance(a, center).total_cmp(&distance(b, center))).unwrap()
        } else {
            center
        };
        let shift = delta(target, mean(&self.spine));
        for point in &mut self.spine {
            *point = along(*point, shift, 1.);
        }
    }

    pub(super) fn gap(&self, p: Point, u: f64) -> f64 {
        let d = self.edges().map(|(a, b)| point_distance(p, a, b)).fold(f64::INFINITY, f64::min);
        if self.spine.len() > 2 && self.edges().all(|(a, b)| dot(delta(p, a), right(delta(b, a))) >= 0.) {
            -d - self.radius(u)
        } else {
            d - self.radius(u)
        }
    }

    pub(super) fn strong(&self) -> bool {
        self.kind != Kind::Stop
    }

    pub(super) fn radius(&self, u: f64) -> f64 {
        self.extra
            + u * match self.kind {
                Kind::Stop => 0.33,
                Kind::Hub => 1.1,
                Kind::End => 1.,
            }
    }

    pub(super) fn edges(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        self.spine.iter().copied().zip(self.spine.iter().copied().cycle().skip(1))
    }

    pub(super) fn covers(&self, p: Point, u: f64) -> bool {
        self.strong()
            && (self.edges().any(|(a, b)| point_distance(p, a, b) <= self.extra + 0.875 * u)
                || (self.spine.len() > 2 && self.edges().all(|(a, b)| dot(delta(p, a), right(delta(b, a))) >= 0.)))
    }

    pub(super) fn bounds(&self, u: f64) -> Rect {
        self.spine.iter().map(|&p| Rect::between(p, p)).reduce(Rect::union).unwrap().grow(self.radius(u))
    }

    pub(super) fn move_name(&self, name: &mut Label, ink: Ink) {
        let Ink { scale, width, size, .. } = ink;
        let u = width / 1.25;
        name.at = along(name.at, self.drift, 1. / scale);
        if name.angle != 0. {
            return;
        }
        if !self.strong() {
            return;
        }
        let at = pixels(name.at, scale);
        let size = name.size(size);
        let factor = match name.anchor {
            Anchor::Start => 0.,
            Anchor::Middle => 0.5,
            Anchor::End => 1.,
        };
        let Some(bounds) = name
            .text
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let fs = name.row_size(i, size);
                let w = crate::text::text_width(row, fs);
                let x = at[0] - factor * w;
                let y = at[1] + i as f64 * LEADING * size;
                Rect::between([x, y - 0.86 * fs], [x + w, y + 0.14 * fs])
            })
            .reduce(Rect::union)
        else {
            return;
        };
        let clear = |shift| {
            let rect = Rect::between(along(bounds.min, shift, 1.), along(bounds.max, shift, 1.));
            let [[l, t], [r, b]] = [rect.min, rect.max];
            let needed = self.radius(u) + 0.5 * u;
            self.edges().all(|(a, z)| {
                distance(a, rect.nearest(a)) >= needed
                    && [[l, t], [r, t], [r, b], [l, b], [l, t]]
                        .array_windows()
                        .all(|&[p, q]| segment_distance(a, z, p, q) >= needed)
            })
        };
        if clear([0.; 2]) {
            return;
        }
        let [sx, sy] = delta(bounds.center(), mean(&self.spine)).map(f64::signum);
        for step in 1..=32 {
            for axis in [[1. - 2. * factor, 0.], [0., sy], [sx, 0.]] {
                let shift = axis.map(|v| v * step as f64 * 0.05 * u);
                if axis != [0.; 2] && clear(shift) {
                    name.at = along(name.at, shift, 1. / scale);
                    return;
                }
            }
        }
    }
}

pub(super) fn endpoints(a: &Envelope, b: &Envelope) -> [Point; 2] {
    let pairs = a.spine.iter().flat_map(|&x| b.spine.iter().map(move |&y| [x, y]));
    pairs.min_by(|[x, y], [v, w]| distance(*x, *y).total_cmp(&distance(*v, *w))).unwrap()
}

impl Envelope {
    pub(super) fn center(&self) -> Point {
        mean(&self.spine)
    }
}

// A line starting inside a convex offset hull has a single exit. Use
// the signed distance so circles, capsules and multi-lane hulls agree.
pub(super) fn exit(m: &Envelope, inside: Point, outside: Point, u: f64) -> Option<Point> {
    if m.gap(outside, u) <= 0. {
        return None;
    }
    let d = delta(outside, inside);
    if let &[center] = m.spine.as_slice() {
        let dir = direction(inside, outside);
        let side = dot(delta(center, inside), right(dir));
        let r = m.radius(u);
        let reach = (r * r - side * side).max(0.).sqrt();
        return Some(along(inside, dir, dot(delta(center, inside), dir) + reach));
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..34 {
        let t = (lo + hi) * 0.5;
        if m.gap(along(inside, d, t), u) < 0. {
            lo = t;
        } else {
            hi = t;
        }
    }
    Some(along(inside, d, hi))
}

pub(super) fn walk_radius([a, b]: [Point; 2], u: f64) -> f64 {
    if distance(a, b) > 12. * u {
        0.23 * u
    } else {
        0.5 * u
    }
}
