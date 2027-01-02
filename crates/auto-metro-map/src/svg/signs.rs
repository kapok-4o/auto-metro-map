use super::{
    along, badge, badge_size, direction, distance, dot, key, pixels, right, terminal, Drawing, Ink, Junctions, LinePaint, Map,
    Num, Point, Rect,
};
use std::collections::BTreeMap;

// Without a leader a number is read with the nearest stop or name. Keep
// it closer to its own terminus than to anything else a reader may pair
// it with, including the other half of a walking transfer.
struct Claim<'a> {
    map: &'a Map,
    scale: f64,
    stop: usize,
}

impl Claim<'_> {
    fn holds(&self, drawing: &Drawing, at: Point, rect: Rect) -> bool {
        let id = self.map.stations[self.stop].id.as_str();
        let marker = distance(at, rect.nearest(at));
        let name = |own: bool| {
            let spaces = drawing.names.iter().filter(|n| (n.station == id) == own).map(|n| n.separation(rect).max(0.));
            spaces.fold(f64::INFINITY, f64::min)
        };
        let own = marker.min(name(true));
        // A long name can lead the number far along. The marker it ends
        // at must still be about as close as any other.
        let least = (1.2 * own).max(0.7 * marker);
        name(false) >= own
            && self.map.stations.iter().enumerate().all(|(i, s)| {
                let p = pixels(s.at, self.scale);
                i == self.stop || distance(p, rect.nearest(p)) >= least
            })
    }
}

pub(super) fn sign_position(
    drawing: &Drawing,
    at: Point,
    dir: Point,
    dimensions: Point,
    gap: f64,
    owner: Option<&str>,
) -> Option<(Point, f64)> {
    claimed_position(drawing, at, dir, dimensions, gap, owner, None)
}

