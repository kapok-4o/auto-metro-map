//! Observe the actual endpoints and name rows after lane merging and marker alignment.
use super::*;

#[derive(Debug, Serialize)]
pub struct WalkMetrics {
    pub ends: [usize; 2],
    pub points: Vec<Point>,
    pub length: f64,
    pub station_gap: f64,
    pub crossings: usize,
    pub names: usize,
    pub attached: [bool; 2],
    pub edge_error: [f64; 2],
    pub angles: [Option<f64>; 2],
}

/// Measure the default schematic painter, using its actual track width as unit.
pub fn walk_metrics(map: &Map, theme: &Theme) -> Vec<WalkMetrics> {
    let mut result = Vec::new();
    if map.links.is_empty() {
        return result;
    }
    let defaults = Theme::default();
    let scale = positive(theme.scale, defaults.scale);
    let (mut map, _) = local_map(map, scale);
    // A layout candidate still carries the classic style when the final
    // typesetter checks the schematic marker contacts.
    if map.style != crate::Style::Schematic {
        map.to_mut().style = crate::Style::Schematic;
    }
    let palette = Palette::new(theme);
    let ink = Ink {
        scale,
        width: (positive(theme.line_width, defaults.line_width) * scale).max(0.1) * map.pen_scale(),
        size: (positive(theme.text_size, defaults.text_size) * scale).max(0.1),
        bg: palette.bg,
        ink: palette.ink,
    };
    let colors: Vec<_> = map.lines.iter().map(|l| palette.line(l, None)).collect();
    let mut drawing = Drawing { body: Markup(None), ..Default::default() };
    let (_, markers, names) = prepare(&map, &colors, ink, &mut drawing, false, true);
    let (paths, rows) = painted_walks(&map, &markers, &names, &drawing, ink);
    result.extend(
        paths.iter().filter(|p| !map.internal_link(p.ends)).map(|p| p.metrics(&map, &markers, &drawing.walk_rails, &rows, ink)),
    );
    result
}

#[derive(Clone)]
pub(super) struct Link {
    pub ends: [usize; 2],
    pub points: Vec<Point>,
    pub dotted: bool,
}

impl Link {
    pub fn new(ends: [usize; 2], markers: &[Marker], u: f64) -> Self {
        let pair = markers::endpoints(markers, ends);
        Self { ends, points: pair.to_vec(), dotted: distance(pair[0], pair[1]) > 12. * u }
    }

    pub fn metrics(&self, map: &Map, markers: &[Marker], rails: &[Rail], names: &[NameBox], ink: Ink) -> WalkMetrics {
        let u = ink.width / 1.25;
        let points = &self.points;
        let station = self.ends.map(|i| &map.stations[i]);
        let edge_error = [0, 1].map(|i| {
            let p = points[i * (points.len() - 1)];
            markers[self.ends[i]].gap(p, u) / u
        });
        let angles = [0, 1].map(|i| {
            let end = i * (points.len() - 1);
            let v = direction(points[end], points[end.abs_diff(1)]);
            rails
                .iter()
                .filter(|r| {
                    station[i].lines.contains(&r.line)
                        && markers[self.ends[i]]
                            .edges()
                            .any(|(a, b)| segment_distance(a, b, r.a, r.b) <= markers[self.ends[i]].radius(u))
                })
                .map(|r| dot(v, direction(r.a, r.b)).abs().min(1.))
                .reduce(f64::max)
                .map(|x| crate::math::acos(x).to_degrees())
        });
        let crossings = rails
            .iter()
            .filter(|r| {
                !station.iter().any(|s| s.lines.contains(&r.line))
                    && points.array_windows().any(|&[a, b]| segment_distance(a, b, r.a, r.b) < 1e-7 * u)
            })
            .map(|r| r.line)
            .collect::<BTreeSet<_>>()
            .len();
        let names = names
            .iter()
            .filter(|n| points.array_windows().any(|&[a, b]| hits_name(a, b, n, u * if self.dotted { 0.23 } else { 0.5 })))
            .map(|n| &n.station)
            .collect::<BTreeSet<_>>()
            .len();
        WalkMetrics {
            ends: self.ends,
            points: points.clone(),
            length: points.array_windows().map(|&[a, b]| distance(a, b)).sum::<f64>() / u,
            station_gap: distance(station[0].at, station[1].at) * ink.scale / u,
            crossings,
            names,
            attached: edge_error.map(|d| d <= 1e-6),
            edge_error,
            angles,
        }
    }
}

