use super::{
    along, badge, badge_size, direction, distance, dot, key, pixels, right, terminal, Color, Drawing, Junctions, Map, Point, Rect,
};
use std::collections::BTreeMap;

pub(super) fn sign_position(
    drawing: &Drawing,
    at: Point,
    dir: Point,
    dimensions: Point,
    gap: f64,
    owner: Option<&str>,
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
    for factor in [1.0, 0.82] {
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
            if score + 1e-7 < cost {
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

pub(super) fn signs(drawing: &mut Drawing, ends: &Junctions, map: &Map, colors: &[Color], size: f64, width: f64, scale: f64) {
    drawing.body.push_str(r#"<g id="termini">"#);
    let stations: BTreeMap<_, _> = map.stations.iter().map(|s| (key(pixels(s.at, scale)), s)).collect();
    for (point, arms) in ends {
        for arm in arms {
            for (i, &index) in arm.lines.iter().enumerate() {
                if !terminal(arms, index) {
                    continue;
                }
                let owner = stations.get(point).filter(|s| s.lines.contains(&index)).map(|s| s.id.as_str());
                let line = &map.lines[index];
                let dir = arm.dir.map(|v| -v);
                let gap = width + size * 0.35;
                if let Some((p, factor)) = sign_position(drawing, arm.lane(i), dir, badge_size(line, size), gap, owner) {
                    badge(&mut drawing.body, line, colors[index], p, size * factor);
                    drawing.occupied.push(Rect::centered(p, badge_size(line, size * factor)));
                }
            }
        }
    }
    drawing.body.push_str("</g>");
}
