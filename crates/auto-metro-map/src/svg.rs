//! Draw in screen coordinates. In particular, the right normal of an eastbound
//! track points down, and a positive turn sweeps clockwise.

use crate::model::{Anchor, Label, Map, MapLine, MapStation, Point, Track};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt::{self, Write},
};

/// Sizes other than the scale are in grid cells. Colours are RGB hex strings.
/// A partial JSON object inherits the light theme's defaults.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// Pixels per grid cell.
    pub scale: f64,
    pub line_width: f64,
    pub text_size: f64,
    pub font: String,
    pub background: String,
    pub ink: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            scale: 40.0,
            line_width: 0.16,
            text_size: 0.3,
            font: "Inter, 'PingFang SC', 'Noto Sans CJK SC', sans-serif".into(),
            background: "#ffffff".into(),
            ink: "#1c1c1e".into(),
        }
    }
}

impl Theme {
    pub fn light() -> Self {
        Self::default()
    }

    pub fn dark() -> Self {
        Self { background: "#141a24".into(), ink: "#f3f5fa".into(), ..Self::default() }
    }
}

#[derive(Clone, Copy)]
struct Color([u8; 3]);

impl Color {
    fn parse(s: &str) -> Option<Self> {
        let digits = s.strip_prefix('#')?;
        if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let n = u32::from_str_radix(digits, 16).ok()?;
        match digits.len() {
            3 => Some(Self([(n >> 8) as u8 * 17, ((n >> 4) & 15) as u8 * 17, (n & 15) as u8 * 17])),
            6 => Some(Self([(n >> 16) as u8, (n >> 8) as u8, n as u8])),
            _ => None,
        }
    }

    // Relative luminance in linear sRGB, also used for the badge contrast ratio.
    fn light(self) -> f64 {
        let [r, g, b] = self.0.map(|v| {
            let c = f64::from(v) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn lettering(self) -> &'static str {
        // Prefer white on saturated route colours. Switch to dark lettering
        // only when the contrast against white drops below 2.4:1.
        if 1.05 / (self.light() + 0.05) >= 2.4 {
            "#fff"
        } else {
            "#000"
        }
    }

    fn on(self, background: Self) -> Self {
        let base = background.light();
        if base < 0.18 {
            for step in 0..=20 {
                let mixed = Self(self.0.map(|v| v + ((255 - u16::from(v)) * step / 20) as u8));
                if mixed.light() + 0.05 >= 3.0 * (base + 0.05) {
                    return mixed;
                }
            }
        }
        self
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.0;
        write!(f, "#{r:02x}{g:02x}{b:02x}")
    }
}

// Quantize only when writing SVG. Rounding directions before offsetting a
// bundle would make adjacent lanes drift apart on long segments.
struct Num(f64);

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = (self.0 * 100.0).round() as i64;
        if n < 0 {
            f.write_str("-")?;
        }
        let n = n.unsigned_abs();
        write!(f, "{}", n / 100)?;
        match n % 100 {
            0 => Ok(()),
            v if v % 10 == 0 => write!(f, ".{}", v / 10),
            v => write!(f, ".{v:02}"),
        }
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => out.push('\u{fffd}'),
            _ => out.push(c),
        }
    }
    out
}

fn positive(value: f64, default: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value.clamp(0.001, 1e6)
    } else {
        default
    }
}

fn pixels(p: Point, scale: f64) -> Point {
    p.map(|v| if v.is_finite() { (v * scale).clamp(-1e12, 1e12) } else { 0.0 })
}

fn along(p: Point, u: Point, d: f64) -> Point {
    [p[0] + u[0] * d, p[1] + u[1] * d]
}

fn right([x, y]: Point) -> Point {
    [-y, x]
}

fn distance(a: Point, b: Point) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn direction(a: Point, b: Point) -> Point {
    let d = distance(a, b).max(1e-9);
    [(b[0] - a[0]) / d, (b[1] - a[1]) / d]
}

#[derive(Clone, Copy)]
struct Rect {
    min: Point,
    max: Point,
}

impl Rect {
    fn center(self) -> Point {
        along(self.min, delta(self.max, self.min), 0.5)
    }

    fn reach(self, axis: Point) -> f64 {
        dot(axis.map(f64::abs), delta(self.max, self.min)) / 2.0
    }

    fn between(a: Point, b: Point) -> Self {
        Self { min: [a[0].min(b[0]), a[1].min(b[1])], max: [a[0].max(b[0]), a[1].max(b[1])] }
    }

    fn centered([x, y]: Point, [w, h]: Point) -> Self {
        Self { min: [x - w / 2.0, y - h / 2.0], max: [x + w / 2.0, y + h / 2.0] }
    }

    fn grow(self, d: f64) -> Self {
        Self { min: self.min.map(|x| x - d), max: self.max.map(|x| x + d) }
    }

    fn union(self, other: Self) -> Self {
        Self::between(
            [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])],
            [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])],
        )
    }

    fn overlaps(self, other: Self) -> bool {
        self.min[0] < other.max[0] && other.min[0] < self.max[0] && self.min[1] < other.max[1] && other.min[1] < self.max[1]
    }
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn point_distance(p: Point, a: Point, b: Point) -> f64 {
    let d = delta(b, a);
    let t = (dot(delta(p, a), d) / dot(d, d).max(1e-18)).clamp(0.0, 1.0);
    distance(p, along(a, d, t))
}

fn segment_distance(a: Point, b: Point, c: Point, d: Point) -> f64 {
    let across = |p, q, x, y| {
        let n = right(delta(q, p));
        dot(delta(x, p), n) * dot(delta(y, p), n) < 0.0
    };
    if across(a, b, c, d) && across(c, d, a, b) {
        return 0.0;
    }
    point_distance(a, c, d).min(point_distance(b, c, d)).min(point_distance(c, a, b)).min(point_distance(d, a, b))
}

// A round-ended segment bounds a straight piece of painted lane. For an
// arc, cover each half with its chord plus the arc's maximum deviation.
struct Rail {
    a: Point,
    b: Point,
    radius: f64,
    line: usize,
}

impl Rail {
    fn bounds(&self) -> Rect {
        Rect::between(self.a, self.b).grow(self.radius)
    }

    fn hits(&self, rect: Rect) -> bool {
        if !self.bounds().overlaps(rect) {
            return false;
        }
        // The final separating axis is normal to the segment. This keeps
        // empty space near long diagonals available for signs.
        let n = right(delta(self.b, self.a));
        dot(n, delta(rect.center(), self.a)).abs() <= rect.reach(n) + self.radius * distance(self.a, self.b)
    }
}

// The empty corners of a long, tilted station name often contain the
// only free space for a terminal badge. Test both sets of rectangle axes.
struct NameBox {
    bounds: Rect,
    axis: Point,
    half: Point,
}

impl NameBox {
    fn hits(&self, rect: Rect) -> bool {
        if !self.bounds.overlaps(rect) {
            return false;
        }
        let d = delta(rect.center(), self.bounds.center());
        [self.axis, right(self.axis)].into_iter().zip(self.half).all(|(axis, half)| dot(d, axis).abs() <= rect.reach(axis) + half)
    }
}

#[derive(Default)]
struct Drawing {
    rails: Vec<Rail>,
    body: String,
    occupied: Vec<Rect>,
    names: Vec<NameBox>,
}

impl Drawing {
    fn clear(&self, rect: Rect) -> bool {
        !self.occupied.iter().any(|b| b.overlaps(rect))
            && !self.names.iter().any(|name| name.hits(rect))
            && !self.rails.iter().any(|rail| rail.hits(rect))
    }