// Separating axes of a segment and a rotated row of type.
pub(super) fn hits_name(a: Point, b: Point, n: &NameBox, r: f64) -> bool {
    let center = n.bounds.center();
    [n.axis, right(n.axis), right(direction(a, b))].into_iter().all(|axis| {
        let d = dot(delta(a, center), axis);
        let e = dot(delta(b, center), axis);
        let span = n.ink_extent(axis) + r;
        d.min(e) < span && d.max(e) > -span
    })
}

// A line starting inside a convex offset hull has a single exit. Use
// the signed distance so circles, capsules and multi-lane hulls agree.
fn exit(m: &Marker, inside: Point, outside: Point, u: f64) -> Option<Point> {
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

impl Link {
    pub fn radius(&self, u: f64) -> f64 {
        u * if self.dotted { 0.23 } else { 0.5 }
    }

    pub fn route(&mut self, map: &Map, markers: &[Marker], rails: &[Rail], names: &[NameBox], u: f64) {
        if map.internal_link(self.ends) {
            return;
        }
        let [a, b] = self.ends.map(|i| &markers[i]);
        let (p, q) = (self.points[0], self.points[1]);
        let Some(first) = exit(a, p, q, u) else { return };
        let Some(last) = exit(b, q, p, u) else { return };
        if dot(delta(last, first), delta(q, p)) <= 0. {
            return;
        }
        self.points = vec![first, last];
        let span = distance(first, last);
        let radius = self.radius(u);
        let area = Rect::between(first, last).grow(0.6 * span + radius);
        let other: Vec<_> = markers
            .iter()
            .enumerate()
            .filter(|(i, m)| !self.ends.contains(i) && area.overlaps(m.bounds(u)))
            .map(|(_, m)| m)
            .collect();
        let rows: Vec<_> = names.iter().filter(|n| area.overlaps(n.bounds)).collect();
        let lines: Vec<_> = rails
            .iter()
            .filter(|r| area.overlaps(r.bounds()) && !self.ends.iter().any(|&i| map.stations[i].lines.contains(&r.line)))
            .collect();
        let blocked = |v, w| {
            rows.iter().any(|n| hits_name(v, w, n, radius))
                || other.iter().any(|m| m.edges().any(|(x, y)| segment_distance(v, w, x, y) < m.radius(u) + radius))
                || lines.iter().any(|r| segment_distance(v, w, r.a, r.b) < 1e-7 * u)
        };
        if !blocked(first, last) {
            return;
        }
        // Keep the same two rim points. A corner inside their diameter
        // circle has an obtuse or right interior angle.
        let normal = right(direction(first, last));
        let mut best = 1.3 * span;
        let mut choice = None;
        for i in 1..20 {
            let t = i as f64 / 20.;
            let base = along(first, delta(last, first), t);
            for j in 1..=20 {
                let height = j as f64 * span / 40.;
                for sign in [-1., 1.] {
                    let c = along(base, normal, sign * height);
                    let length = distance(first, c) + distance(c, last);
                    if length > best || dot(delta(first, c), delta(last, c)) > 0. {
                        continue;
                    }
                    if blocked(first, c) || blocked(c, last) {
                        continue;
                    }
                    // Preserve the bounds after rounding to SVG coordinates.
                    let [x, y, z] = [first, c, last].map(|p| p.map(wayfinding::route::printed));
                    if dot(delta(x, y), delta(z, y)) > 0. || distance(x, y) + distance(y, z) > 1.3 * distance(x, z) {
                        continue;
                    }
                    best = length;
                    choice = Some(c);
                }
            }
        }
        if let Some(c) = choice {
            self.points.insert(1, c);
        }
    }
}
