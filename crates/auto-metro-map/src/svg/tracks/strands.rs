//! A strand occupies one slot in a course but retains every service ID.
//! Joints are indexed by the original vertex and service, never by proximity.
use super::*;
use crate::svg::{schematic::Marker, Ink};

pub(in crate::svg) fn groups<'a>(lines: &'a [usize], colors: &[LinePaint]) -> Vec<&'a [usize]> {
    lines
        .chunk_by(|&a, &b| {
            colors[a].construction == colors[b].construction
                && Color::parse(&colors[a].color).map(|c| c.0) == Color::parse(&colors[b].color).map(|c| c.0)
        })
        .collect()
}

#[derive(Default)]
struct Joint {
    points: Vec<Point>,
    pull: Option<Point>,
}

fn mean(points: &[Point]) -> Point {
    points.iter().fold([0.; 2], |a, &b| along(a, b, 1.)).map(|x| x / points.len() as f64)
}

struct Course<'a> {
    points: &'a [Point],
    lanes: Vec<&'a [usize]>,
    closed: bool,
}

impl Course<'_> {
    fn tip(&self, end: usize) -> (Point, Point) {
        let last = self.points.len() - 1;
        let [i, j] = if end == 0 { [0, 1] } else { [last, last - 1] };
        (self.points[i], direction(self.points[i], self.points[j]))
    }

    fn path(&self, turns: &[Bend], lane: f64, pitch: f64, pulls: [Option<Point>; 2]) -> (String, Trace) {
        let n = self.lanes.len();
        let shift = lane * pitch;
        let mut out = String::new();
        let (a, dir) = self.tip(0);
        let (b, reverse) = self.tip(1);
        let (origin, axis, initial) = if self.closed {
            let bend = turns.last().unwrap();
            (bend.leave, bend.outgoing, lane * bend.lane_pitch(n, pitch))
        } else {
            (a, dir, shift)
        };
        let start = along(origin, right(axis), initial);
        let finish = along(b, right(reverse), -shift);
        let [x, y] = pulls[0].unwrap_or(start).map(Num);
        let _ = write!(out, "M{x} {y}");
        let mut previous = (origin, initial);
        let mut trace = Trace::new(self.points, pulls[0].unwrap_or(start));
        // Do not consume the straight twice on a short, two-ended taper.
        let active = |bend: &&Bend| bend.incoming != bend.outgoing;
        let retreat = |target, tip, run: f64| (3. * distance(target, tip)).max(2.2 * pitch / 1.25).min(0.85 * run.max(0.));
        if let Some(target) = pulls[0] {
            let next = turns.iter().find(active).map_or(b, |t| t.enter);
            let back = retreat(target, start, distance(a, next));
            let end = along(start, dir, back);
            trace.record(end, 0.);
            let [x, y] = end.map(Num);
            let _ = write!(out, "L{x} {y}");
            previous.0 = along(a, dir, back);
        }
        for (i, turn) in turns.iter().enumerate() {
            if turn.incoming == turn.outgoing && !(self.closed && i + 1 == turns.len()) {
                continue;
            }
            let local = lane * turn.lane_pitch(n, pitch);
            straight(&mut out, previous, (turn.enter, local), turn.incoming, shift, &mut |p, r| trace.record(p, r));
            turn.append(&mut out, local, &mut |p, r| trace.record(p, r));
            previous = (turn.leave, local);
        }
        if self.closed {
            out.push('Z');
        } else {
            let back = pulls[1].map_or(0., |target| retreat(target, finish, distance(previous.0, b)));
            straight(&mut out, previous, (along(b, reverse, back), shift), reverse.map(|v| -v), shift, &mut |p, r| {
                trace.record(p, r)
            });
            if let Some(end) = pulls[1] {
                trace.record(end, 0.);
                let [x, y] = end.map(Num);
                let _ = write!(out, "L{x} {y}");
            }
        }
        (out, trace)
    }
}