    fn platform(&self, station: &MapStation, center: Point, axis: Point, span: f64, radius: f64) -> (Point, f64) {
        let clearance = |p| {
            let a = along(p, axis, -span / 2.0);
            let b = along(p, axis, span / 2.0);
            let area = Rect::between(a, b).grow(radius + 0.03);
            self.rails
                .iter()
                .filter(|rail| rail.bounds().overlaps(area) && !station.lines.contains(&rail.line))
                .fold(radius, |r, rail| r.min(segment_distance(a, b, rail.a, rail.b) - rail.radius - 0.03))
        };
        let mut best = (center, clearance(center));
        if best.1 >= 0.65 * radius {
            return best;
        }
        // A separate track can cross the platform even if it isn't in the
        // station's bundle. Slide along the stopping lane before moving aside.
        for dir in [right(axis), axis] {
            for step in 1..=6 {
                for sign in [-1.0, 1.0] {
                    let p = along(center, dir, sign * step as f64 * radius / 2.0);
                    let r = clearance(p);
                    if r > best.1 {
                        best = (p, r);
                        if r >= 0.65 * radius {
                            return best;
                        }
                    }
                }
            }
        }
        if best.1 >= 0.25 * radius {
            return best;
        }
        // Several coincident tracks can occupy the whole local platform.
        // Keep the symbol clear of them even when it has to sit to one side.
        let mut offset = 3.0 * radius;
        for _ in 0..64 {
            offset *= 1.5;
            for sign in [-1.0, 1.0] {
                let p = along(center, axis, offset * sign);
                let r = clearance(p);
                if r >= 0.5 * radius {
                    return (p, r);
                }
            }
        }
        (best.0, radius * 0.25)
    }

    fn bounds(&self) -> Rect {
        self.occupied
            .iter()
            .copied()
            .chain(self.names.iter().map(|name| name.bounds))
            .chain(self.rails.iter().map(Rail::bounds))
            .reduce(Rect::union)
            .unwrap_or(Rect::between([0.0; 2], [0.0; 2]))
    }
}

// Round a whole bundle before offsetting it. The points where the straight
// sections meet the circle have the same longitudinal position in every lane.
struct Bend {
    enter: Point,
    leave: Point,
    incoming: Point,
    outgoing: Point,
    radius: f64,
    side: f64,
}

impl Bend {
    fn new(a: Point, p: Point, b: Point, radius: f64) -> Self {
        let u = direction(a, p);
        let v = direction(p, b);
        let cross = u[0] * v[1] - u[1] * v[0];
        let dot = u[0] * v[0] + u[1] * v[1];
        if cross.abs() < 1e-8 {
            return Self { enter: p, leave: p, incoming: u, outgoing: v, radius: 0.0, side: 0.0 };
        }
        // The tangent length is r * tan(turn / 2). Choose the stable
        // half-angle identity on either side of a right angle.
        let tangent = if dot < 0.0 { (1.0 - dot) / cross.abs() } else { cross.abs() / (1.0 + dot) };
        let trim = (radius * tangent).min(distance(a, p).min(distance(p, b)));
        Self {
            enter: along(p, u, -trim),
            leave: along(p, v, trim),
            incoming: u,
            outgoing: v,
            radius: trim / tangent,
            side: cross.signum(),
        }
    }

    fn shrink(&mut self, p: Point, factor: f64) {
        self.enter = along(p, delta(self.enter, p), factor);
        self.leave = along(p, delta(self.leave, p), factor);
        self.radius *= factor;
    }

    fn middle(&self) -> (Point, Point) {
        if self.side == 0.0 {
            return (self.enter, self.incoming);
        }
        let tangent = direction(self.incoming.map(|v| -v), self.outgoing);
        let center = along(self.enter, right(self.incoming), self.side * self.radius);
        (along(center, right(tangent), -self.side * self.radius), tangent)
    }

    fn append(&self, out: &mut String, shift: f64, record: &mut impl FnMut(Point, f64)) {
        let a = along(self.enter, right(self.incoming), shift);
        let b = along(self.leave, right(self.outgoing), shift);
        let [x, y] = a.map(Num);
        let _ = write!(out, "L{x} {y}");
        record(a, 0.0);
        let [x, y] = b.map(Num);
        let r = self.radius - self.side * shift;
        if r >= 0.005 {
            let (p, u) = self.middle();
            record(along(p, right(u), shift), r);
            record(b, r);
            let r = Num(r);
            let _ = write!(out, "A{r} {r} 0 0 {} {x} {y}", u8::from(self.side > 0.0));
        } else if a != b {
            let _ = write!(out, "L{x} {y}");
            record(b, 0.0);
        }
    }
}

fn offset(index: usize, count: usize, width: f64) -> f64 {
    (index as f64 - (count as f64 - 1.0) / 2.0) * width
}

// Lines and direction are always viewed from the junction looking outwards.
struct Arm {
    at: Point,
    dir: Point,
    lines: Vec<usize>,
    width: f64,
}

impl Arm {
    fn lane(&self, index: usize) -> Point {
        along(self.at, right(self.dir), offset(index, self.lines.len(), self.width))
    }
}

type Junctions = BTreeMap<[u64; 2], Vec<Arm>>;

fn key(at: Point) -> [u64; 2] {
    at.map(|v| if v == 0.0 { 0 } else { v.to_bits() })
}

// Join compatible tracks before rounding. The two ends with the same
// orientation must have reversed lane lists when traversed consecutively.
fn courses(map: &Map, scale: f64) -> Vec<Track> {
    let mut endpoints = BTreeMap::<_, Vec<_>>::new();
    let mut edges = Vec::new();
    for track in &map.tracks {
        let mut points: Vec<_> = track.points.iter().map(|p| pixels(*p, scale)).collect();
        points.dedup_by(|a, b| distance(*a, *b) < 0.001);
        let lines: Vec<_> = track.lines.iter().copied().filter(|&i| i < map.lines.len()).collect();
        if points.len() < 2 || lines.is_empty() {
            continue;
        }
        endpoints.entry(key(points[0])).or_default().push((edges.len(), 0));
        endpoints.entry(key(points[points.len() - 1])).or_default().push((edges.len(), 1));
        edges.push(Track { points, lines });
    }
    // Hand-built maps can put a stop inside a straight instead of splitting
    // the track at the station. Insert only the missing vertices.
    let interior: Vec<_> =
        map.stations.iter().map(|s| pixels(s.at, scale)).filter(|p| !endpoints.contains_key(&key(*p))).collect();
    if !interior.is_empty() {
        for edge in &mut edges {
            let mut path = vec![edge.points[0]];
            for pair in edge.points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let start = path.len();
                path.extend(interior.iter().copied().filter(|&p| p != a && p != b && point_distance(p, a, b) < 1e-7));
                path[start..].sort_by(|&p, &q| distance(p, a).total_cmp(&distance(q, a)));
                path.push(b);
            }
            path.dedup();
            edge.points = path;
        }
    }
    let stops: BTreeMap<_, _> = map.stations.iter().map(|s| (key(pixels(s.at, scale)), &s.lines)).collect();
    let mut next = vec![[None; 2]; edges.len()];
    for (point, incident) in &endpoints {
        // At a local stop there is no marker to hide a change of sides
        // for express services. Carry the incoming order through the whole
        // bundle, even if a separate branch also calls at this station.
        if let Some(served) = stops.get(point) {
            let mut bundles = BTreeMap::<_, Vec<_>>::new();
            for &(edge, end) in incident {
                let lines = &edges[edge].lines;
                if lines.iter().any(|line| !served.contains(line)) {
                    let mut members = lines.clone();
                    members.sort_unstable();
                    bundles.entry(members).or_default().push((edge, end));
                }
            }
            for bundle in bundles.values() {
                if let &[(a, i), (b, j)] = bundle.as_slice() {
                    next[a][i] = Some((b, j));
                    next[b][j] = Some((a, i));
                }
            }
        }
        let &[(a, i), (b, j)] = incident.as_slice() else {
            continue;
        };
        let (left, right) = (&edges[a].lines, &edges[b].lines);
        let compatible = if i == j { left.iter().eq(right.iter().rev()) } else { left == right };
        if compatible {
            next[a][i] = Some((b, j));
            next[b][j] = Some((a, i));
        }
    }
    // Start at open ends. A second pass picks up any remaining cycles.
    let open = (0..edges.len()).flat_map(|e| [(e, 0), (e, 1)]).filter(|&(e, i)| next[e][i].is_none());
    let mut seen = vec![false; edges.len()];
    let mut runs = Vec::new();
    for (mut e, mut i) in open.chain((0..edges.len()).map(|e| (e, 0))) {
        if seen[e] {
            continue;
        }
        let mut lines = edges[e].lines.clone();
        if i == 1 {
            lines.reverse();
        }
        let mut points = Vec::new();
        while !seen[e] {
            seen[e] = true;
            let edge = &mut edges[e];
            if i == 1 {
                edge.points.reverse();
            }
            if !points.is_empty() {
                points.pop();
            }
            points.append(&mut edge.points);
            let Some(pair) = next[e][1 - i] else {
                break;
            };
            (e, i) = pair;
        }
        runs.push(Track { points, lines });
    }
    runs
}