fn claimed_position(
    drawing: &Drawing,
    at: Point,
    dir: Point,
    dimensions: Point,
    gap: f64,
    owner: Option<&str>,
    claim: Option<&Claim>,
) -> Option<(Point, f64)> {
    let side = right(dir);
    let diagonal = |sign| along(dir, side, sign).map(|x| x * std::f64::consts::FRAC_1_SQRT_2);
    let mut best = None;
    let mut cost = f64::INFINITY;
    // A badge can be long enough to meet a name well away from its centre.
    // Keep the actual rotated rows, not just the label anchor.
    let neighborhood = Rect::centered(at, dimensions.map(|d| 2.0 * d)).grow(gap + 2.0 * dimensions[1]);
    let names: Vec<_> = drawing.names.iter().filter(|n| n.bounds.overlaps(neighborhood)).collect();
    let obstacles: Vec<_> = drawing.occupied.iter().filter(|r| r.overlaps(neighborhood)).collect();
    let rails: Vec<_> = drawing.rails.iter().filter(|r| r.bounds().overlaps(neighborhood)).collect();
    let clear = |r| {
        !obstacles.iter().any(|b| b.overlaps(r))
            && !names.iter().any(|name| name.hits(r))
            && !rails.iter().any(|rail| rail.hits(r))
    };
    for factor in [1.0, 0.82].into_iter().take(if drawing.schematic { 1 } else { 2 }) {
        let dims = dimensions.map(|v| v * factor);
        let h = dims[1];
        let padding = h * 0.075;
        let mut consider = |p: Point| {
            let rect = Rect::centered(p, dims);
            let separation = distance(at, rect.nearest(at));
            let bearing = dot(direction(at, p), dir);
            if separation > gap + h || (owner.is_some() && bearing < 0.02) {
                return;
            }
            // Prefer the continuation of the track and a full-size badge.
            let mut score = 1.6 * (1.0 - bearing) + 2.0 * (1.0 - factor) + (separation - gap).abs() / h;
            if score >= cost || !clear(rect.grow(padding)) {
                return;
            }
            let mut own = f64::INFINITY;
            let mut other = f64::INFINITY;
            for name in &names {
                let space = name.separation(rect);
                if Some(name.station.as_str()) == owner {
                    own = own.min(space);
                } else {
                    other = other.min(space);
                }
            }
            // Allow a little more reach only when the badge is tucked
            // against its own name. Leave extra clearance around other names.
            if (own.is_finite() && own > 1.49 * h) || other < h * 0.20 || (separation > gap + h * 0.55 && own > 0.5 * h) {
                return;
            }
            score += 0.75 * (own / h).min(2.0) + (1.0 - other / h).max(0.0);
            // Resolve near ties by candidate order, even across math libraries.
            if score + 1e-7 < cost && claim.is_none_or(|c| c.holds(drawing, at, rect)) {
                best = Some((p, factor));
                cost = score;
            }
        };
        let reach = |v: Point| 0.5 * (dims[0] / v[0].abs().max(1e-9)).min(dims[1] / v[1].abs().max(1e-9));
        let target = along(at, dir, reach(dir) + gap);
        consider(target);
        // A long terminal label often occupies the continuation itself.
        // Try the nearest place on each of its four sides before sliding.
        for name in names.iter().filter(|n| Some(n.station.as_str()) == owner) {
            let bounds = name.bounds.grow(0.12 * h);
            for axis in 0..2 {
                for edge in [bounds.min[axis] - dims[axis] / 2.0, bounds.max[axis] + dims[axis] / 2.0] {
                    let mut p = target;
                    p[axis] = edge;
                    consider(p);
                }
            }
        }
        for v in [dir, diagonal(1.0), diagonal(-1.0), side, side.map(|x| -x)] {
            let tangent = right(v);
            let slide = dot(dims, tangent.map(f64::abs)) / 2.0 + 2.0 * padding;
            for extra in [0.0, h * 0.20, h * 0.45, h * 0.85] {
                let center = along(at, v, reach(v) + gap + extra);
                for shift in [0.0, 0.10, -0.10, 0.25, -0.25, 0.5, -0.5, 0.75, -0.75, 1.0, -1.0] {
                    consider(along(center, tangent, shift * slide));
                }
            }
        }
        // A wide badge on a diagonal may have to clear the marker with
        // its corner. Sample the corners directly, independent of width.
        for sx in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                for (dx, dy) in [(0.0, 1.0), (0.7, 0.7), (1.0, 0.0)] {
                    consider([at[0] + sx * (dims[0] * 0.5 + gap * dx), at[1] + sy * (dims[1] * 0.5 + gap * dy)]);
                }
            }
        }
    }
    best
}

// A blocked terminus may need hundreds of trials. Reuse the same
// nearby obstacles for every trial, including leader segments. A trial
// outside the window still gets the full drawing check.
fn local_clear<'a>(drawing: &'a Drawing<'a>, at: Point, dims: Point, gap: f64) -> impl Fn(Rect) -> bool + 'a {
    let window = Rect::centered(at, dims.map(|v| 2. * v)).grow(gap + 9. * dims[1]);
    let occupied: Vec<_> = drawing.occupied.iter().filter(|b| b.overlaps(window)).collect();
    let names: Vec<_> = drawing.names.iter().filter(|n| n.bounds.overlaps(window)).collect();
    let rails: Vec<_> = drawing.rails.iter().filter(|r| r.bounds().overlaps(window)).collect();
    move |rect| {
        if window.nearest(rect.min) != rect.min || window.nearest(rect.max) != rect.max {
            return drawing.clear(rect);
        }
        !occupied.iter().any(|b| b.overlaps(rect)) && !names.iter().any(|n| n.hits(rect)) && !rails.iter().any(|r| r.hits(rect))
    }
}

