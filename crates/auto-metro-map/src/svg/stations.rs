use super::{along, delta, distance, dot, escape, pixels, right, Arm, Color, Drawing, Map, MapStation, Num, Point, Rail, Rect};
use std::fmt::Write;

// Degree is counted per line. A branch may have several ends, while a
// closed ring has no preferred place for a terminus sign.
pub(super) fn terminal(arms: &[Arm], line: usize) -> bool {
    arms.iter().filter(|arm| arm.lines.contains(&line)).take(2).count() == 1
}

pub(super) fn station(drawing: &mut Drawing, station: &MapStation, at: Point, arms: &[Arm], width: f64) -> Point {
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
    let main = arms.iter().max_by_key(|a| {
        let diagonal = a.dir[0].abs().min(a.dir[1].abs()) > 0.1;
        (a.lines.iter().filter(|l| stops(l)).count(), a.lines.len(), diagonal)
    });
    let mut anchor = None;
    let modern = drawing.paper_color.is_some();
    let nominal = if modern {
        if transfer {
            1.0
        } else if end {
            0.9
        } else {
            0.64
        }
    } else if end {
        0.91
    } else if transfer {
        0.78
    } else {
        0.65
    };
    let mut mark = |center: Point, axis: Point, span: f64, radius: f64, cap: f64| {
        let (center, radius) = drawing.platform(station, center, axis, span, radius);
        // A walk must end on a painted island, even when the centre of
        // the bundle is a passing lane or the platform has moved.
        if anchor.is_none_or(|p| distance(center, at) < distance(p, at)) {
            anchor = Some(center);
        }
        let border = radius.min(2.0 * cap) * if modern && transfer { 0.27 } else { 0.34 };
        let r = radius - border / 2.0;
        let [x, y] = center.map(Num);
        if transfer {
            let angle = Num(crate::math::atan2(axis[1], axis[0]).to_degrees());
            // Include the border in the measured width. A taller platform
            // must not stick out beyond the two outer lane edges.
            let corner = cap.min(radius) - border / 2.0;
            let half = span / 2.0 + corner;
            let _ = write!(
                drawing.body,
                r#"<rect transform="translate({x} {y}) rotate({angle})" x="{}" y="{}" width="{}" height="{}" rx="{}" stroke-width="{}"/>"#,
                Num(-half),
                Num(-r),
                Num(2.0 * half),
                Num(2.0 * r),
                Num(corner),
                Num(border)
            );
        } else {
            let _ = write!(drawing.body, r#"<circle cx="{x}" cy="{y}" r="{}" stroke-width="{}"/>"#, Num(r), Num(border));
        }
        let corner = if transfer { cap.min(radius) } else { radius };
        let extent = [0, 1].map(|i| span * axis[i].abs() + 2.0 * (corner + (radius - corner) * right(axis)[i].abs()));
        drawing.occupied.push(Rect::centered(center, extent));
    };
    if let Some(arm) = main.filter(|a| a.lines.iter().any(stops)) {
        let axis = right(arm.dir);
        if transfer && arms.iter().all(|a| a.lines.iter().all(stops)) {
            // A branch can meet the trunk off centre. Project every stopping
            // lane, including its round end, onto the trunk's local axes.
            let extent = |dir| {
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                for a in arms {
                    for i in 0..a.lines.len() {
                        let d = dot(delta(a.lane(i), at), dir);
                        lo = lo.min(d - a.width / 2.0);
                        hi = hi.max(d + a.width / 2.0);
                    }
                }
                ((lo + hi) / 2.0, hi - lo)
            };
            let (x, length) = extent(axis);
            let (y, depth) = extent(arm.dir);
            let center = along(along(at, axis, x), arm.dir, y);
            let cap = if modern { arm.width } else { arm.width / 2.0 };
            let radius = (nominal * arm.width).max(depth / 2.0);
            // Coincident single lanes get a compact rounded square.
            let span = if modern || arm.lines.len() == 1 {
                (length.max(2.0 * radius) - 2. * cap).max(0.0)
            } else {
                (length - arm.width).max(0.0)
            };
            mark(center, axis, span, radius, cap);
        } else {
            let radius = if arm.lines.iter().all(stops) { nominal * arm.width } else { arm.width * 0.48 };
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
                mark(center, axis, span, radius, arm.width / 2.0);
            }
        }
    } else {
        mark(at, [1.0, 0.0], 0.0, nominal * width, nominal * width);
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