fn bends_for(points: &[Point], closed: bool, n: f64, width: f64, ends: &Junctions) -> Vec<Bend> {
    let last = points.len() - 1;
    let mut bends = Vec::new();
    for i in 1..=if closed { last } else { last - 1 } {
        let (a, p, b) = (points[i - 1], points[i], points[if i == last { 1 } else { i + 1 }]);
        let mut bend = Bend::new(a, p, b, width * (1.25 + n / 2.0));
        if ends.contains_key(&key(p)) {
            // Limit how far the midpoint cuts inside a station corner.
            // Keep room for the inside lane of a shared track.
            let miss = distance(p, bend.middle().0);
            if miss > 0.45 * width {
                let min_radius = if n > 1.0 { n * width / 2.0 } else { 0.0 };
                let factor = (0.45 * width / miss).max(min_radius / bend.radius).min(1.0);
                bend.shrink(p, factor);
            }
        }
        bends.push(bend);
    }
    // Share a short straight between the two fillets that consume it.
    // An isolated turn can use the full length of either straight.
    for i in 0..bends.len() {
        let j = (i + 1) % bends.len();
        if j == 0 && !closed {
            break;
        }
        let (p, q) = (points[i + 1], points[j + 1]);
        let available = distance(p, q);
        let needed = distance(p, bends[i].leave) + distance(q, bends[j].enter);
        if needed > available {
            bends[i].shrink(p, available / needed);
            bends[j].shrink(q, available / needed);
        }
    }
    bends
}

