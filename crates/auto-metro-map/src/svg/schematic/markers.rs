use super::*;
use crate::svg::tracks::strands::groups;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Stop,
    Hub,
    End,
}

pub(in crate::svg) struct Marker {
    kind: Kind,
    pub(super) spine: Vec<Point>,
    extra: f64,
    drift: Point,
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

impl Marker {
    pub(super) fn new(station: &MapStation, anchor: Point, arms: &[Arm], linked: bool, colors: &[LinePaint], u: f64) -> Self {
        let kind = match *station.lines.as_slice() {
            _ if linked || station.lines.len() > 1 => Kind::Hub,
            [line] if terminal(arms, line) => Kind::End,
            [line] if arms.iter().filter(|arm| arm.lines.contains(&line)).count() > 2 => Kind::Hub,
            _ => Kind::Stop,
        };
        let mut points = Vec::new();
        let mut original = Vec::new();
        for arm in arms {
            let lanes = groups(&arm.lines, colors);
            let mut index = 0;
            for (j, lines) in lanes.iter().enumerate() {
                let offset = (j as f64 - (lanes.len() - 1) as f64 / 2.) * arm.width;
                let at = along(arm.at, right(arm.dir), offset);
                for line in *lines {
                    if station.lines.contains(line) {
                        points.push(at);
                        original.push(arm.lane(index));
                    }
                    index += 1;
                }
            }
        }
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
    pub(in crate::svg) fn align(&mut self, station: &MapStation, contacts: &[(usize, Point)], u: f64) {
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

    pub(in crate::svg) fn covers(&self, p: Point, u: f64) -> bool {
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
        if !self.strong() || name.angle != 0. {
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

pub(super) fn circle(out: &mut Markup, at: Point, r: f64, color: Color) {
    let [x, y] = at.map(Num);
    let _ = write!(out, r#"<circle cx="{x}" cy="{y}" r="{}" fill="{color}"/>"#, Num(r));
}

pub(super) fn end(out: &mut Markup, at: Point, u: f64, face: Color, color: &str) {
    let [x, y] = at.map(Num);
    let _ = write!(
        out,
        r#"<circle cx="{x}" cy="{y}" r="{}" fill="{face}" stroke="{color}" stroke-width="{}"/>"#,
        Num(0.77 * u),
        Num(0.46 * u)
    );
}

pub(super) fn stroke(out: &mut Markup, points: &[Point], width: f64, color: Color, dots: Option<f64>) {
    draw_path(out, points, width, color, dots, true);
}

fn draw_path(out: &mut Markup, points: &[Point], width: f64, color: Color, dots: Option<f64>, marker: bool) {
    if let &[p] = points {
        circle(out, p, width / 2., color);
        return;
    }
    out.push_str(r#"<path d=""#);
    for (i, p) in points.iter().enumerate() {
        let [x, y] = p.map(Num);
        let _ = write!(out, "{}{x} {y}", if i == 0 { 'M' } else { 'L' });
    }
    if marker && points.len() > 2 {
        let _ = write!(out, r#"Z" fill="{color}""#);
    } else {
        out.push_str(r#"" fill="none""#);
    }
    if let Some(step) = dots {
        let _ = write!(out, r#" stroke-dasharray="0 {}""#, Num(step));
        if !marker {
            let length = points.array_windows().map(|&[a, b]| distance(a, b)).sum::<f64>();
            let _ = write!(out, r#" pathLength="{}""#, Num((length / step).round().max(1.) * step));
        }
    }
    let cap = if marker || dots.is_some() { "round" } else { "butt" };
    let _ = write!(out, r#" stroke="{color}" stroke-width="{}" stroke-linecap="{cap}" stroke-linejoin="round"/>"#, Num(width));
}

pub(super) fn endpoints(markers: &[Marker], [a, b]: [usize; 2]) -> [Point; 2] {
    let pairs = markers[a].spine.iter().flat_map(|&x| markers[b].spine.iter().map(move |&y| [x, y]));
    pairs.min_by(|[x, y], [v, w]| distance(*x, *y).total_cmp(&distance(*v, *w))).unwrap()
}

impl Marker {
    pub(super) fn center(&self) -> Point {
        mean(&self.spine)
    }
}

pub(super) fn paint(
    out: &mut Markup,
    map: &Map,
    markers: &[Marker],
    colors: &[LinePaint],
    walks: &[walking::Link],
    p: Palette,
    u: f64,
) {
    let short: Vec<_> = walks.iter().filter(|w| !w.dotted).collect();
    let long: Vec<_> = walks.iter().filter(|w| w.dotted).map(|w| &w.points).collect();
    out.push_str(r#"<g id="stations">"#);
    for (kind, class) in [(Kind::Stop, "stops"), (Kind::Hub, "hubs"), (Kind::End, "ends")] {
        if kind == Kind::Hub {
            out.push_str(r#"<g class="walks">"#);
            for pair in &long {
                out.push_str(r#"<g class="walk">"#);
                draw_path(out, pair, 0.46 * u, p.ink, Some(u), false);
                out.push_str("</g>");
            }
            out.push_str("</g>");
        }
        let _ = write!(out, r#"<g class="{class}">"#);
        for (station, m) in map.stations.iter().zip(markers).filter(|(_, m)| m.kind == kind) {
            let color = station.lines.first().and_then(|&i| colors.get(i)).map_or("#1b2430", |c| &c.color);
            let _ = write!(out, r#"<g data-station="{}">"#, escape(&station.id));
            match kind {
                Kind::Stop => {
                    let fill = if Color::parse(color).is_some_and(|c| c.light() > 0.5) { DARK_INK } else { p.face };
                    circle(out, m.spine[0], 0.33 * u, fill);
                }
                Kind::End => end(out, m.spine[0], u, p.face, color),
                Kind::Hub => stroke(out, &m.spine, 2.2 * u + 2. * m.extra, p.ring(), None),
            }
            out.push_str("</g>");
        }
        if kind == Kind::Hub {
            if !map.station_groups.is_empty() {
                out.push_str(r#"<g id="station-connectors">"#);
            }
            for pair in &short {
                out.push_str(r#"<g class="walk">"#);
                draw_path(out, &pair.points, u, p.ring(), None, map.internal_link(pair.ends));
                out.push_str("</g>");
            }
            if !map.station_groups.is_empty() {
                out.push_str("</g>");
            }
            // The common face pass erases seams between touching hubs.
            out.push_str(r#"<g pointer-events="none">"#);
            for m in markers.iter().filter(|m| m.kind == kind) {
                stroke(out, &m.spine, 1.6 * u + 2. * m.extra, p.face, None);
            }
            for pair in &short {
                draw_path(out, &pair.points, 0.44 * u, p.face, None, map.internal_link(pair.ends));
            }
            out.push_str("</g>");
        }
        out.push_str("</g>");
    }
    out.push_str("</g>");
}
