//! Distances to line numbers on the printed network, in stroke widths.
use super::*;
mod placement;
pub(super) mod route;
const LIMIT: f64 = 90.;
use route::{Coverage, Piece, Site};
pub(super) use route::{Route, Trace};

/// An absent distance means that a component has no reachable number.
#[derive(Serialize)]
pub struct LineReport {
    pub id: String,
    pub length: f64,
    pub before: Option<f64>,
    pub after: Option<f64>,
    pub added: usize,
}

#[derive(Serialize)]
pub struct Encounter {
    pub gap: f64,
    pub points: [Point; 2],
    pub before: [Option<f64>; 2],
    pub after: [Option<f64>; 2],
}

#[derive(Serialize)]
pub struct PairReport {
    pub lines: [String; 2],
    pub delta_e: f64,
    pub encounter: Option<Encounter>,
}

#[derive(Default, Serialize)]
pub struct Report {
    pub width: f64,
    pub lines: Vec<LineReport>,
    pub pairs: Vec<PairReport>,
}

// sRGB, D65 reference white, CIE 1976.
fn lab(color: Color) -> [f64; 3] {
    let [r, g, b] = color.linear();
    let [x, y, z] = [
        (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047,
        0.2126729 * r + 0.7151522 * g + 0.072175 * b,
        (0.0193339 * r + 0.119192 * g + 0.9503041 * b) / 1.08883,
    ]
    .map(|t| if t > 216. / 24389. { crate::math::powf(t, 1. / 3.) } else { (24389. / 27. * t + 16.) / 116. });
    [116. * y - 16., 500. * (x - y), 200. * (y - z)]
}

fn delta_e(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f64>().sqrt()
}

// A true crossing or the midpoint of the common longitudinal interval
// of two parallel straights. Do not extend disjoint segments.
fn encounter(a: &Piece, b: &Piece) -> Option<([f64; 2], [Point; 2])> {
    let u = delta(a.b, a.a);
    let v = delta(b.b, b.a);
    let w = delta(b.a, a.a);
    let cross = dot(right(u), v);
    let [s, t] = if cross.abs() < 1e-6 * a.len * b.len {
        if a.sag > 0. || b.sag > 0. {
            return None;
        }
        let x = dot(w, u) / dot(u, u);
        let y = dot(delta(b.b, a.a), u) / dot(u, u);
        let (lo, hi) = (x.min(y).max(0.), x.max(y).min(1.));
        if lo >= hi {
            return None;
        }
        let mid = (lo + hi) / 2.;
        [mid, (mid - x) / (y - x)]
    } else {
        let s = dot(right(w), v) / cross;
        let t = dot(right(w), u) / cross;
        if !(0. ..=1.).contains(&s) || !(0. ..=1.).contains(&t) {
            return None;
        }
        [s, t]
    };
    Some(([a.start + s * a.len, b.start + t * b.len], [along(a.a, u, s), along(b.a, v, t)]))
}

struct Meeting {
    sites: [Site; 2],
    points: [Point; 2],
    gap: f64,
    before: [f64; 2],
}

fn closest(routes: [&Route; 2], base: [&Coverage; 2]) -> Option<Meeting> {
    let mut best: Option<Meeting> = None;
    for (i, a) in routes[0].edges.iter().enumerate() {
        for (j, b) in routes[1].edges.iter().enumerate() {
            for p in &a.pieces {
                for q in &b.pieces {
                    let Some(([x, y], points)) = encounter(p, q) else { continue };
                    let gap = distance(points[0], points[1]);
                    let sites = [Site { edge: i, offset: x }, Site { edge: j, offset: y }];
                    let before = [0, 1].map(|k| routes[k].nearest(base[k], sites[k]));
                    // Among coincident crossings measure the worst served one.
                    let far = |[x, y]: [f64; 2]| x.max(y);
                    if best
                        .as_ref()
                        .is_none_or(|m| gap < m.gap - 1e-6 || ((gap - m.gap).abs() < 1e-6 && far(before) > far(m.before)))
                    {
                        best = Some(Meeting { sites, points, gap, before });
                    }
                }
            }
        }
    }
    best
}

/// Type size of the numbers between the two ends of a schematic line.
pub(super) fn type_size(ink: Ink) -> f64 {
    0.8 * 1.84 * ink.width / 1.25
}

pub(super) fn place(drawing: &mut Drawing, map: &Map, ink: Ink, frame: Rect, paints: &[LinePaint], report: Option<&mut Report>) {
    let width = route::printed(if drawing.schematic { ink.width / 1.25 } else { ink.width });
    if width <= 0. {
        return;
    }
    let units = |x: f64| x.is_finite().then_some(x / width);
    let mut routes = std::mem::take(&mut drawing.routes);
    routes.resize_with(map.lines.len(), Route::default);
    let base: Vec<_> = routes.iter().map(|r| r.coverage(&[])).collect();
    let needed: Vec<_> =
        routes.iter().zip(&base).map(|(r, c)| r.length() > LIMIT * width && r.worst(c) > LIMIT * width).collect();
    if report.is_none() && !needed.contains(&true) {
        return;
    }
    let colors: Vec<_> = paints.iter().map(|l| lab(Color::parse(&l.color).unwrap_or(ink.ink))).collect();
    let mut pairs = vec![];
    let mut targets = vec![Vec::new(); routes.len()];
    for (i, &a) in colors.iter().enumerate() {
        for (j, &b) in colors.iter().enumerate().skip(i + 1) {
            if report.is_none() && !needed[i] && !needed[j] {
                continue;
            }
            let delta_e = delta_e(a, b);
            if delta_e >= 25. {
                continue;
            }
            let meeting = closest([&routes[i], &routes[j]], [&base[i], &base[j]]);
            if let Some(m) = meeting.as_ref().filter(|m| m.gap <= 6. * width) {
                targets[i].push(m.sites[0]);
                targets[j].push(m.sites[1]);
            }
            if report.is_some() {
                pairs.push(([i, j], delta_e, meeting))
            }
        }
    }

    // The earlier rail envelopes serve station placement. Replace those
    // with the final strands, retaining painted walks and junction seams.
    let schematic = drawing.schematic;
    drawing.rails.retain(|r| !schematic && r.line == usize::MAX);
    drawing.rails.append(&mut drawing.connectors);
    for (line, r) in routes.iter().enumerate() {
        let radius = if schematic && paints[line].edge.is_some() { 0.64 * width } else { width / 2. };
        for p in r.edges.iter().flat_map(|e| &e.pieces) {
            drawing.rails.push(Rail { a: p.a, b: p.b, radius: radius + p.sag, line });
        }
    }
    let mut order: Vec<_> = (0..routes.len()).filter(|&i| needed[i]).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(targets[i].len()));
    let mut placed = vec![];
    let mut sites = vec![Vec::new(); routes.len()];
    let mut markup = Markup::default();
    for i in order {
        let line = &map.lines[i];
        let paint = &paints[i];
        let size = if schematic { type_size(ink) } else { 0.8 * ink.size };
        let dims = if schematic { schematic::badge_size(line, size) } else { badge_size(line, size) };
        let border = if schematic && paint.edge.is_some() { route::printed(0.28 * size / 1.84) / 2. } else { 0. };
        let sheet = placement::Sheet { drawing, frame, width, placed: &placed };
        let chosen = placement::choose(&routes[i], i, &sheet, dims, border, &targets[i]);
        for b in chosen {
            let _ = write!(markup, r#"<g data-route="{}" role="img" aria-label="{}">"#, escape(&line.id), escape(short(line)));
            if schematic {
                schematic::badge(&mut markup, line, paint, b.center, size);
            } else {
                badge(&mut markup, line, paint, b.center, size, true);
            }
            markup.push_str("</g>");
            drawing.occupied.push(b.rect.grow(0.15 * width));
            sites[i].push(b.site);
            placed.push(b);
        }
    }
    if !placed.is_empty() {
        drawing.body.push_str(r#"<g id="wayfinding">"#);
        drawing.body.push_str(&markup.0.unwrap_or_default());
        drawing.body.push_str("</g>");
    }
    if let Some(report) = report {
        let final_cover: Vec<_> = routes.iter().zip(&sites).map(|(r, s)| r.coverage(s)).collect();
        report.width = width;
        report.lines = routes
            .iter()
            .enumerate()
            .map(|(i, r)| LineReport {
                id: map.lines[i].id.clone(),
                length: r.length() / width,
                before: units(r.worst(&base[i])),
                after: units(r.worst(&final_cover[i])),
                added: sites[i].len(),
            })
            .collect();
        report.pairs = pairs
            .into_iter()
            .map(|(indices, delta_e, meeting)| {
                let encounter = meeting.map(|m| Encounter {
                    gap: m.gap / width,
                    points: m.points,
                    before: m.before.map(units),
                    after: [0, 1].map(|k| {
                        let i = indices[k];
                        units(routes[i].nearest(&final_cover[i], m.sites[k]))
                    }),
                });
                PairReport { lines: indices.map(|k| map.lines[k].id.clone()), delta_e, encounter }
            })
            .collect();
    }
}

/// Measure the default drawing, excluding the route key from travel distances.
pub fn measure(map: &Map) -> Report {
    let mut report = Report::default();
    compose(map, &Theme::default(), &RenderOptions::default(), Some(&mut report));
    report
}

#[cfg(test)]
mod tests;
