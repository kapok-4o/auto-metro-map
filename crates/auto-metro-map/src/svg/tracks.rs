use super::wayfinding::Trace;
use super::{
    along, delta, direction, distance, dot, escape, pixels, point_distance, right, Color, Drawing, LinePaint, Map, Num, Point,
    Rail, Track,
};
use std::{collections::BTreeMap, fmt::Write};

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

    fn lane_pitch(&self, count: usize, width: f64) -> f64 {
        if count < 2 || self.side == 0.0 {
            return width;
        }
        (2.0 * self.radius / count as f64).clamp(0.001_f64.min(width), width)
    }

    fn append(&self, out: &mut impl Write, shift: f64, record: &mut impl FnMut(Point, f64)) {
        let b = along(self.leave, right(self.outgoing), shift);
        let [x, y] = b.map(Num);
        let r = self.radius - self.side * shift;
        if r >= 0.005 {
            let (p, u) = self.middle();
            record(along(p, right(u), shift), r);
            record(b, r);
            let r = Num(r);
            let _ = write!(out, "A{r} {r} 0 0 {} {x} {y}", u8::from(self.side > 0.0));
        } else if self.enter != self.leave {
            let _ = write!(out, "L{x} {y}");
            record(b, 0.0);
        }
    }
}

// Bring a lane back to its usual pitch between tight turns. Each taper takes
// only the length of the change in offset, so straight track keeps its pitch.
fn straight(
    out: &mut impl Write,
    a: (Point, f64),
    b: (Point, f64),
    axis: Point,
    shift: f64,
    record: &mut impl FnMut(Point, f64),
) {
    let normal = right(axis);
    let entry = (shift - a.1).abs();
    let exit = (shift - b.1).abs();
    let mut line = |point: Point| {
        let [x, y] = point.map(Num);
        let _ = write!(out, "L{x} {y}");
        record(point, 0.0);
    };
    if entry + exit > 0.0 && dot(delta(b.0, a.0), axis) > entry + exit + super::MIN_SEGMENT_PX {
        if entry > 0.0 {
            line(along(along(a.0, axis, entry), normal, shift));
        }
        if exit > 0.0 {
            line(along(along(b.0, axis, -exit), normal, shift));
        }
    }
    line(along(b.0, normal, b.1));
}

fn offset(index: usize, count: usize, width: f64) -> f64 {
    (index as f64 - (count as f64 - 1.0) / 2.0) * width
}

// Lines and direction are always viewed from the junction looking outwards.
pub(super) struct Arm {
    pub(super) at: Point,
    // The paint tangent locates the lanes. The straight heading orients a marker at a bend.
    pub(super) dir: Point,
    pub(super) heading: Point,
    pub(super) lines: Vec<usize>,
    pub(super) width: f64,
}

impl Arm {
    pub(super) fn lane(&self, index: usize) -> Point {
        along(self.at, right(self.dir), offset(index, self.lines.len(), self.width))
    }
}

pub(super) type Junctions = BTreeMap<[u64; 2], Vec<Arm>>;

pub(super) fn key(at: Point) -> [u64; 2] {
    at.map(|v| if v == 0.0 { 0 } else { v.to_bits() })
}