pub(in crate::svg) fn paint(
    drawing: &mut Drawing,
    map: &Map,
    colors: &[LinePaint],
    ink: Ink,
    markers: &mut [Marker],
    route_walks: bool,
) {
    let out = &mut drawing.body;
    let Ink { scale, width: pitch, .. } = ink;
    let u = pitch / 1.25;
    let runs = courses(map, scale);
    let mut joints = BTreeMap::<_, Joint>::new();
    let mut bundles = Vec::new();
    let mut merged = 0;
    for Track { points, lines } in &runs {
        let lanes = groups(lines, colors);
        merged += usize::from(lanes.len() < lines.len());
        let course = Course { points, lanes, closed: points.len() > 3 && points.first() == points.last() };
        if !course.closed {
            for end in 0..2 {
                let (at, dir) = course.tip(end);
                for (j, &lines) in course.lanes.iter().enumerate() {
                    let side = if end == 0 { pitch } else { -pitch };
                    let tip = along(at, right(dir), offset(j, course.lanes.len(), side));
                    for &line in lines {
                        joints.entry((key(at), line)).or_default().points.push(tip);
                    }
                }
            }
        }
        bundles.push(course);
    }
    let mut seams = String::new();
    let mut seen = std::collections::BTreeSet::new();
    for (&(_, line), joint) in &mut joints {
        let first = joint.points[0];
        if joint.points.iter().all(|&p| distance(p, first) < 0.02 * pitch) {
            continue;
        }
        let target = mean(&joint.points);
        if markers.iter().any(|m| m.covers(target, u)) {
            if !out.is_enabled() {
                continue;
            }
            for &other in &joint.points[1..] {
                let paint = &colors[line];
                if first != other && seen.insert((&paint.color, key(first), key(other))) {
                    drawing.connectors.push(Rail { a: first, b: other, radius: u / 2., line: usize::MAX });
                    let [x, y] = first.map(Num);
                    let [a, b] = other.map(Num);
                    let _ = write!(seams, r#"<path stroke="{}" d="M{x} {y}L{a} {b}"/>"#, paint.color);
                }
            }
        } else {
            joint.pull = Some(target);
        }
    }
    let _ = write!(
        out,
        r#"<g id="tracks" data-merged="{merged}" fill="none" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round">"#,
        Num(u)
    );
    let mut routes = String::new();
    let mut stops: BTreeMap<_, Vec<(usize, Point)>> =
        map.stations.iter().map(|s| (key(pixels(s.at, scale)), Vec::new())).collect();
    for course in bundles {
        let n = course.lanes.len();
        let radius = 2.2 * u + (n - 1) as f64 * pitch / 2.;
        let turns = rounded(course.points, course.closed, n as f64, pitch, &stops, radius);
        for (j, &lines) in course.lanes.iter().enumerate() {
            let pulls = [0, 1].map(|end| {
                let at = key(course.tip(end).0);
                let targets: Vec<_> = lines.iter().filter_map(|&i| joints.get(&(at, i))?.pull).collect();
                (!course.closed && !targets.is_empty()).then(|| mean(&targets))
            });
            // Record where the merged strand actually passes each station.
            // The legacy placement arms have different fillets and offsets.
            let lane = offset(j, n, 1.);
            let mut record = |at, point| {
                if let Some(contacts) = stops.get_mut(&key(at)) {
                    contacts.extend(lines.iter().map(|&line| (line, point)));
                }
            };
            if !course.closed {
                for (end, pull) in pulls.iter().enumerate() {
                    let (at, dir) = course.tip(end);
                    let side = if end == 0 { pitch } else { -pitch };
                    record(at, pull.unwrap_or_else(|| along(at, right(dir), lane * side)));
                }
            }
            for (&vertex, turn) in course.points[1..].iter().zip(&turns) {
                let (at, tangent) = turn.middle();
                record(vertex, along(at, right(tangent), lane * turn.lane_pitch(n, pitch)));
            }
            if !out.is_enabled() && !route_walks {
                continue;
            }
            let (d, trace) = course.path(&turns, lane, pitch, pulls);
            if route_walks {
                trace.rails(&mut drawing.walk_rails, lines, u / 2.);
            }
            if !out.is_enabled() {
                continue;
            }
            trace.finish(&mut drawing.routes, lines);
            let paint = &colors[lines[0]];
            if let Some(edge) = paint.edge {
                let _ = write!(out, r#"<path stroke="{edge}" stroke-width="{}""#, Num(1.28 * u));
                paint.dashes(out, u);
                let _ = write!(out, r#" d="{d}"/>"#);
            }
            let ids = lines.iter().map(|&i| escape(&map.lines[i].id)).collect::<Vec<_>>().join(" ");
            let _ = write!(routes, r#"<path data-line="{ids}" stroke="{}""#, paint.color);
            paint.dashes(&mut routes, u);
            let _ = write!(routes, r#" d="{d}"/>"#);
        }
    }
    for (station, marker) in map.stations.iter().zip(markers) {
        marker.align(station, &stops[&key(pixels(station.at, scale))], u);
    }
    out.push_str(&routes);
    out.push_str(&seams);
    out.push_str("</g>");
}