fn tracks(drawing: &mut Drawing, map: &Map, colors: &[Color], scale: f64, width: f64) -> Junctions {
    let mut ends = Junctions::new();
    for station in &map.stations {
        ends.entry(key(pixels(station.at, scale))).or_default();
    }
    drawing.body.push_str(r#"<g id="tracks" fill="none" stroke-linejoin="round" stroke-linecap="round">"#);
    for Track { points, lines } in courses(map, scale) {
        let last = points.len() - 1;
        let closed = last > 2 && points[0] == points[last];
        let n = lines.len() as f64;
        let bends = bends_for(&points, closed, n, width, &ends);
        // A tight hairpin can leave less room than the requested half-width.
        // Narrow the bundle together so the innermost arc never folds back.
        let step = bends.iter().filter(|b| b.side != 0.0 && n > 1.0).fold(width, |w, b| w.min(2.0 * b.radius / n)).max(0.01);
        let arm = |at, dir, reverse| Arm {
            at,
            dir,
            lines: if reverse { lines.iter().rev().copied().collect() } else { lines.clone() },
            width: step,
        };
        for (p, bend) in points[1..].iter().zip(&bends) {
            if let Some(arms) = ends.get_mut(&key(*p)) {
                let (at, dir) = bend.middle();
                arms.push(arm(at, dir, false));
                arms.push(arm(at, dir.map(|v| -v), true));
            }
        }
        let start = arm(points[0], direction(points[0], points[1]), false);
        let end = arm(points[last], direction(points[last], points[last - 1]), true);
        let (origin, dir) = if closed {
            let b = &bends[bends.len() - 1];
            (b.leave, b.outgoing)
        } else {
            (start.at, start.dir)
        };
        let mut stroke = |line: usize, shift: f64, backing: bool| {
            let mut pen = along(origin, right(dir), shift);
            let [x, y] = pen.map(Num);
            if backing {
                let _ = write!(
                    drawing.body,
                    r#"<path stroke-linecap="butt" stroke="{}" stroke-width="{}" d="M{x} {y}"#,
                    colors[line],
                    Num(step * (n - 1.0))
                );
            } else {
                let _ = write!(
                    drawing.body,
                    r#"<path data-line="{}" stroke="{}" stroke-width="{}" d="M{x} {y}"#,
                    escape(&map.lines[line].id),
                    colors[line],
                    Num(step)
                );
            }
            let mut record = |point: Point, arc_radius: f64| {
                if !backing && point != pen {
                    let half = distance(pen, point) / 2.0;
                    let sag = arc_radius - (arc_radius * arc_radius - half * half).max(0.0).sqrt();
                    drawing.rails.push(Rail { a: pen, b: point, line, radius: step / 2.0 + sag });
                }
                pen = point;
            };
            for (i, bend) in bends.iter().enumerate() {
                // The station already has its arms. A straight continuation
                // needs no SVG vertex, except to record the closing segment.
                if bend.incoming == bend.outgoing && !(closed && i + 1 == bends.len()) {
                    continue;
                }
                bend.append(&mut drawing.body, shift, &mut record);
            }
            if closed {
                drawing.body.push_str(r#"Z"/>"#);
            } else {
                let finish = along(end.at, right(end.dir), -shift);
                record(finish, 0.0);
                let [x, y] = finish.map(Num);
                let _ = write!(drawing.body, r#"L{x} {y}"/>"#);
            }
        };
        // Cover the background under shared edges. Otherwise antialiasing
        // two exactly abutting strokes can leave a hairline at some zooms.
        if n > 1.0 {
            stroke(lines[0], 0.0, true);
        }
        for (i, &line) in lines.iter().enumerate() {
            stroke(line, offset(i, lines.len(), step), false);
        }
        if !closed {
            for arm in [start, end] {
                ends.entry(key(arm.at)).or_default().push(arm);
            }
        }
    }
    drawing.body.push_str("</g>");
    ends
}

// Degree is counted per line. A branch may have several ends, while a
// closed ring has no preferred place for a terminus sign.
fn terminal(arms: &[Arm], line: usize) -> bool {
    arms.iter().filter(|arm| arm.lines.contains(&line)).take(2).count() == 1
}

fn station(drawing: &mut Drawing, station: &MapStation, at: Point, arms: &[Arm], width: f64) -> Point {
    let stops = |line: &usize| station.lines.contains(line);
    let end = station.lines.iter().any(|&line| terminal(arms, line));
    let transfer = station.lines.len() > 1;
    let class = if end {
        "terminal"
    } else if transfer {
        "transfer"
    } else {
        "stop"
    };
    let _ = write!(drawing.body, r#"<g class="{class}" data-station="{}">"#, escape(&station.id));
    // Use the widest set of stopping lanes as the platform axis. A passing
    // lane in the middle splits the platform into separate white islands.
    let main = arms.iter().max_by_key(|a| (a.lines.iter().filter(|l| stops(l)).count(), a.lines.len()));
    let mut anchor = None;
    let mut mark = |center: Point, axis: Point, span: f64, space: f64| {
        let radius = (width
            * if end {
                0.91
            } else if transfer {
                0.78
            } else {
                0.65
            })
        .min(space);
        let (center, radius) = drawing.platform(station, center, axis, span, radius);
        // A walk must end on a painted island, even when the centre of
        // the bundle is a passing lane or the platform has moved.
        if anchor.is_none_or(|p| distance(center, at) < distance(p, at)) {
            anchor = Some(center);
        }
        let border = radius * 0.34;
        let r = radius - border / 2.0;
        let [x, y] = center.map(Num);
        if transfer {
            let angle = Num(axis[1].atan2(axis[0]).to_degrees());
            let half = span / 2.0 + r;
            let _ = write!(
                drawing.body,
                r#"<rect transform="translate({x} {y}) rotate({angle})" x="{}" y="{}" width="{}" height="{}" rx="{}" stroke-width="{}"/>"#,
                Num(-half),
                Num(-r),
                Num(2.0 * half),
                Num(2.0 * r),
                Num(r),
                Num(border)
            );
        } else {
            let _ = write!(drawing.body, r#"<circle cx="{x}" cy="{y}" r="{}" stroke-width="{}"/>"#, Num(r), Num(border));
        }
        drawing.occupied.push(Rect::between(along(center, axis, -span / 2.0), along(center, axis, span / 2.0)).grow(radius));
    };
    if let Some(arm) = main.filter(|a| a.lines.iter().any(stops)) {
        let axis = right(arm.dir);
        let space = if arm.lines.iter().all(stops) { width } else { arm.width * 0.48 };
        let mut i = 0;
        while i < arm.lines.len() {
            if !stops(&arm.lines[i]) {
                i += 1;
                continue;
            }
            let start = i;
            while i < arm.lines.len() && stops(&arm.lines[i]) {
                i += 1;
            }
            let span = (i - start - 1) as f64 * arm.width;
            let center = along(arm.lane(start), axis, span / 2.0);
            mark(center, axis, if transfer && arm.lines.len() == 1 { width * 0.95 } else { span }, space);
        }
    } else {
        mark(at, [1.0, 0.0], if transfer { width } else { 0.0 }, width);
    }
    drawing.body.push_str("</g>");
    anchor.unwrap_or(at)
}

fn walks(drawing: &mut Drawing, links: &[[usize; 2]], anchors: &[Point], width: f64, ink: Color, bg: Color) -> String {
    let mut path = String::new();
    let outer = 0.6 * width;
    for &[from, to] in links {
        let (Some(&a), Some(&b)) = (anchors.get(from), anchors.get(to)) else { continue };
        if a == b {
            continue;
        }
        let [x, y] = a.map(Num);
        let [u, v] = b.map(Num);
        let _ = write!(path, "M{x} {y}L{u} {v}");
        // Reserve the actual stroke for badges and the legend, including on diagonals.
        drawing.rails.push(Rail { a, b, radius: outer / 2.0, line: usize::MAX });
    }
    if path.is_empty() {
        return path;
    }
    format!(
        r#"<g id="walks" fill="none"><path stroke="{ink}" stroke-width="{}" d="{path}"/><path stroke="{bg}" stroke-width="{}" d="{path}"/></g>"#,
        Num(outer),
        Num(0.32 * width)
    )
}

// Leave room for fallback fonts without depending on local font metrics.
fn text_width(text: &str, size: f64) -> f64 {
    text.chars()
        .map(|c| match c {
            'i' | 'l' | 'I' | ' ' | '.' | ',' => 0.42,
            'W' | 'M' | '@' => 1.05,
            _ if c.is_ascii() => 0.72,
            _ => 1.1,
        })
        .sum::<f64>()
        * size
}

fn label(drawing: &mut Drawing, label: &Label, scale: f64, size: f64) {
    let at = pixels(label.at, scale);
    let [x, y] = at.map(Num);
    let angle = if label.angle.is_finite() { label.angle % 360.0 } else { 0.0 };
    let (sin, cos) = angle.to_radians().sin_cos();
    let (anchor, factor) = match label.anchor {
        Anchor::Start => ("start", 0.0),
        Anchor::Middle => ("middle", 0.5),
        Anchor::End => ("end", 1.0),
    };
    let _ = write!(drawing.body, r#"<text x="{x}" y="{y}" text-anchor="{anchor}""#);
    if angle != 0.0 {
        let _ = write!(drawing.body, r#" transform="rotate({} {x} {y})""#, Num(angle));
    }
    drawing.body.push('>');
    for (i, row) in label.text.iter().enumerate() {
        let dy = i as f64 * size * 1.2;
        if label.text.len() == 1 {
            drawing.body.push_str(&escape(row));
        } else {
            let _ = write!(drawing.body, r#"<tspan x="{x}" y="{}">{}</tspan>"#, Num(at[1] + dy), escape(row));
        }
        let w = text_width(row, size);
        let center = along(along(at, [cos, sin], w * (0.5 - factor)), [-sin, cos], dy - size * 0.35);
        let (s, c) = (sin.abs(), cos.abs());
        let half = [w * 0.5 + size * 0.18, size * 0.88];
        let extent = [dot(half, [c, s]), dot(half, [s, c])];
        let bounds = Rect::centered(center, extent.map(|v| 2.0 * v));
        drawing.names.push(NameBox { bounds, axis: [cos, sin], half });
    }
    drawing.body.push_str("</text>");
}

fn short(line: &MapLine) -> &str {
    if line.short.is_empty() {
        &line.id
    } else {
        &line.short
    }
}

fn badge_size(line: &MapLine, size: f64) -> Point {
    [(text_width(short(line), size) + size * 0.85).max(size * 1.75), size * 1.55]
}

fn badge(out: &mut String, line: &MapLine, color: Color, [x, y]: Point, size: f64) {
    let [w, h] = badge_size(line, size);
    let _ = write!(
        out,
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{color}"/><text x="{}" y="{}" text-anchor="middle" font-weight="700" font-size="{}" fill="{}">{}</text>"#,
        Num(x - w / 2.0),
        Num(y - h / 2.0),
        Num(w),
        Num(h),
        Num(size * 0.36),
        Num(x),
        Num(y + size * 0.35),
        Num(size),
        color.lettering(),
        escape(short(line))
    );
}

fn sign_position(drawing: &Drawing, at: Point, dir: Point, dimensions: Point, gap: f64) -> Option<(Point, f64)> {
    let side = right(dir);
    for factor in [1.0, 0.82] {
        let dims = dimensions.map(|v| v * factor);
        let padding = dims[1] * 0.075;
        // Keep the badge close. A side position may also slide along the
        // track to clear a label or a second badge on the same platform.
        let left = side.map(|x| -x);
        let diagonal = |v| along(dir, v, 1.0).map(|x| x * std::f64::consts::FRAC_1_SQRT_2);
        for v in [dir, side, left, diagonal(side), diagonal(left)] {
            let tangent = right(v);
            let reach = 0.5 * (dims[0] / v[0].abs().max(1e-9)).min(dims[1] / v[1].abs().max(1e-9));
            let slide = dot(dims, tangent.map(f64::abs)) / 2.0 + 2.0 * padding;
            for extra in [0.0, dims[1] * 0.45] {
                let center = along(at, v, reach + gap + extra);
                for shift in [0.0, slide, -slide] {
                    let p = along(center, tangent, shift);
                    let rect = Rect::centered(p, dims);
                    let nearest = [at[0].clamp(rect.min[0], rect.max[0]), at[1].clamp(rect.min[1], rect.max[1])];
                    if distance(at, nearest) <= gap + dims[1] * 0.55 && drawing.clear(rect.grow(padding)) {
                        return Some((p, factor));
                    }
                }
            }
        }
    }
    None
}

fn signs(drawing: &mut Drawing, ends: &Junctions, map: &Map, colors: &[Color], size: f64, width: f64) {
    drawing.body.push_str(r#"<g id="termini">"#);
    for arms in ends.values() {
        for arm in arms {
            for (i, &index) in arm.lines.iter().enumerate() {
                if !terminal(arms, index) {
                    continue;
                }
                let line = &map.lines[index];
                let dir = arm.dir.map(|v| -v);
                let gap = width + size * 0.35;
                if let Some((p, factor)) = sign_position(drawing, arm.lane(i), dir, badge_size(line, size), gap) {
                    badge(&mut drawing.body, line, colors[index], p, size * factor);
                    drawing.occupied.push(Rect::centered(p, badge_size(line, size * factor)));
                }
            }
        }
    }
    drawing.body.push_str("</g>");
}

// Compare whole digit runs, even in names such as U10 and 3bis. Comparing
// significant digits by length avoids a fixed limit on line numbers.
fn natural_order(left: &str, right: &str) -> std::cmp::Ordering {
    fn number(digits: &[u8]) -> (&[u8], &[u8]) {
        let len = digits.iter().take_while(|b| b.is_ascii_digit()).count();
        let zeros = digits[..len].iter().take_while(|&&b| b == b'0').count();
        (&digits[zeros..len], &digits[len..])
    }
    let (mut a, mut b) = (left.as_bytes(), right.as_bytes());
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let (m, rest_a) = number(a);
            let (n, rest_b) = number(b);
            (a, b) = (rest_a, rest_b);
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
            (a, b) = (&a[1..], &b[1..]);
            order
        };
        if !order.is_eq() {
            return order;
        }
    }
    a.len().cmp(&b.len()).then_with(|| left.cmp(right))
}

fn description(line: &MapLine) -> &str {
    if line.name.trim() == short(line).trim() {
        ""
    } else {
        line.name.trim()
    }
}

fn legend_box(drawing: &Drawing, [w, h]: Point, gap: f64) -> Rect {
    let bounds = drawing.bounds();
    let [left, top] = bounds.min;
    let [right, bottom] = bounds.max;
    let corners = [
        ([right - w, top], [1.0, -1.0]),
        ([left, bottom - h], [-1.0, 1.0]),
        ([left, top], [-1.0, -1.0]),
        ([right - w, bottom - h], [1.0, 1.0]),
    ];
    // Prefer an empty corner. If all four are busy, slide out along either
    // edge and keep the smallest resulting canvas. The last step always
    // clears the entire map, including when the legend is larger than it.
    let mut best = Rect::between([right + gap, top], [right + gap + w, top + h]);
    let mut area = f64::INFINITY;
    for step in 0..=16 {
        for ([x, y], [dx, dy]) in corners {
            let t = step as f64 / 16.0;
            for [u, v] in [[x + t * dx * (w + gap), y], [x, y + t * dy * (h + gap)]] {
                let rect = Rect::between([u, v], [u + w, v + h]);
                let canvas = bounds.union(rect);
                let [cw, ch] = delta(canvas.max, canvas.min);
                if cw * ch < area && drawing.clear(rect.grow(gap)) {
                    if step == 0 {
                        return rect;
                    }
                    area = cw * ch;
                    best = rect;
                }
            }
        }
    }
    best
}

fn legend(drawing: &mut Drawing, map: &Map, colors: &[Color], size: f64) {
    if map.name.is_empty() && map.lines.is_empty() && map.attribution.is_empty() {
        return;
    }
    let title_size = 1.8 * size;
    let small = 0.86 * size;
    let mut order: Vec<_> = (0..map.lines.len()).collect();
    order.sort_by(|&i, &j| natural_order(short(&map.lines[i]), short(&map.lines[j])));
    let rows = if order.len() > 12 { order.len().div_ceil(2) } else { order.len() };
    let mut columns = Vec::new();
    let mut width = 0.0;
    for column in order.chunks(rows.max(1)) {
        let lines = column.iter().map(|&i| &map.lines[i]);
        let badges = lines.clone().map(|l| badge_size(l, size)[0]).fold(0.0, f64::max);
        let names = lines.map(|l| text_width(description(l), size)).fold(0.0, f64::max);
        if !columns.is_empty() {
            width += 1.5 * size;
        }
        columns.push((column, width, badges));
        width += badges + if names > 0.0 { 0.8 * size + names } else { 0.0 };
    }
    width = width.max(text_width(&map.name, title_size)).max(text_width(&map.attribution, small));
    let header = if map.name.is_empty() { 0.0 } else { title_size + size };
    let footer = if map.attribution.is_empty() { 0.0 } else { small * 1.4 + size * 0.65 };
    let height = header + 2.0 * size * rows as f64 + footer;
    let area = legend_box(drawing, [width, height], size);
    let [x, y] = area.min;
    drawing.body.push_str(r#"<g id="legend">"#);
    if !map.name.is_empty() {
        let _ = write!(
            drawing.body,
            r#"<text x="{}" y="{}" font-size="{}" font-weight="700">{}</text>"#,
            Num(x),
            Num(y + title_size),
            Num(title_size),
            escape(&map.name)
        );
    }
    for (column, offset, badges) in columns {
        let left = x + offset;
        for (row, &i) in column.iter().enumerate() {
            let center = y + header + (2.0 * row as f64 + 1.0) * size;
            let line = &map.lines[i];
            badge(&mut drawing.body, line, colors[i], [left + badges / 2.0, center], size);
            let name = description(line);
            if !name.is_empty() {
                let _ = write!(
                    drawing.body,
                    r#"<text x="{}" y="{}">{}</text>"#,
                    Num(left + badges + size * 0.8),
                    Num(center + 0.35 * size),
                    escape(name)
                );
            }
        }
    }
    if !map.attribution.is_empty() {
        let _ = write!(
            drawing.body,
            r#"<text x="{}" y="{}" font-size="{}">{}</text>"#,
            Num(x),
            Num(area.max[1] - small * 0.35),
            Num(small),
            escape(&map.attribution)
        );
    }
    drawing.body.push_str("</g>");
    drawing.occupied.push(area);
}

/// Render a self-contained SVG with editable text and no external resources.
pub fn render(map: &Map, theme: &Theme) -> String {
    let defaults = Theme::default();
    let scale = positive(theme.scale, defaults.scale);
    let width = (positive(theme.line_width, defaults.line_width) * scale).max(0.1);
    let size = (positive(theme.text_size, defaults.text_size) * scale).max(0.1);
    let bg = Color::parse(&theme.background).unwrap_or(Color([255; 3]));
    let ink = Color::parse(&theme.ink).unwrap_or(Color([28, 28, 30])).on(bg);
    let colors: Vec<_> = map.lines.iter().map(|line| Color::parse(&line.color).unwrap_or(ink).on(bg)).collect();
    let mut drawing = Drawing::default();
    let ends = tracks(&mut drawing, map, &colors, scale, width);
    drawing.body.push_str(r##"<g id="stations" fill="#fff" stroke="#192230">"##);
    let mut anchors = Vec::with_capacity(map.stations.len());
    for s in &map.stations {
        let at = pixels(s.at, scale);
        let arms = ends.get(&key(at)).map_or(&[][..], Vec::as_slice);
        anchors.push(station(&mut drawing, s, at, arms, width));
    }
    let walks = walks(&mut drawing, &map.links, &anchors, width, ink, bg);
    let _ = write!(
        drawing.body,
        r#"</g><g id="labels" xml:space="preserve" stroke="{bg}" stroke-width="{}" stroke-linejoin="round" paint-order="stroke fill">"#,
        Num(size * 0.25)
    );
    for l in &map.labels {
        label(&mut drawing, l, scale, size);
    }
    drawing.body.push_str("</g>");
    signs(&mut drawing, &ends, map, &colors, size, width);
    legend(&mut drawing, map, &colors, size);
    let Rect { min: [x, y], max: [x2, y2] } = drawing.bounds().grow(size.max(width) * 1.7);
    let (w, h) = (Num(x2 - x), Num(y2 - y));
    let [x, y] = [x, y].map(Num);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x} {y} {w} {h}" width="{w}" height="{h}" font-family="{}" font-size="{}" fill="{ink}"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{bg}"/>{walks}{}</svg>"#,
        escape(&theme.font),
        Num(size),
        drawing.body
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Keep the crate dependency-free beyond serde. Where libxml is installed,
    // also check the complete document with an independent XML parser.
    fn parse_xml(svg: &str) {
        use std::{
            io::Write as _,
            process::{Command, Stdio},
        };
        paired(svg);
        let mut parser = match Command::new("xmllint").args(["--nonet", "--noout", "-"]).stdin(Stdio::piped()).spawn() {
            Ok(parser) => parser,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => panic!("cannot run XML parser: {e}"),
        };
        parser.stdin.take().unwrap().write_all(svg.as_bytes()).unwrap();
        assert!(parser.wait().unwrap().success());
    }

    #[test]
    fn render_city_networks() {
        use crate::{graph, lay_out, quality, Error, Network, Options};
        for city in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
            let data = match std::fs::read(format!("../../examples/{city}.json")) {
                Ok(data) => data,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => panic!("{city}: {e}"),
            };
            let network: Network = serde_json::from_slice(&data).unwrap();
            let graph = graph::build(&network).unwrap();
            let options = Options::default();
            let map = match lay_out(&network, &options) {
                Ok(map) => map,
                Err(Error::NoLayout) => {
                    // Guangzhou can fail to route at the default spread. Exercise
                    // the same full network with a different grid embedding.
                    eprintln!("{city}: NoLayout at default spread, retrying with 0.5");
                    lay_out(&network, &Options { spread: 0.5, ..options }).unwrap()
                }
                Err(e) => panic!("{city}: {e}"),
            };
            let report = quality::measure_network(&network, &graph, &map);
            assert_eq!(report.missing_stations, 0, "{city}");
            assert_eq!(report.labelled, map.labels.len(), "{city}");
            let passing = check_through_lanes(&map);
            let light = render(&map, &Theme::light());
            assert!(light == render(&map, &Theme::light()), "{city} changed between draws");
            for svg in [&light, &render(&map, &Theme::dark())] {
                parse_xml(svg);
                let ids: Vec<_> = svg.split(r#" data-station=""#).skip(1).map(|s| s.split('"').next().unwrap()).collect();
                assert_eq!(ids, map.stations.iter().map(|s| escape(&s.id)).collect::<Vec<_>>(), "{city}");
                for line in &map.lines {
                    assert!(svg.contains(&format!(r#"data-line="{}""#, escape(&line.id))), "{city}");
                }
                let labels = svg.split_once(r#"id="labels""#).unwrap().1.split_once("</g>").unwrap().0;
                assert_eq!(labels.matches("<text ").count(), map.labels.len(), "{city}");
                let mut rows = labels;
                for row in map.labels.iter().flat_map(|l| &l.text) {
                    rows = rows.split_once(&format!(">{}<", escape(row))).unwrap().1;
                }
                let legend = svg.split_once(r#"id="legend""#).unwrap().1;
                assert!(legend.contains(&format!(">{}</text>", escape(&network.name))), "{city}");
                assert_eq!(legend.matches("<rect ").count(), map.lines.len(), "{city}");
                assert_eq!(svg.contains(r#"id="walks""#), !map.links.is_empty(), "{city}");
                for line in &map.lines {
                    assert!(legend.contains(&format!(">{}</text>", escape(&line.name))), "{city}");
                    assert!(legend.contains(&format!(">{}</text>", escape(short(line)))), "{city}");
                }
            }
            let tracks = light.split_once(r#"id="tracks""#).unwrap().1.split_once("</g>").unwrap().0;
            let stops = light.split_once(r#"id="termini""#).unwrap().1.split_once("</g>").unwrap().0;
            let arcs: usize = tracks
                .split("<path data-line=")
                .skip(1)
                .map(|path| path.split_once(r#" d=""#).unwrap().1.split('"').next().unwrap().matches('A').count())
                .sum();
            println!(
                "{city}: {} lines, {} arcs, {} signs, {passing} local stops, {} bytes, {}",
                map.lines.len(),
                arcs,
                stops.matches("<rect ").count(),
                light.len(),
                serde_json::to_string(&report).unwrap()
            );
        }
    }

    fn check_through_lanes(map: &Map) -> usize {
        let mut drawing = Drawing::default();
        let colors = vec![Color([0; 3]); map.lines.len()];
        let ends = tracks(&mut drawing, map, &colors, 40.0, 6.4);
        let mut local = 0;
        for station in &map.stations {
            let arms = &ends[&key(pixels(station.at, 40.0))];
            let mut passing = BTreeMap::<_, Vec<_>>::new();
            for arm in arms {
                for (i, &line) in arm.lines.iter().enumerate() {
                    if !station.lines.contains(&line) {
                        passing.entry(line).or_default().push(arm.lane(i));
                    }
                }
            }
            local += usize::from(!passing.is_empty());
            for (line, lanes) in passing {
                if let &[a, b] = lanes.as_slice() {
                    assert!(distance(a, b) < 0.01, "{} line {line} changes sides at {}", map.name, station.id);
                }
            }
        }
        local
    }

    #[test]
    fn legend_uses_natural_order_and_only_prints_distinct_names() {
        let mut map = Map { name: "City & Bay".into(), ..Map::default() };
        for name in ["U10", "10", "2", "U2", "11", "1", "U1", "3", "Bakerloo", "3bis", "Z", "A", "4"] {
            map.lines.push(MapLine { name: name.into(), short: name.into(), ..MapLine::default() });
        }
        let legend_text = |map: &Map| {
            let svg = render(map, &Theme::light());
            svg.split_once(r#"id="legend""#).unwrap().1.to_owned()
        };
        let two = legend_text(&map);
        let texts: Vec<_> =
            two.split("<text ").skip(1).map(|s| s.split_once('>').unwrap().1.split('<').next().unwrap()).collect();
        assert_eq!(texts, ["City &amp; Bay", "1", "2", "3", "3bis", "4", "10", "11", "A", "Bakerloo", "U1", "U2", "U10", "Z"]);
        let columns = |s: &str| {
            let mut x: Vec<_> = s.split("<text x=\"").skip(2).map(|s| s.split('"').next().unwrap()).collect();
            x.dedup();
            x.len()
        };
        assert_eq!(columns(&two), 2);
        map.lines.pop();
        assert_eq!(columns(&legend_text(&map)), 1);
        map.lines[0].name = "Airport".into();
        assert_eq!(legend_text(&map).matches(">Airport</text>").count(), 1);
        assert!(natural_order("U99", "U123456789012345678901").is_lt());
    }

    #[test]
    fn legend_uses_free_corners_before_extending_the_canvas() {
        let mut drawing = Drawing::default();
        drawing.rails.push(Rail { a: [0.0; 2], b: [500.0; 2], radius: 3.0, line: 0 });
        let bounds = drawing.bounds();
        let place = |d: &Drawing| legend_box(d, [100.0, 80.0], 10.0);
        let first = place(&drawing);
        assert_eq!([first.max[0], first.min[1]], [bounds.max[0], bounds.min[1]]);
        assert!(drawing.clear(first.grow(10.0)));
        drawing.occupied.push(first);
        let second = place(&drawing);
        assert_eq!([second.min[0], second.max[1]], [bounds.min[0], bounds.max[1]]);
        drawing.occupied.push(bounds);
        let outside = place(&drawing);
        assert!(drawing.clear(outside.grow(10.0)));
        // Adding the shorter dimension should cost less than a new column.
        assert_eq!(outside.max[0], bounds.max[0]);
        assert_eq!(outside.max[1], bounds.min[1] - 10.0);
    }

    #[test]
    fn view_box_has_equal_margins_around_the_painted_content() {
        let map = Map { stations: vec![MapStation { at: [2.0, 3.0], ..MapStation::default() }], ..Map::default() };
        let svg = render(&map, &Theme::default());
        let view = svg.split_once(r#"viewBox=""#).unwrap().1.split('"').next().unwrap();
        let values: Vec<f64> = view.split_whitespace().map(|n| n.parse().unwrap()).collect();
        let [x, y, w, h]: [f64; 4] = values.try_into().unwrap();
        let radius = 6.4 * 0.65;
        for gap in [80.0 - x, 120.0 - y, x + w - 80.0, y + h - 120.0] {
            assert!((gap - radius - 1.7 * 12.0).abs() < 0.01);
        }
    }

    #[test]
    fn walks_are_hollow_and_under_the_tracks_in_both_themes() {
        let mut map = example();
        map.links = vec![[0, 1], [0, 0], [1, usize::MAX]];
        for theme in [Theme::light(), Theme::dark()] {
            let svg = render(&map, &theme);
            let (under, over) = svg.split_once(r#"id="tracks""#).unwrap();
            assert!(over.contains(r#"id="stations""#));
            let walks = under.split_once(r#"id="walks""#).unwrap().1;
            assert_eq!(walks.matches(r#"d="M0 -3.2L153.6 160""#).count(), 2);
            assert!(walks.contains(&format!(r#"stroke="{}" stroke-width="3.84""#, theme.ink)));
            assert!(walks.contains(&format!(r#"stroke="{}" stroke-width="2.05""#, theme.background)));
        }
    }

    #[test]
    fn terminal_badges_stay_local_or_are_omitted() {
        let mut drawing = Drawing::default();
        let find = |d: &Drawing| sign_position(d, [0.0; 2], [1.0, 0.0], [20.0, 10.0], 5.0);
        assert_eq!(find(&drawing), Some(([15.0, 0.0], 1.0)));
        drawing.occupied.push(Rect::between([4.0, -20.0], [50.0, 20.0]));
        assert!(find(&drawing).unwrap().0[1].abs() >= 10.0);
        drawing.occupied = vec![Rect::between([-50.0, 5.0], [50.0, 50.0]), Rect::between([-50.0, -50.0], [50.0, -5.0])];
        assert_eq!(find(&drawing).unwrap().1, 0.82);
        drawing.occupied.push(Rect::between([-50.0; 2], [50.0; 2]));
        assert!(find(&drawing).is_none());
        let svg = render(&example(), &Theme::light());
        assert!(!svg.split_once(r#"id="tracks""#).unwrap().0.contains("<path"));
    }

    #[test]
    fn joining_preserves_lane_order_at_reversed_edges() {
        let mut map = example();
        let [a, b, c] = [[0.0, 0.0], [1.0, 0.0], [2.0, -1.0]];
        map.tracks = vec![Track { points: vec![a, b], lines: vec![2, 1] }, Track { points: vec![c, b], lines: vec![1, 2] }];
        let joined = courses(&map, 1.0);
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].points, [a, b, c]);
        assert_eq!(joined[0].lines, [2, 1]);
        map.tracks[1].lines.reverse();
        assert_eq!(courses(&map, 1.0).len(), 2);
    }

    #[test]
    fn rings_and_branches_have_different_signs() {
        let mut map = example();
        let [a, b, c, d] = [[0.0, 0.0], [2.0, 0.0], [1.0, 3.0], [1.0, 1.0]];
        let edge = |from, to| Track { points: vec![from, to], lines: vec![1] };
        map.tracks = vec![edge(a, b), edge(c, b), edge(c, a)];
        let ring = render(&map, &Theme::default());
        assert!(ring.contains(r#"Z"/>"#));
        assert!(ring.contains(r#"<g id="termini"></g>"#));
        assert_eq!(ring.split_once(r#"<g id="stations""#).unwrap().0.matches('A').count(), 3);
        map.tracks = vec![edge(a, d), edge(d, b), edge(c, d)];
        assert_eq!(render(&map, &Theme::default()).matches(">L1</text>").count(), 4);
    }

    #[test]
    fn platforms_leave_room_for_through_lines() {
        let mut map = example();
        map.stations = vec![MapStation { id: "centre".into(), at: [0.0, 0.0], lines: vec![0, 2] }];
        map.tracks = vec![Track { points: vec![[-4.0, 0.0], [4.0, 0.0]], lines: vec![0, 1, 2] }];
        let theme = Theme { scale: 10.0, line_width: 0.2, ..Theme::default() };
        let svg = render(&map, &theme);
        let stops = svg.split_once(r#"id="stations""#).unwrap().1.split_once(r#"id="labels""#).unwrap().0;
        assert_eq!(stops.matches("<rect ").count(), 2);
        assert!(stops.contains("translate(0 -2)"));
        assert!(stops.contains("translate(0 2)"));
        assert!(svg.contains(r#"d="M-40 0L40 0""#));

        // A different track can pass through the same location without
        // contributing any lanes to the station's bundle.
        let mut drawing = Drawing::default();
        drawing.rails.push(Rail { line: 1, a: [0.0, -10.0], b: [0.0, 10.0], radius: 1.0 });
        let ([x, y], radius) = drawing.platform(&map.stations[0], [0.0, 0.0], [0.0, 1.0], 2.0, 1.5);
        assert!(x.abs() > 1.0 + radius);
        assert_eq!(y, 0.0);
        assert_eq!(segment_distance([-3.0, 0.0], [3.0, 0.0], [0.0, -2.0], [0.0, 2.0]), 0.0);
    }

    #[test]
    fn express_lane_continues_across_reversed_edges_and_a_branch() {
        let mut map = example();
        let at = [0.0, 0.0];
        map.stations = vec![MapStation { at, lines: vec![0, 2], ..MapStation::default() }];
        map.tracks = vec![
            Track { points: vec![[-4.0, 0.0], at], lines: vec![0, 1] },
            Track { points: vec![[4.0, 0.0], at], lines: vec![0, 1] },
            Track { points: vec![[0.0, -4.0], at], lines: vec![2] },
        ];
        let svg = render(&map, &Theme { scale: 10.0, line_width: 0.2, ..Theme::default() });
        assert_eq!(check_through_lanes(&map), 1);
        assert_eq!(svg.matches(r#"data-line="1""#).count(), 1);
        assert!(svg.contains(r#"d="M-40 1L40 1""#));
        assert!(svg.contains("translate(0 -1)"));
    }

    #[test]
    fn transfer_spans_the_outer_lane_centres_normal_to_a_diagonal() {
        let mut map = example();
        map.stations = vec![MapStation { at: [0.0; 2], lines: vec![0, 1, 2], ..MapStation::default() }];
        map.tracks = vec![Track { points: vec![[-4.0; 2], [4.0; 2]], lines: vec![0, 1, 2] }];
        let svg = render(&map, &Theme { scale: 10.0, line_width: 0.2, ..Theme::default() });
        let station = svg.split_once(r#"id="stations""#).unwrap().1.split_once("</g>").unwrap().0;
        assert!(station.contains("translate(0 0) rotate(-45)"));
        // Width minus height is the distance between the two rounded ends.
        assert!(station.contains(r#"width="6.59" height="2.59""#));
    }

    #[test]
    fn tilted_names_leave_their_empty_corners_free() {
        let mut drawing = Drawing::default();
        let name = Label { angle: 45.0, text: vec!["Long station name".into()], ..Label::default() };
        label(&mut drawing, &name, 1.0, 12.0);
        let corner = Rect::centered([10.0, 75.0], [20.0, 14.0]);
        assert!(drawing.bounds().overlaps(corner));
        assert!(drawing.clear(corner));
        assert!(!drawing.clear(Rect::centered([40.0, 40.0], [20.0, 14.0])));
    }

    #[test]
    fn signs_keep_clear_of_tracks_and_names() {
        let mut drawing = Drawing::default();
        drawing.rails.push(Rail { line: 0, a: [0.0, 0.0], b: [80.0, 90.0], radius: 3.0 });
        drawing.occupied.push(Rect::between([-90.0, -30.0], [-10.0, 10.0]));
        let dims = [28.0, 16.0];
        let (p, scale) = sign_position(&drawing, [0.0, 0.0], [-1.0, 0.0], dims, 10.0).unwrap();
        let rect = Rect::centered(p, dims.map(|v| v * scale));
        assert!(!drawing.rails[0].hits(rect) && !rect.overlaps(drawing.occupied[0]));
    }

    #[test]
    fn compact_numbers() {
        for (v, expected) in [(3.0, "3"), (-0.001, "0"), (2.1, "2.1"), (-90.125, "-90.13"), (2.999, "3")] {
            assert_eq!(Num(v).to_string(), expected);
        }
    }

    #[test]
    fn short_straights_are_shared_without_backtracking() {
        let points = [[0.0, 0.0], [12.0, 0.0], [12.0, 3.5], [26.0, 3.5]];
        let turns = bends_for(&points, false, 2.0, 2.0, &Junctions::new());
        assert!(turns[0].leave[1] <= turns[1].enter[1]);
        assert!((turns[0].radius - 1.75).abs() < 1e-10);
        let single = bends_for(&points[..3], false, 2.0, 2.0, &Junctions::new());
        assert!((single[0].radius - 3.5).abs() < 1e-10);
    }

    fn example() -> Map {
        Map {
            name: "River & Bay".into(),
            attribution: "<Source>".into(),
            lines: (0..3)
                .map(|i| MapLine {
                    id: i.to_string(),
                    short: format!("L{i}"),
                    name: format!("Line {i}"),
                    color: ["#003366", "#ffcc00", "#348243"][i].into(),
                    ..MapLine::default()
                })
                .collect(),
            tracks: vec![Track { points: vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0]], lines: vec![2, 0, 1] }],
            stations: vec![
                MapStation { id: "a".into(), at: [0.0, 0.0], lines: vec![2, 0] },
                MapStation { id: "b".into(), at: [4.0, 4.0], lines: vec![1] },
            ],
            labels: vec![
                Label {
                    station: "a".into(),
                    at: [1.0, -1.0],
                    text: vec!["A & B".into(), "C < D".into()],
                    angle: -42.25,
                    anchor: Anchor::End,
                },
                Label {
                    station: "b".into(),
                    at: [5.0, 4.0],
                    text: vec!["Last".into()],
                    anchor: Anchor::Middle,
                    ..Label::default()
                },
            ],
            ..Map::default()
        }
    }

    fn paired(svg: &str) {
        let mut stack = Vec::new();
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
        for entity in svg.split('&').skip(1) {
            assert!(["amp;", "lt;", "gt;", "quot;", "apos;"].iter().any(|e| entity.starts_with(e)));
        }
        for chunk in svg.split('<').skip(1) {
            let (tag, _) = chunk.split_once('>').expect("unclosed tag");
            assert_eq!(tag.matches('"').count() % 2, 0);
            if let Some(end) = tag.strip_prefix('/') {
                assert_eq!(stack.pop(), Some(end));
            } else if !tag.ends_with('/') {
                stack.push(tag.split_ascii_whitespace().next().unwrap());
            }
        }
        assert!(stack.is_empty());
    }

    #[test]
    fn layers_and_text() {
        let map = example();
        let svg = render(&map, &Theme::default());
        paired(&svg);
        assert_eq!(svg.matches("<g class=").count(), map.stations.len());
        for line in &map.lines {
            assert!(svg.contains(&format!(r#"stroke="{}""#, line.color)));
            assert_eq!(svg.matches(&format!(">{}</text>", line.short)).count(), 3);
            assert!(svg.contains(&line.name));
        }
        for s in [
            "River &amp; Bay",
            "&lt;Source&gt;",
            "A &amp; B",
            "C &lt; D",
            "Last",
            r#"text-anchor="end" transform="rotate(-42.25 40 -40)""#,
            r#"<tspan x="40" y="-25.6">"#,
            r#"text-anchor="middle""#,
            r#"paint-order="stroke fill""#,
        ] {
            assert!(svg.contains(s), "{s}");
        }
        assert_eq!(render(&map, &Theme::light()), svg);
    }

    #[test]
    fn lanes_follow_the_track_and_share_a_center() {
        let svg = render(&example(), &Theme { scale: 10.0, line_width: 0.2, ..Theme::default() });
        // East then south. All three arcs have centre (34.5, 5.5).
        for (color, path) in [
            ("#348243", "M0 -2L34.5 -2A7.5 7.5 0 0 1 42 5.5L42 40"),
            ("#003366", "M0 0L34.5 0A5.5 5.5 0 0 1 40 5.5L40 40"),
            ("#ffcc00", "M0 2L34.5 2A3.5 3.5 0 0 1 38 5.5L38 40"),
        ] {
            assert!(svg.contains(&format!(r#"stroke="{color}" stroke-width="2" d="{path}""#)), "{path}");
        }
        // The passing lane at y=2 is outside the capsule. The last stop
        // serves only the rightmost lane of the southbound track.
        assert!(svg.contains("translate(0 -1) rotate(90)"));
        assert!(svg.contains(r#"<circle cx="38" cy="40""#));
    }

    #[test]
    fn arbitrary_bends_are_concentric_in_both_directions() {
        for end in [[13.0, -9.0], [13.0, 9.0], [-7.0, 14.0], [-7.0, -14.0]] {
            let b = Bend::new([-20.0, 0.0], [0.0, 0.0], end, 5.0);
            let center = along(b.enter, right(b.incoming), b.side * b.radius);
            for shift in [-2.0, 0.0, 2.0] {
                let r = b.radius - b.side * shift;
                let entry = along(b.enter, right(b.incoming), shift);
                let exit = along(b.leave, right(b.outgoing), shift);
                assert!((distance(entry, center) - r).abs() < 1e-10);
                assert!((distance(exit, center) - r).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn colors_and_defaults() {
        let t: Theme = serde_json::from_str(r#"{"scale":50}"#).unwrap();
        assert_eq!(t.scale, 50.0);
        assert_eq!(t.line_width, Theme::light().line_width);
        assert_eq!(Color([0; 3]).lettering(), "#fff");
        assert_eq!(Color([255; 3]).lettering(), "#000");
        for color in ["#A862A4", "#319F49", "#EF7C00", "#7DAD4C"] {
            assert_eq!(Color::parse(color).unwrap().lettering(), "#fff", "{color}");
        }
        for color in ["#F0D722", "#87E0AA", "#82C8E6", "#F589A6"] {
            assert_eq!(Color::parse(color).unwrap().lettering(), "#000", "{color}");
        }
        let bg = Color::parse(&Theme::dark().background).unwrap();
        let blue = Color::parse("#036").unwrap();
        assert!((blue.on(bg).light() + 0.05) / (bg.light() + 0.05) >= 3.0);
        assert_eq!(blue.on(Color([255; 3])).0, blue.0);
        paired(&render(&example(), &Theme::dark()));
    }

    #[test]
    fn malformed_input_is_inert() {
        let mut map = example();
        map.tracks[0].lines.push(usize::MAX);
        map.tracks[0].points.extend([[4.0, 4.0], [0.0, f64::NAN], [f64::MAX, 0.0]]);
        map.tracks.push(Track::default());
        map.tracks.push(Track { points: vec![[1.0, 0.0]; 3], lines: vec![0] });
        map.stations[0].id = "<stop>&'\"".into();
        map.labels[0].angle = f64::NEG_INFINITY;
        map.lines[0].color = "url(bad)".into();
        map.name = "\0\u{ffff}<script>&\"'".into();
        let theme = Theme { scale: f64::INFINITY, font: "a\" onload=\"bad".into(), ..Theme::default() };
        for m in [&map, &Map::default()] {
            let svg = render(m, &theme);
            paired(&svg);
            for bad in ["\0", "<script>", "url(", "NaN", "inf", r#" onload=""#] {
                assert!(!svg.contains(bad));
            }
        }
    }
}