// Join compatible tracks before rounding. The two ends with the same
// orientation must have reversed lane lists when traversed consecutively.
pub(super) fn courses(map: &Map, scale: f64) -> Vec<Track> {
    let mut endpoints = BTreeMap::<_, Vec<_>>::new();
    let mut edges = Vec::new();
    for track in &map.tracks {
        let mut points: Vec<_> = track.points.iter().map(|p| pixels(*p, scale)).collect();
        points.dedup_by(|a, b| distance(*a, *b) < super::MIN_SEGMENT_PX);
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
        // A non-stop crossing splits graph edges, but the upper service
        // must run through in a single stroke, casing included.
        if let Some(served) = stops
            .get(point)
            .map(|v| v.as_slice())
            .or_else(|| (map.style == crate::Style::Transit && incident.len() > 2).then_some(&[][..]))
        {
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
    rounded(points, closed, n, width, ends, width * (1.25 + n / 2.))
}

fn rounded<T>(points: &[Point], closed: bool, n: f64, width: f64, ends: &BTreeMap<[u64; 2], T>, radius: f64) -> Vec<Bend> {
    let last = points.len() - 1;
    let mut bends = Vec::new();
    for i in 1..=if closed { last } else { last - 1 } {
        let (a, p, b) = (points[i - 1], points[i], points[if i == last { 1 } else { i + 1 }]);
        let mut bend = Bend::new(a, p, b, radius);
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

pub(super) mod strands;

enum Layer {
    Backing(f64),
    Edge(Color),
    Route,
}

pub(super) fn tracks(drawing: &mut Drawing, map: &Map, colors: &[LinePaint], scale: f64, width: f64) -> Junctions {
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
        let arm = |at, dir, heading, reverse, pitch| Arm {
            at,
            dir,
            heading,
            lines: if reverse { lines.iter().rev().copied().collect() } else { lines.clone() },
            width: pitch,
        };
        for (p, bend) in points[1..].iter().zip(&bends) {
            if let Some(arms) = ends.get_mut(&key(*p)) {
                let (at, dir) = bend.middle();
                let pitch = bend.lane_pitch(lines.len(), width);
                arms.push(arm(at, dir, bend.outgoing, false, pitch));
                arms.push(arm(at, dir.map(|v| -v), bend.incoming.map(|v| -v), true, pitch));
            }
        }
        let first_dir = direction(points[0], points[1]);
        let last_dir = direction(points[last], points[last - 1]);
        let start = arm(points[0], first_dir, first_dir, false, width);
        let end = arm(points[last], last_dir, last_dir, true, width);
        let (origin, dir, start_pitch) = if closed {
            let b = &bends[bends.len() - 1];
            (b.leave, b.outgoing, b.lane_pitch(lines.len(), width))
        } else {
            (start.at, start.dir, width)
        };
        let paper = drawing.paper_color;
        let mut stroke = |line: usize, lane: f64, layer: Layer| {
            let shift = lane * width;
            let mut previous = (origin, lane * start_pitch);
            let mut pen = along(origin, right(dir), previous.1);
            let [x, y] = pen.map(Num);
            let paint = &colors[line];
            let _ = match layer {
                Layer::Backing(pen) => {
                    let _ = drawing.body.write_str(r#"<path stroke-linecap="butt" stroke=""#);
                    if let Some(bg) = paper {
                        let _ = write!(drawing.body, "{bg}");
                    } else if lines.iter().any(|&i| colors[i].construction) {
                        // A centreline dash cannot follow offset lanes around
                        // a bend. Keep the path but omit the coloured backing.
                        drawing.body.push_str("none");
                    } else {
                        drawing.body.push_str(&paint.color);
                    }
                    write!(drawing.body, r#"" stroke-width="{}""#, Num(pen))
                }
                Layer::Edge(edge) => write!(drawing.body, r#"<path stroke="{edge}" stroke-width="{}""#, Num(width)),
                Layer::Route => write!(
                    drawing.body,
                    r#"<path data-line="{}" stroke="{}" stroke-width="{}""#,
                    escape(&map.lines[line].id),
                    paint.color,
                    Num(if paint.edge.is_some() { width * 0.875 } else { width })
                ),
            };
            if !matches!(layer, Layer::Backing(_)) {
                paint.dashes(&mut drawing.body, width);
            }
            let _ = write!(drawing.body, r#" d="M{x} {y}"#);
            let mut trace = (matches!(layer, Layer::Route) && drawing.body.is_enabled()).then(|| Trace::new(&points, pen));
            let mut record = |point: Point, arc_radius: f64| {
                if let Some(t) = &mut trace {
                    t.record(point, arc_radius)
                }
                if matches!(layer, Layer::Route) && point != pen {
                    let half = distance(pen, point) / 2.0;
                    let sag = arc_radius - (arc_radius * arc_radius - half * half).max(0.0).sqrt();
                    drawing.rails.push(Rail { a: pen, b: point, line, radius: width / 2.0 + sag });
                }
                pen = point;
            };
            for (i, bend) in bends.iter().enumerate() {
                // The station already has its arms. A straight continuation
                // needs no SVG vertex, except to record the closing segment.
                if bend.incoming == bend.outgoing && !(closed && i + 1 == bends.len()) {
                    continue;
                }
                let local = lane * bend.lane_pitch(lines.len(), width);
                straight(&mut drawing.body, previous, (bend.enter, local), bend.incoming, shift, &mut record);
                bend.append(&mut drawing.body, local, &mut record);
                previous = (bend.leave, local);
            }
            if closed {
                drawing.body.push_str(r#"Z"/>"#);
            } else {
                straight(&mut drawing.body, previous, (end.at, shift), end.dir.map(|v| -v), shift, &mut record);
                drawing.body.push_str(r#""/>"#);
            }
            if let Some(t) = trace {
                t.finish(&mut drawing.routes, &[line]);
            }
        };
        // Hide antialiasing seams. At a tight turn, back the individual
        // lanes or seams so the backing follows their closer spacing.
        let tight = bends.iter().any(|bend| bend.lane_pitch(lines.len(), width) < width);
        if tight {
            if paper.is_some() {
                for i in 0..lines.len() {
                    stroke(lines[0], offset(i, lines.len(), 1.0), Layer::Backing(1.48 * width));
                }
            } else {
                for i in 0..lines.len() - 1 {
                    stroke(lines[0], offset(i, lines.len(), 1.0) + 0.5, Layer::Backing(0.7 * width));
                }
            }
        } else if n > 1.0 || paper.is_some() {
            stroke(lines[0], 0.0, Layer::Backing(width * if paper.is_some() { n + 0.48 } else { n - 0.5 }));
        }
        for (i, &line) in lines.iter().enumerate() {
            let lane = offset(i, lines.len(), 1.0);
            // Inset both edges by 1/16 of the lane. The original outer
            // envelope still determines label clearance and lane spacing.
            if let Some(edge) = colors[line].edge {
                stroke(line, lane, Layer::Edge(edge));
            }
            stroke(line, lane, Layer::Route);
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

// Input reaches are already projected and clipped by the water layout.
// Use the rail fillet calculation without introducing offsets or station cuts.
pub(crate) fn river(out: &mut String, line: &[Point], scale: f64, radius: f64) {
    let mut points: Vec<_> = line.iter().map(|&p| pixels(p, scale)).collect();
    points.dedup_by(|a, b| distance(*a, *b) < super::MIN_SEGMENT_PX);
    if points.len() < 2 {
        return;
    }
    let [x, y] = points[0].map(Num);
    let _ = write!(out, "M{x} {y}");
    for bend in rounded(&points, false, 1., radius, &Junctions::new(), radius) {
        let [x, y] = bend.enter.map(Num);
        let _ = write!(out, "L{x} {y}");
        bend.append(out, 0., &mut |_, _| {});
    }
    let [x, y] = points.last().unwrap().map(Num);
    let _ = write!(out, "L{x} {y}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_straights_are_shared_without_backtracking() {
        let points = [[0.0, 0.0], [12.0, 0.0], [12.0, 3.5], [26.0, 3.5]];
        let turns = bends_for(&points, false, 2.0, 2.0, &Junctions::new());
        assert!(turns[0].leave[1] <= turns[1].enter[1]);
        assert!((turns[0].radius - 1.75).abs() < 1e-10);
        let single = bends_for(&points[..3], false, 2.0, 2.0, &Junctions::new());
        assert!((single[0].radius - 3.5).abs() < 1e-10);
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
}
