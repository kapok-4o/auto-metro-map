use super::{along, delta, distance, dot, escape, pixels, right, Arm, Color, Drawing, Map, MapStation, Num, Point, Rail, Rect};
use std::fmt::Write;

// Degree is counted per line. A branch may have several ends, while a
// closed ring has no preferred place for a terminus sign.
pub(super) fn terminal(arms: &[Arm], line: usize) -> bool {
    arms.iter().filter(|arm| arm.lines.contains(&line)).take(2).count() == 1
}

fn marker_axis([x, y]: Point) -> (Point, i32) {
    use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};
    if y.abs() <= x.abs() * (SQRT_2 - 1.0) {
        ([1.0, 0.0], 0)
    } else if x.abs() <= y.abs() * (SQRT_2 - 1.0) {
        ([0.0, 1.0], 90)
    } else if x.is_sign_positive() == y.is_sign_positive() {
        ([FRAC_1_SQRT_2; 2], 45)
    } else {
        ([FRAC_1_SQRT_2, -FRAC_1_SQRT_2], -45)
    }
}

pub(super) fn station(drawing: &mut Drawing, station: &MapStation, at: Point, arms: &[Arm], width: f64, linked: bool) -> Point {
    let stops = |line: &usize| station.lines.contains(line);
    let end = station.lines.iter().any(|&line| terminal(arms, line));
    let transfer = linked || station.lines.len() > 1;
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
    let nominal = width * if transfer { 0.88 } else { 0.62 };
    let mut mark = |center: Point, normal: Point, span: f64, radius: f64| {
        let (axis, angle) = marker_axis(normal);
        let (center, radius) = drawing.platform(station, center, axis, span, radius);
        // A walk must end on a painted island, even when the centre of
        // the bundle is a passing lane or the platform has moved.
        if anchor.is_none_or(|p| distance(center, at) < distance(p, at)) {
            anchor = Some(center);
        }
        let border = radius * 0.32;
        let r = radius - border / 2.0;
        let [x, y] = center.map(Num);
        if span > 0.0 {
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
        let extent = axis.map(|x| span * x.abs() + 2.0 * radius);
        drawing.occupied.push(Rect::centered(center, extent));
    };
    if let Some(arm) = main.filter(|a| a.lines.iter().any(stops)) {
        let axis = right(arm.dir);
        // The line between the outer stopping lane centres is the spine of
        // the capsule. A through lane divides it into separate marks.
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
            let radius = if start > 0 || i < arm.lines.len() { nominal.min(arm.width * 0.48) } else { nominal };
            mark(center, right(arm.heading), span, radius);
        }
    } else {
        mark(at, [1.0, 0.0], 0.0, nominal);
    }
    drawing.body.push_str("</g>");
    anchor.unwrap_or(at)
}

// A long walk is still useful when it is the only change between two services.
// A shared line on its own is not an interchange.
fn another_change(map: &Map, a: usize, b: usize) -> bool {
    let left = &map.stations[a].lines;
    let right = &map.stations[b].lines;
    map.stations.iter().enumerate().any(|(i, stop)| {
        i != a
            && i != b
            && stop.lines.len() > 1
            && stop.lines.iter().any(|x| {
                *x < map.lines.len()
                    && left.contains(x)
                    && stop.lines.iter().any(|y| x != y && *y < map.lines.len() && right.contains(y))
            })
    })
}

// Kruskal on the supplied links only. Use station coordinates in cells so
// neither the theme nor a platform shifted for an express train changes the tree.
pub(super) fn visible_walks(map: &Map) -> Vec<[usize; 2]> {
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }

    let mut edges = Vec::new();
    for &[a, b] in &map.links {
        if a == b || a.max(b) >= map.stations.len() {
            continue;
        }
        let d = delta(pixels(map.stations[a].at, 1.0), pixels(map.stations[b].at, 1.0));
        edges.push((dot(d, d), [a.min(b), a.max(b)]));
    }
    edges.sort_unstable_by(|(d, p), (e, q)| d.total_cmp(e).then(p.cmp(q)));
    let mut parent: Vec<_> = (0..map.stations.len()).collect();
    let mut tree = Vec::new();
    for &[a, b] in map.protected_walks.iter().chain(map.station_groups.iter().flat_map(|g| g.array_windows())) {
        if a != b && a.max(b) < parent.len() {
            let left = root(&mut parent, a);
            let right = root(&mut parent, b);
            parent[right] = left;
            tree.push([a.min(b), a.max(b)]);
        }
    }
    tree.sort_unstable();
    tree.dedup();
    for (squared, [a, b]) in edges {
        let left = root(&mut parent, a);
        let right = root(&mut parent, b);
        if left == right || (squared > 16.0 && another_change(map, a, b)) {
            continue;
        }
        parent[right] = left;
        tree.push([a, b]);
    }
    tree
}

pub(super) fn walks(
    drawing: &mut Drawing,
    links: &[crate::label::Walk],
    scale: f64,
    width: f64,
    ink: Color,
    bg: Color,
    internal: bool,
) -> String {
    let mut path = super::Markup(drawing.body.0.is_some().then(String::new));
    let modern = drawing.paper_color.is_some() && !internal;
    let outer = if internal {
        0.9
    } else if modern {
        0.82
    } else {
        0.6
    } * width;
    for walk in links {
        let mut points = walk.points.iter().map(|&p| pixels(p, scale));
        let Some(mut a) = points.next() else { continue };
        let mut started = false;
        for b in points {
            if a == b {
                continue;
            }
            if !started {
                drawing.drawn_walks.push(walk.ends);
                let [x, y] = a.map(Num);
                let _ = write!(path, "M{x} {y}");
                started = true;
            }
            let [u, v] = b.map(Num);
            let _ = write!(path, "L{u} {v}");
            // Reserve each painted segment for badges and the legend.
            drawing.rails.push(Rail { a, b, radius: outer / 2.0, line: usize::MAX });
            a = b;
        }
    }
    let Some(path) = path.0.filter(|s| !s.is_empty()) else { return String::new() };
    if modern {
        return format!(
            r#"<g id="walks" fill="none" stroke-linejoin="round" stroke-linecap="round"><path stroke="{bg}" stroke-width="{}" d="{path}"/><path stroke="{ink}" stroke-width="{}" stroke-dasharray="{} {}" d="{path}"/></g>"#,
            Num(outer),
            Num(0.4 * width),
            Num(0.32 * width),
            Num(0.65 * width)
        );
    }
    let id = if internal { "station-connectors" } else { "walks" };
    format!(
        r#"<g id="{id}" fill="none" stroke-linejoin="round"><path stroke="{ink}" stroke-width="{}" d="{path}"/><path stroke="{bg}" stroke-width="{}" d="{path}"/></g>"#,
        Num(outer),
        Num(if internal { 0.43 * width } else { 0.32 * width })
    )
}