// At an interchange a through lane or another terminus can block the
// forward half-plane. Search all four sides in order of edge distance.
fn beside_end(drawing: &Drawing, at: Point, dir: Point, dims: Point, gap: f64, claim: Option<&Claim>) -> Option<(Point, f64)> {
    let clear = local_clear(drawing, at, dims, gap);
    let mut best = None;
    let mut cost = f64::INFINITY;
    let h = dims[1];
    // A dense interchange can fill the first four badge heights.
    // Continue outwards only while no closer clear slot has won.
    for step in 0..=32 {
        let distance = gap * 0.55 + step as f64 * 0.25 * h;
        if distance >= cost {
            break;
        }
        for &factor in if drawing.schematic { &[1.][..] } else { &[0.85, 0.7, 0.6][..] } {
            let [w, t] = dims.map(|x| x * factor);
            for axis in [[1., 0.], [0., 1.]] {
                let side = right(axis);
                let reach = dot(axis, [w, t]) / 2.;
                let range = dot(side.map(f64::abs), [w, t]) / 2. + distance;
                let count = (range / (h * 0.25)).ceil().clamp(1., 24.) as i32;
                for sign in [1., -1.] {
                    let start = along(at, axis, sign * (reach + distance));
                    for i in -count..=count {
                        let p = along(start, side, i as f64 * range / count as f64);
                        let rect = Rect::centered(p, [w, t]);
                        let score = super::distance(at, rect.nearest(at))
                            + h * ((1. - factor) * 1.4 + (1. - dot(dir, direction(at, p))) * 0.2);
                        if score < cost && clear(rect.grow(h * 0.06)) && claim.is_none_or(|c| c.holds(drawing, at, rect)) {
                            best = Some((p, factor));
                            cost = score;
                        }
                    }
                }
            }
        }
    }
    best
}

// Reserve a short connector when a normal badge slot is crowded.
fn with_leader(drawing: &Drawing, at: Point, dir: Point, dims: Point, gap: f64) -> Option<(Point, f64, [Point; 2])> {
    let clear = local_clear(drawing, at, dims, gap);
    let factor = if drawing.schematic { 1. } else { 0.82 };
    let dims = dims.map(|v| v * factor);
    let side = right(dir);
    for u in [
        dir,
        along(dir, side, 1.).map(|v| v * std::f64::consts::FRAC_1_SQRT_2),
        along(dir, side, -1.).map(|v| v * std::f64::consts::FRAC_1_SQRT_2),
    ] {
        let reach = (dims[0] / u[0].abs().max(1e-9)).min(dims[1] / u[1].abs().max(1e-9)) * 0.5;
        for extra in [0.8, 1.3, 2.0] {
            let start = along(at, u, gap);
            let end = along(at, u, gap + extra * dims[1]);
            let p = along(end, u, reach);
            if clear(Rect::centered(p, dims).grow(1.)) && clear(Rect::between(start, end).grow(0.4)) {
                return Some((p, factor, [start, end]));
            }
        }
    }
    None
}

pub(super) fn signs(drawing: &mut Drawing, ends: &Junctions, map: &Map, colors: &[LinePaint], theme: Ink, paper: bool) {
    use std::fmt::Write;
    let Ink { size, width, scale, .. } = theme;
    // Measure and reserve the same rectangle that will be painted. Round
    // the minimum up at SVG precision so even the printed ratio is >= 0.9.
    let font = if drawing.schematic {
        let em = map.labels.iter().map(|l| l.size(size)).reduce(f64::max).unwrap_or(size);
        (1.84 * width / 1.25).max((super::hundredths(em) as f64 * 0.9).ceil() / 100.)
    } else {
        size
    };
    drawing.body.push_str(r#"<g id="termini">"#);
    let stations: BTreeMap<_, _> = map.stations.iter().enumerate().map(|(i, s)| (key(pixels(s.at, scale)), (i, s))).collect();
    for (point, arms) in ends {
        for arm in arms {
            for (i, &index) in arm.lines.iter().enumerate() {
                if !terminal(arms, index) {
                    continue;
                }
                let owner = stations.get(point).filter(|(_, s)| s.lines.contains(&index));
                // At a split interchange an end badge can land among the
                // other marker's tracks. Keep the far terminus sign instead.
                if owner.is_some_and(|(i, _)| map.station_groups.iter().any(|g| g.contains(i))) {
                    continue;
                }
                let id = owner.map(|(_, s)| s.id.as_str());
                if map.continuations.iter().any(|c| c.line == index && Some(c.station.as_str()) == id) {
                    continue;
                }
                let line = &map.lines[index];
                let dir = arm.dir.map(|v| -v);
                let gap = width + font * 0.35;
                let dimensions =
                    if drawing.schematic { super::schematic::badge_size(line, font) } else { badge_size(line, size) };
                let at = arm.lane(i);
                let claim = owner.filter(|_| drawing.schematic).map(|&(stop, _)| Claim { map, scale, stop });
                let claim = claim.as_ref();
                let mut font = font;
                let mut placed = claimed_position(drawing, at, dir, dimensions, gap, id, claim);
                if placed.is_none() && (drawing.schematic || paper || drawing.paper_color.is_some()) && owner.is_some() {
                    if let Some((p, factor, [a, b])) = with_leader(drawing, at, dir, dimensions, gap) {
                        let [[x, y], [u, v]] = [a, b].map(|point| point.map(Num));
                        let _ = write!(
                            drawing.body,
                            r#"<path d="M{x} {y}L{u} {v}" stroke="{}" stroke-width="1"/>"#,
                            colors[index].color
                        );
                        drawing.occupied.push(Rect::between(a, b).grow(0.5));
                        placed = Some((p, factor));
                    }
                }
                if placed.is_none() && !drawing.schematic && drawing.paper_color.is_some() && owner.is_some() {
                    // A branch can end inside a dense hub. Look to both
                    // sides of the lane before conceding its terminus.
                    for shrink in [0.86, 0.72] {
                        if let Some((p, factor)) = sign_position(drawing, at, dir, dimensions.map(|x| x * shrink), gap, None) {
                            placed = Some((p, factor * shrink));
                            break;
                        }
                    }
                }
                if placed.is_none() && (drawing.schematic || drawing.paper_color.is_some()) && owner.is_some() {
                    placed = beside_end(drawing, at, dir, dimensions, gap, claim);
                }
                if placed.is_none() && claim.is_some() {
                    // Use the smaller number that also marks long sections.
                    // A terminus still without one leaves its line to them.
                    let small = font.min(super::wayfinding::type_size(theme));
                    let dims = super::schematic::badge_size(line, small);
                    let gap = width + small * 0.35;
                    placed = claimed_position(drawing, at, dir, dims, gap, id, claim)
                        .or_else(|| beside_end(drawing, at, dir, dims, gap, claim));
                    font = small;
                }
                if let Some((p, factor)) = placed {
                    if let Some(r) = drawing.routes.get_mut(index) {
                        r.terminal(*point);
                    }
                    if drawing.schematic {
                        super::schematic::badge(&mut drawing.body, line, &colors[index], p, font);
                        drawing.occupied.push(Rect::centered(p, super::schematic::badge_size(line, font)));
                    } else {
                        badge(&mut drawing.body, line, &colors[index], p, size * factor, drawing.paper_color.is_some());
                        drawing.occupied.push(Rect::centered(p, badge_size(line, size * factor)));
                    }
                }
                if let Some(&(o, _)) = owner {
                    let ids = [o, index];
                    if placed.is_some() {
                        drawing.badges.push(ids);
                    } else {
                        drawing.missing_badges.push(ids);
                    }
                }
            }
        }
    }
    drawing.body.push_str("</g>");
}

// Walk each service's painted lanes, including rings without termini.
// Try the two sides of a straight and slide along it when a station
// occupies the nominal interval. A badge never widens the page.
pub(super) fn repeat(drawing: &mut Drawing, map: &Map, colors: &[LinePaint], ink: Ink, frame: Rect) {
    use std::fmt::Write;
    let mut previous = Vec::new();
    let mut lanes = vec![Vec::new(); map.lines.len()];
    for (i, rail) in drawing.rails.iter().enumerate() {
        if let Some(row) = lanes.get_mut(rail.line) {
            row.push((i, distance(rail.a, rail.b)));
        }
    }
    drawing.body.push_str(r#"<g id="wayfinding">"#);
    for (index, row) in lanes.iter().enumerate() {
        let line = &map.lines[index];
        let pitch = ink.size * if super::short(line).chars().count() > 3 { 74. } else { 54. };
        let length = row.iter().map(|r| r.1).sum::<f64>();
        if length < pitch * 1.25 {
            continue;
        }
        let size = ink.size * 1.04;
        let dims = badge_size(line, size);
        let mut sites: Vec<_> = drawing
            .badges
            .iter()
            .filter(|pair| pair[1] == index)
            .map(|pair| pixels(map.stations[pair[0]].at, ink.scale))
            .collect();
        let mut next = pitch * 0.62;
        let mut travelled = 0.;
        for &(i, len) in row {
            let rail = &drawing.rails[i];
            let start = travelled;
            travelled += len;
            if travelled < next - pitch * 0.25 || len < ink.size * 1.8 {
                continue;
            }
            let axis = direction(rail.a, rail.b);
            let normal = right(axis);
            let reach = Rect::centered([0.; 2], dims).reach(normal) + rail.radius + 0.24 * size;
            // Bound the work even on an imported path with an enormous extent.
            for _ in 0..16 {
                if next - pitch * 0.25 > travelled {
                    break;
                }
                let mut found = false;
                let spot = (next - start).clamp(size * 0.5, len - size * 0.5);
                'seek: for step in [0., -1., 1., -2., 2., -4., 4., -7., 7.] {
                    let offset = spot + size * step;
                    if offset < 0. || offset > len {
                        continue;
                    }
                    let at = along(rail.a, axis, offset);
                    if sites.iter().any(|&p| distance(p, at) < pitch * 0.67) {
                        continue;
                    }
                    for side in [1., -1.] {
                        let p = along(at, normal, side * reach);
                        if previous.iter().any(|&q| distance(p, q) < 6. * size) {
                            continue;
                        }
                        let rect = Rect::centered(p, dims).grow(size * 0.16);
                        if frame.nearest(rect.min) != rect.min || frame.nearest(rect.max) != rect.max || !drawing.clear(rect) {
                            continue;
                        }
                        let tip = rect.nearest(at);
                        let link = Rect::between(at, tip).grow(0.05 * size);
                        if drawing.names.iter().any(|n| n.hits(link)) || drawing.occupied.iter().any(|r| r.overlaps(link)) {
                            continue;
                        }
                        let _ = write!(
                            drawing.body,
                            r#"<g data-route="{}"><path d="M{} {}L{} {}" stroke="{}" stroke-width="{}"/>"#,
                            super::escape(&line.id),
                            Num(at[0]),
                            Num(at[1]),
                            Num(p[0]),
                            Num(p[1]),
                            colors[index].color,
                            Num(size * 0.15)
                        );
                        badge(&mut drawing.body, line, &colors[index], p, size, true);
                        drawing.body.push_str("</g>");
                        drawing.occupied.push(rect);
                        sites.push(at);
                        previous.push(p);
                        next = start + offset + pitch;
                        found = true;
                        break 'seek;
                    }
                }
                if !found {
                    next = next.max(travelled + size);
                    break;
                }
            }
        }
    }
    drawing.body.push_str("</g>");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MapStation;

    // The only open paper lies under the next stop. A number set there
    // would announce the wrong terminus, so the first stop goes without.
    #[test]
    fn a_number_never_takes_the_slot_under_another_stop() {
        let stop = |id: &str, x: f64| MapStation { id: id.into(), at: [x, 0.], lines: vec![0] };
        let map = Map { stations: vec![stop("end", 0.), stop("next", 4.)], ..Map::default() };
        let drawing = Drawing {
            schematic: true,
            occupied: vec![
                Rect::between([-900., -900.], [900., 12.]),
                Rect::between([-900., 52.], [900., 900.]),
                Rect::between([-900., 0.], [95., 60.]),
                Rect::between([230., 0.], [900., 60.]),
            ],
            ..Default::default()
        };
        let place = |stop: usize, strict: bool| {
            let claim = Claim { map: &map, scale: 40., stop };
            beside_end(&drawing, [160. * stop as f64, 0.], [1., 0.], [120., 30.], 8., strict.then_some(&claim))
        };
        let (slot, _) = place(0, false).unwrap();
        assert!(distance(slot, [160., 32.]) < 10., "{slot:?}");
        assert!(place(0, true).is_none());
        assert!(place(1, true).is_some());
    }
}
