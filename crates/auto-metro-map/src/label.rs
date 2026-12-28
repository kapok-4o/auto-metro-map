//! Fit each name next to its marker before comparing positions along a straight track.
//! A missing name can be retried after spacing changes. A misleading name cannot.

use crate::{
    graph::Graph,
    model::{Anchor, Label, Network, Options, Point, Station},
    route::Routed,
};
use std::{cmp::Reverse, collections::BTreeSet, f64::consts::FRAC_1_SQRT_2};

const MARKER: f64 = 0.2;
const HALF_LINE: f64 = 0.08;
const LEADING: f64 = 1.15;
const PAD: f64 = 0.01;
const EAST: Point = [1., 0.];
const UPHILL: Point = [FRAC_1_SQRT_2, -FRAC_1_SQRT_2];

pub(crate) fn name<'a>(station: &'a Station, language: &str) -> &'a str {
    match station.names.get(language) {
        Some(text) if !language.is_empty() && !text.trim().is_empty() => text,
        _ => &station.name,
    }
}

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11ff | 0x2e80..=0xa4cf | 0xa960..=0xa97f | 0xac00..=0xd7ff |
        0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff01..=0xff60 | 0x20000..=0x323af)
}

// The quality report uses half an em for Latin text. Allow extra room for
// proportional fonts, but never reserve less than that report measures.
fn em(c: char) -> f64 {
    match c {
        '\u{300}'..='\u{36f}' | '\u{fe00}'..='\u{fe0f}' => 0.,
        _ if cjk(c) => 1.,
        _ => 0.5,
    }
}

fn advance(c: char) -> f64 {
    match c {
        '\u{200b}'..='\u{200d}' => 0.,
        _ if em(c) != 0.5 => em(c),
        _ if c as u32 >= 0x1f000 => 1.,
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '!' | '\'' | '’' | '|' | ' ' => 0.28,
        't' | 'f' | 'r' | '-' | '(' | ')' | '/' => 0.4,
        'M' | 'W' | '@' | '%' => 0.94,
        'm' | 'w' => 0.84,
        _ if c.is_uppercase() => 0.7,
        _ if c.is_numeric() => 0.63,
        _ => 0.56,
    }
}

/// Estimate the width of one row in grid cells.
pub fn text_width(text: &str, text_size: f64) -> f64 {
    text.chars().map(advance).sum::<f64>().max(text.chars().map(em).sum()) * text_size
}

fn split_name(text: &str) -> Option<[&str; 2]> {
    let east_asian = text.chars().any(cjk);
    if (east_asian && text.chars().count() <= 6) || (!east_asian && text.chars().filter(|c| c.is_alphabetic()).count() <= 14) {
        return None;
    }

    wrap_pair(text)
}

fn wrap_pair(text: &str) -> Option<[&str; 2]> {
    let east_asian = text.chars().any(cjk);
    // Match whole suffixes before their shorter parts. Without a known
    // boundary a single row is safer than guessing where a word ends.
    let suffixes = [
        "火车站",
        "航站楼",
        "地铁站",
        "大道",
        "公园",
        "广场",
        "车站",
        "大街",
        "大桥",
        "机场",
        "医院",
        "大学",
        "中心",
        "站",
        "路",
        "街",
        "桥",
    ];
    let middle = text_width(text, 1.) * 0.5;
    // A compound place name can wrap before a complete suffix. Keep
    // both slices intact, without inserting a hyphen into the name.
    let compound = ["straße", "platz", "brücke", "damm", "allee", "bahnhof", "garten", "markt", "kirche"];
    let compound_break = if !east_asian && !text.contains(char::is_whitespace) && text.chars().count() >= 11 {
        compound.iter().find_map(|s| text.strip_suffix(s).map(str::len))
    } else {
        None
    };
    let mut best = None;
    let mut difference = f64::INFINITY;
    let mut before = 0.;
    let mut protected = 0;
    let mut previous = ' ';
    for (i, c) in text.char_indices() {
        let mut boundary = compound_break == Some(i)
            || c.is_whitespace()
            || matches!(c, '〈' | '（' | '(')
            || matches!(previous, '-' | '‐' | '–' | '·' | '・');
        if east_asian && i >= protected {
            if let Some(suffix) = suffixes.iter().find(|&&s| text[i..].starts_with(s)) {
                protected = i + suffix.len();
                boundary = true;
            }
        }
        if boundary && i > 0 && (before - middle).abs() < difference {
            let (a, b) = text.split_at(i);
            let rows = [a.trim_end(), b.trim_start()];
            if rows.iter().all(|s| !s.is_empty()) {
                difference = (before - middle).abs();
                best = Some(rows);
            }
        }
        before += advance(c);
        previous = c;
    }
    best
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn normal([x, y]: Point) -> Point {
    [-y, x]
}
fn offset(p: Point, [x, y]: Point, u: f64, v: f64) -> Point {
    [p[0] + u * x - v * y, p[1] + u * y + v * x]
}
fn unit([x, y]: Point) -> Option<Point> {
    let len = x.hypot(y);
    (len.is_finite() && len > 1e-9).then_some([x / len, y / len])
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    center: Point,
    axis: Point,
    half: Point,
}

impl Rect {
    fn distance2(self, p: Point) -> f64 {
        let d = sub(p, self.center);
        let x = (dot(d, self.axis).abs() - self.half[0]).max(0.);
        let y = (dot(d, normal(self.axis)).abs() - self.half[1]).max(0.);
        x * x + y * y
    }

    fn extent(self, dir: Point) -> f64 {
        self.half[0] * dot(self.axis, dir).abs() + self.half[1] * dot(normal(self.axis), dir).abs()
    }

    fn overlaps(self, b: Self) -> bool {
        let d = sub(self.center, b.center);
        // Most candidates are far apart, even along the same line.
        let reach = self.half[0] + self.half[1] + b.half[0] + b.half[1] + 2. * PAD;
        if d[0].abs() > reach || d[1].abs() > reach {
            return false;
        }
        [self.axis, normal(self.axis), b.axis, normal(b.axis)]
            .into_iter()
            .all(|v| dot(d, v).abs() <= self.extent(v) + b.extent(v) + 2. * PAD)
    }

    // Test a track against the convex hull of the name and its station.
    // This protects even the far end of a name, not just the nearest corner.
    fn hits(self, stroke: &Stroke, from: Point) -> bool {
        let a = sub(stroke.a, self.center);
        let b = sub(stroke.b, self.center);
        let origin = sub(from, self.center);
        let separates = |dir| {
            let radius = self.extent(dir);
            let q = dot(origin, dir);
            let (u, v) = (dot(a, dir), dot(b, dir));
            u.min(v) > radius.max(q) + stroke.radius + PAD || u.max(v) < (-radius).min(q) - stroke.radius - PAD
        };
        if separates(self.axis) || separates(normal(self.axis)) || separates(stroke.normal) {
            return false;
        }
        let [w, h] = self.half;
        for (u, v) in [(-w, -h), (-w, h), (w, -h), (w, h)] {
            let corner = offset(self.center, self.axis, u, v);
            if unit(normal(sub(corner, from))).is_some_and(separates) {
                return false;
            }
        }
        true
    }
}

struct Stroke {
    a: Point,
    b: Point,
    normal: Point,
    radius: f64,
    // Only the first and last segments actually leave a station. A later
    // bend of the same edge may still intervene between marker and text.
    ends: [Option<usize>; 2],
}

#[derive(Default)]
struct Obstacles {
    markers: Vec<(usize, Point)>,
    tracks: Vec<Stroke>,
}

impl Obstacles {
    fn new(graph: &Graph, routed: &Routed, order: &[Vec<usize>]) -> Self {
        let mut scene = Self::default();
        for (n, (node, &p)) in graph.nodes.iter().zip(&routed.at).enumerate() {
            if node.station.is_some() && p.into_iter().all(f64::is_finite) {
                scene.markers.push((n, p));
            }
        }
        for (i, path) in routed.paths.iter().enumerate() {
            let edge = graph.edges.get(i);
            let count = order.get(i).map_or(1, Vec::len).max(edge.map_or(1, |e| e.lines.len())).max(1);
            for (j, pair) in path.windows(2).enumerate() {
                let (a, b) = (pair[0], pair[1]);
                if !a.into_iter().chain(b).all(f64::is_finite) {
                    continue;
                }
                let ends = [edge.filter(|_| j == 0).map(|e| e.ends[0]), edge.filter(|_| j + 2 == path.len()).map(|e| e.ends[1])];
                scene.tracks.push(Stroke {
                    a,
                    b,
                    normal: unit(sub(b, a)).map(normal).unwrap_or(EAST),
                    radius: HALF_LINE * count as f64,
                    ends,
                });
            }
        }
        scene
    }
}

#[derive(Clone, Copy, Debug)]
struct Choice {
    rect: Rect,
    anchor: Anchor,
    rows: usize,
    cost: f64,
}

impl Choice {
    fn angle(self) -> f64 {
        if self.rect.axis == EAST {
            0.
        } else {
            -45.
        }
    }

    fn baseline(self, size: f64) -> Point {
        let x = match self.anchor {
            Anchor::Start => -self.rect.half[0],
            Anchor::End => self.rect.half[0],
            Anchor::Middle => 0.,
        };
        offset(self.rect.center, self.rect.axis, x, 0.85 * size - self.rect.half[1])
    }

    fn label(self, station: &Station, text: &str, size: f64) -> Label {
        let rows = match self.rows {
            2 => wrap_pair(text).map(|p| p.to_vec()),
            3 => wrap_three(text).map(|p| p.to_vec()),
            _ => None,
        };
        Label {
            station: station.id.clone(),
            text: rows.map_or_else(|| vec![text.to_owned()], |pair| pair.into_iter().map(str::to_owned).collect()),
            at: self.baseline(size),
            angle: self.angle(),
            anchor: self.anchor,
        }
    }
}

struct Typeset {
    half: Point,
    row_widths: [f64; 3],
    rows: usize,
}

// Only the rescue pass tries a third row. Bound the number of word
// boundaries examined even for an arbitrarily long input string.
fn wrap_three(text: &str) -> Option<[&str; 3]> {
    let [a, b] = wrap_pair(text)?;
    let breaks: Vec<_> = text.match_indices(char::is_whitespace).map(|(i, _)| i).take(10).collect();
    let mut best = None;
    let mut width = f64::INFINITY;
    for (k, &i) in breaks.iter().enumerate() {
        for &j in &breaks[k + 1..] {
            let lines = [&text[..i], text[i..j].trim(), text[j..].trim()];
            if lines.iter().all(|s| !s.is_empty()) {
                let w = lines.map(|s| text_width(s, 1.)).into_iter().fold(0., f64::max);
                if w < width {
                    width = w;
                    best = Some(lines);
                }
            }
        }
    }
    if best.is_some() {
        return best;
    }
    if text_width(a, 1.) > text_width(b, 1.) {
        let [x, y] = wrap_pair(a)?;
        Some([x, y, b])
    } else {
        let [x, y] = wrap_pair(b)?;
        Some([a, x, y])
    }
}

impl Typeset {
    fn new(rows: [&str; 3], size: f64) -> Self {
        let count = rows.iter().filter(|r| !r.is_empty()).count();
        let width = rows.into_iter().map(|s| text_width(s, size)).fold(0., f64::max);
        let height = 1.1 + LEADING * (count as f64 - 1.);
        Self {
            half: [width / 2., height * size / 2.],
            row_widths: rows.map(|s| s.chars().map(em).sum::<f64>() * size),
            rows: count,
        }
    }

    // A short second row leaves part of the bounding box empty. Measure
    // the distance to actual rows as well, using the report's tighter ink box.
    fn gap2(&self, choice: Choice, p: Point, size: f64) -> f64 {
        let axis = choice.rect.axis;
        let base = choice.baseline(size);
        let align = match choice.anchor {
            Anchor::Start => 0.5,
            Anchor::End => -0.5,
            Anchor::Middle => 0.,
        };
        let mut best = f64::INFINITY;
        for (i, &w) in self.row_widths.iter().enumerate().take(self.rows) {
            let center = offset(base, axis, align * w, (i as f64 * LEADING - 0.3) * size);
            best = best.min(Rect { center, axis, half: [w / 2., size / 2.] }.distance2(p));
        }
        best.max(choice.rect.distance2(p))
    }
}

// Record the last test reached by any position, so each omitted station
// has a single reason even when different positions failed different tests.
#[derive(Clone, Copy, Debug, Default, PartialOrd, Ord, PartialEq, Eq)]
enum Stage {
    #[default]
    Clearance,
    Visibility,
    Distance,
    Labels,
    Alignment,
}

#[derive(Default)]
struct Positions {
    choices: Vec<Choice>,
    stage: Stage,
}

// For a fixed label size and angle, all candidate centres see the
// same projected stroke intervals. Expand each by the text half-width
// along that axis once, then test offsets in the local text coordinates.
struct Blocked {
    x: Point,
    y: Point,
    across: Point,
    direction: Point,
}

impl Blocked {
    fn new(rect: Rect, stroke: &Stroke) -> Self {
        let [u, v] = [rect.axis, normal(rect.axis)];
        let interval = |axis| {
            let a = dot(sub(stroke.a, rect.center), axis);
            let b = dot(sub(stroke.b, rect.center), axis);
            let r = rect.extent(axis) + stroke.radius + PAD;
            [a.min(b) - r, a.max(b) + r]
        };
        Self {
            x: interval(u),
            y: interval(v),
            across: interval(stroke.normal),
            direction: [dot(u, stroke.normal), dot(v, stroke.normal)],
        }
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        let within = |v, [lo, hi]: Point| lo <= v && v <= hi;
        within(x, self.x) && within(y, self.y) && within(dot([x, y], self.direction), self.across)
    }
}

struct Nearby<'a> {
    markers: Vec<Point>,
    tracks: Vec<&'a Stroke>,
}

impl Nearby<'_> {
    fn check(&self, n: usize, at: Point, choice: Choice, gap2: f64) -> Stage {
        let rect = choice.rect;
        if !rect.center.into_iter().all(f64::is_finite) || !gap2.is_finite() || rect.distance2(at) <= (MARKER + PAD).powi(2) {
            return Stage::Clearance;
        }
        let mut stage = Stage::Labels;
        for &p in &self.markers {
            let d2 = rect.distance2(p);
            if d2 <= (MARKER + PAD).powi(2) {
                return Stage::Clearance;
            }
            if d2 < 4. * gap2 {
                stage = stage.min(Stage::Distance);
                // Distance to a convex box cannot increase along a ray
                // from the station to the box. Any intervening marker is
                // therefore within gap + MARKER, at most twice the gap.
                let marker = Stroke { a: p, b: p, normal: EAST, radius: MARKER, ends: [None; 2] };
                if rect.hits(&marker, at) {
                    stage = Stage::Visibility;
                }
            }
        }
        if self.tracks.iter().any(|s| !s.ends.contains(&Some(n)) && rect.hits(s, at)) {
            return Stage::Visibility;
        }
        stage
    }
}

fn positions(n: usize, at: Point, text: &str, size: f64, scene: &Obstacles, rescue: bool) -> Positions {
    let mut out = Positions::default();
    let single = Typeset::new([text, "", ""], size);
    let wrapped = (if rescue { wrap_pair(text) } else { split_name(text) }).map(|[a, b]| Typeset::new([a, b, ""], size));
    let triple = if rescue { wrap_three(text).map(|rows| Typeset::new(rows, size)) } else { None };
    let gap = scene.tracks.iter().filter(|s| s.ends.contains(&Some(n))).map(|s| s.radius).fold(MARKER, f64::max) + 1.2 * PAD;
    // Include stations beyond the text itself: the distance test looks
    // twice as far as the gap, which can grow for unequal rows.
    // The extended search moves the near corner by at most
    // hypot(1.05, 0.56) cells. Keep the ordinary search local.
    let margin = if rescue { 1.3 } else { 0.5 };
    let height = triple.as_ref().or(wrapped.as_ref()).unwrap_or(&single).half[1] * 2.;
    let extent = 2. * single.half[0] + height + gap + margin;
    let ink_inset = (single.half[0] - single.row_widths[0] / 2.) + size * 0.05;
    let reach = if wrapped.is_some() { 3. * extent } else { extent + 2. * (gap + margin + ink_inset) };
    if !reach.is_finite() || single.half[0] <= 0. {
        return out;
    }
    let near =
        |a: Point, b: Point, extra: f64| (0..2).all(|i| a[i].min(b[i]) <= at[i] + extra && a[i].max(b[i]) >= at[i] - extra);
    let mut nearby = Nearby {
        markers: scene.markers.iter().filter_map(|&(m, p)| (m != n && near(p, p, reach)).then_some(p)).collect(),
        tracks: scene.tracks.iter().filter(|s| near(s.a, s.b, extent + s.radius + PAD)).collect(),
    };
    // A failed candidate usually hits an incident or nearby track.
    // Check those first during the much wider rescue search.
    if rescue {
        nearby.tracks.sort_unstable_by(|a, b| {
            let distance = |s: &Stroke| {
                let mut d = 0.;
                for (k, &v) in at.iter().enumerate() {
                    let gap = (v - s.a[k].max(s.b[k])).max(s.a[k].min(s.b[k]) - v).max(0.);
                    d += gap * gap;
                }
                d
            };
            distance(a).total_cmp(&distance(b))
        });
    }
    for layout in std::iter::once(single).chain(wrapped).chain(triple) {
        let [w, h] = layout.half;
        for axis in [EAST, UPHILL] {
            let rect = Rect { center: at, axis, half: layout.half };
            let blocked: Vec<_> = nearby.tracks.iter().map(|s| Blocked::new(rect, s)).collect();
            let mut offer = |dx: f64, dy: f64, anchor: Anchor, penalty: f64| {
                if blocked.iter().any(|b| b.contains(dx, dy)) {
                    return 0;
                }
                let rect = Rect { center: offset(at, axis, dx, dy), axis, half: layout.half };
                let mut c = Choice { rect, anchor, rows: layout.rows, cost: penalty };
                let gap2 = layout.gap2(c, at, size);
                let stage = nearby.check(n, at, c, gap2);
                out.stage = out.stage.max(stage);
                if stage == Stage::Labels {
                    c.cost += 4. * gap2.sqrt() + (layout.rows - 1) as f64;
                    out.choices.push(c);
                }
                usize::from(stage == Stage::Labels)
            };
            for sign in [1., -1.] {
                let end = if sign > 0. { Anchor::Start } else { Anchor::End };
                let mut count = 0;
                // Slide along an edge without moving the nearest letter
                // away from the marker. This also clears diagonal tracks.
                for t in [0., -0.5, 0.5, -1., 1., -0.75, 0.75, -0.25, 0.25] {
                    count += offer(sign * (w + gap), t * h, end, 0.4 * t.abs());
                    count += offer(t * w, sign * (h + gap), Anchor::Middle, 0.65 * t.abs());
                }
                for side in [-1., 1.] {
                    for [u, v] in [[FRAC_1_SQRT_2; 2], [0.4, 0.92], [0.92, 0.4]] {
                        count += offer(sign * (w + u * gap), side * (h + v * gap), end, 0.8);
                    }
                }
                // A fork can leave a narrow wedge between adjacent rays.
                // Sample the near corner just outside single and double
                // tracks, then across the mouth of a 45-degree sector.
                if rescue {
                    for side in [-1., 1.] {
                        for u in [0.095, 0.175, 0.24, 0.32, 0.42, 0.5, 0.56, 0.65, 0.74, 0.82, 0.94, 1.05] {
                            for v in [0.095, 0.15, 0.175, 0.22, 0.28, 0.36, 0.44, 0.56] {
                                offer(sign * (w + u), side * (h + v), end, 1.);
                            }
                        }
                    }
                }
                // A small increase in clearance can get past a bend. Keep
                // the extra search local to the most constrained directions.
                if count < 3 {
                    for extra in [0.03, 0.12, 0.32] {
                        let d = gap + extra;
                        for t in [0., -0.5, 0.5, -1., 1.] {
                            offer(sign * (w + d), t * h, end, 1.);
                            offer(t * w, sign * (h + d), Anchor::Middle, 1.);
                        }
                    }
                }
            }
        }
    }
    out.choices.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    out
}

#[derive(Debug)]
struct Run {
    axis: Point,
    nodes: Vec<usize>,
}

fn interchanges(graph: &Graph, count: usize) -> Vec<bool> {
    let mut transfer: Vec<_> =
        graph.nodes.iter().take(count).map(|node| node.station.is_some() && node.lines.len() > 1).collect();
    for &n in graph.links.iter().flatten() {
        if let Some(flag) = transfer.get_mut(n) {
            *flag = true;
        }
    }
    transfer
}

// Join straight hops by direction at each node. Crossings transmit both
// directions independently and a ring has no special first or last edge.
fn runs(graph: &Graph, routed: &Routed) -> Vec<Run> {
    let count = graph.nodes.len().min(routed.at.len());
    // A transfer can use a different angle or side from either row.
    let interchange = interchanges(graph, count);
    let mut groups = Vec::new();
    for axis in [EAST, [0., 1.], UPHILL, normal(UPHILL)] {
        let mut links = vec![Vec::new(); count];
        let mut touches = vec![false; count];
        for (e, path) in graph.edges.iter().zip(&routed.paths) {
            let [a, b] = e.ends;
            if a >= count || b >= count || a == b {
                continue;
            }
            let mut dirs = path.windows(2).filter_map(|p| unit(sub(p[1], p[0])));
            let Some(first) = dirs.next() else { continue };
            let aligned = |d| dot(d, normal(axis)).abs() < 1e-7;
            let mut straight = aligned(first);
            touches[a] |= straight;
            let mut last = first;
            for d in dirs {
                straight &= aligned(d) && dot(d, first) > 0.;
                last = d;
            }
            touches[b] |= aligned(last);
            if straight && !interchange[a] && !interchange[b] {
                links[a].push(b);
                links[b].push(a);
            }
        }
        for start in 0..count {
            if !touches[start] {
                continue;
            }
            let mut stack = vec![start];
            let mut nodes = Vec::new();
            while let Some(n) = stack.pop() {
                if !std::mem::take(&mut touches[n]) {
                    continue;
                }
                stack.extend(links[n].iter().copied());
                if graph.nodes[n].station.is_some() {
                    nodes.push(n);
                }
            }
            nodes.sort_by(|&a, &b| dot(routed.at[a], axis).total_cmp(&dot(routed.at[b], axis)));
            // Two lines may meet on the same axis at a crossing without
            // sharing a service. Their names need not follow each other.
            for section in nodes.chunk_by(|&a, &b| {
                let (u, v) = (&graph.nodes[a].lines, &graph.nodes[b].lines);
                u.is_empty() || v.is_empty() || u.iter().any(|l| v.contains(l))
            }) {
                groups.push(Run { axis, nodes: section.to_vec() });
            }
        }
    }
    // A bend may belong to several runs. Give it to the
    // horizontal row first, then favour the longest remaining run.
    groups.sort_by_key(|g| (g.axis != EAST || g.nodes.len() < 2, Reverse(g.nodes.len())));
    let mut taken = vec![false; count];
    for group in &mut groups {
        group.nodes.retain(|&n| !std::mem::replace(&mut taken[n], true));
    }
    groups.retain(|g| !g.nodes.is_empty());
    for (n, used) in taken.into_iter().enumerate() {
        if !used && graph.nodes[n].station.is_some() {
            groups.push(Run { axis: EAST, nodes: vec![n] });
        }
    }
    groups
}

fn side(axis: Point, at: Point, c: Choice) -> bool {
    dot(normal(axis), sub(c.rect.center, at)) < 0.
}

// Compare changes before cosmetic costs. Otherwise a single change could
// look cheaper than tilting a long row of evenly spaced names together.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Score {
    conflicts: usize,
    turns: usize,
    flips: usize,
    tilted: usize,
    cost: u64,
}

impl Score {
    fn append(mut self, run: &Run, a: (Point, Choice), b: (Point, Choice)) -> Self {
        self.turns += usize::from(a.1.rect.axis != b.1.rect.axis);
        self.flips += usize::from(side(run.axis, a.0, a.1) != side(run.axis, b.0, b.1));
        self.cost = self.cost.saturating_add(u64::from(a.1.anchor != b.1.anchor) * 50);
        self
    }
}

// Keep the cheapest path to each possible last name. A horizontal name
// can slide to make room for a neighbour before the whole run tilts.
fn plan(run: &Run, at: &[Point], lists: &mut [Positions]) {
    let nodes: Vec<_> = run.nodes.iter().copied().filter(|&n| !lists[n].choices.is_empty()).collect();
    let mut costs = Vec::<Score>::new();
    let mut trace = Vec::new();
    for (i, &n) in nodes.iter().enumerate() {
        let mut next = Vec::new();
        let mut prev = Vec::new();
        // A transition can only add cost. Stop at the first path that
        // already costs more than the best transition found so far.
        let mut ranked: Vec<_> = (0..costs.len()).collect();
        ranked.sort_unstable_by_key(|&i| (costs[i], i));
        for &c in &lists[n].choices {
            let mut best = Score::default();
            let mut parent = 0;
            if i > 0 {
                let m = nodes[i - 1];
                best.conflicts = usize::MAX;
                for &k in &ranked {
                    let cost = costs[k];
                    if cost > best {
                        break;
                    }
                    let p = lists[m].choices[k];
                    let mut score = cost.append(run, (at[m], p), (at[n], c));
                    if (score, k) < (best, parent) && p.rect.overlaps(c.rect) {
                        score.conflicts += 1;
                    }
                    if (score, k) < (best, parent) {
                        best = score;
                        parent = k;
                    }
                }
            }
            best.tilted += usize::from(c.rect.axis != EAST);
            best.cost = best.cost.saturating_add((c.cost * 100.) as u64);
            next.push(best);
            prev.push(parent);
        }
        costs = next;
        trace.push(prev);
    }
    let Some(mut k) = (0..costs.len()).min_by_key(|&i| costs[i]) else { return };
    for (&n, parents) in nodes.iter().zip(trace).rev() {
        let list = &mut lists[n].choices;
        let chosen = list[k];
        list.swap(0, k);
        k = parents[k];
        list[1..].sort_by_key(|&c| {
            let mut score = Score::default().append(run, (at[n], chosen), (at[n], c));
            score.cost = score.cost.saturating_add((c.cost * 100.) as u64);
            score
        });
    }
}

fn assign(lists: &[Positions], transfer: &[bool]) -> Vec<Option<Choice>> {
    let mut order: Vec<_> = (0..lists.len()).filter(|&n| !lists[n].choices.is_empty()).collect();
    order.sort_by_key(|&n| (!transfer[n], lists[n].choices.len()));
    let mut picked = vec![None::<Choice>; lists.len()];
    for &n in &order {
        let list = &lists[n].choices;
        if let Some(&c) = list.iter().find(|c| picked.iter().flatten().all(|q| !c.rect.overlaps(q.rect))) {
            picked[n] = Some(c);
            continue;
        }
        let close: Vec<_> = picked.iter().enumerate().filter_map(|(m, &p)| p.map(|q| (m, q))).collect();
        // Move an earlier name only if both names will fit. In particular
        // an ordinary stop cannot evict a transfer.
        'retry: for &c in list {
            let mut blockers = close.iter().filter(|(_, q)| c.rect.overlaps(q.rect));
            if let (Some(&(m, _)), None) = (blockers.next(), blockers.next()) {
                for &other in &lists[m].choices {
                    if !other.rect.overlaps(c.rect) && close.iter().all(|&(j, p)| j == m || !p.rect.overlaps(other.rect)) {
                        picked[m] = Some(other);
                        picked[n] = Some(c);
                        break 'retry;
                    }
                }
            }
        }
    }
    picked
}

// Another line may take a position that was free during planning. Refit
// the affected run with all outside names fixed. Compare the four
// uniform styles before asking for more space on the next pass.
fn refit(run: &Run, at: &[Point], lists: &mut [Positions], picked: &mut [Option<Choice>], transfer: &[bool]) {
    if run.nodes.len() < 2 {
        return;
    }
    let mut styles = run.nodes.iter().filter_map(|&n| picked[n].map(|c| (c.rect.axis, side(run.axis, at[n], c))));
    let Some(first) = styles.next() else { return };
    if styles.all(|s| s == first) && run.nodes.iter().all(|&n| picked[n].is_some() || lists[n].choices.is_empty()) {
        return;
    }

    let mut best: Vec<_> = run.nodes.iter().map(|&n| picked[n].take()).collect();
    let local = Run { axis: run.axis, nodes: (0..run.nodes.len()).collect() };
    let points: Vec<_> = run.nodes.iter().map(|&n| at[n]).collect();
    let priority: Vec<_> = run.nodes.iter().map(|&n| transfer[n]).collect();
    let available: Vec<Vec<_>> = run
        .nodes
        .iter()
        .map(|&n| {
            let list = &lists[n].choices;
            let reach = list
                .iter()
                .map(|c| {
                    let [x, y] = sub(c.rect.center, at[n]);
                    x.abs().max(y.abs()) + c.rect.half[0] + c.rect.half[1] + 2. * PAD
                })
                .fold(0., f64::max);
            let near: Vec<_> = picked.iter().flatten().filter(|p| p.rect.distance2(at[n]) <= 2. * reach * reach).collect();
            list.iter().copied().filter(|c| near.iter().all(|p| !p.rect.overlaps(c.rect))).collect()
        })
        .collect();
    let rank = |path: &[Option<Choice>]| {
        let mut score = Score::default();
        let mut last = None;
        let mut lost = 0;
        let mut missing = 0;
        for (&n, &candidate) in run.nodes.iter().zip(path) {
            if let Some(c) = candidate {
                if let Some(p) = last {
                    score = score.append(run, p, (at[n], c));
                }
                score.tilted += usize::from(c.rect.axis != EAST);
                last = Some((at[n], c));
            } else {
                lost += usize::from(transfer[n]);
                missing += 1;
            }
        }
        (score.turns != 0 || score.flips != 0, lost, missing, score)
    };
    let mut best_rank = rank(&best);
    for axis in [EAST, UPHILL] {
        for left in [true, false] {
            let mut free: Vec<_> = available
                .iter()
                .zip(&points)
                .map(|(all, &p)| Positions {
                    choices: all.iter().copied().filter(|&c| c.rect.axis == axis && side(run.axis, p, c) == left).collect(),
                    stage: Stage::Labels,
                })
                .collect();
            plan(&local, &points, &mut free);
            let path = assign(&free, &priority);
            let score = rank(&path);
            if score < best_rank {
                best_rank = score;
                best = path;
            }
        }
    }
    let style = run.nodes.iter().zip(&best).find_map(|(&n, &choice)| choice.map(|c| (c.rect.axis, side(run.axis, at[n], c))));
    for ((&n, c), free) in run.nodes.iter().zip(best).zip(available) {
        picked[n] = c;
        if c.is_none() && !free.is_empty() && free.iter().all(|&c| Some((c.rect.axis, side(run.axis, at[n], c))) != style) {
            lists[n].stage = Stage::Alignment;
        }
    }
}

fn layout(
    network: &Network,
    graph: &Graph,
    routed: &Routed,
    order: &[Vec<usize>],
    options: &Options,
    mut missed: impl FnMut(usize, Stage),
) -> Vec<Label> {
    let size = options.text_size;
    if size <= 0. || !size.is_finite() {
        return Vec::new();
    }
    let scene = Obstacles::new(graph, routed, order);
    let count = graph.nodes.len().min(routed.at.len());
    let walks: BTreeSet<_> = network.links.iter().flatten().collect();
    let mut transfer = interchanges(graph, count);
    let mut lists: Vec<_> = (0..count).map(|_| Positions::default()).collect();
    let mut names = vec![None; count];
    for &(n, p) in &scene.markers {
        let node = &graph.nodes[n];
        let Some(station) = node.station.and_then(|s| network.stations.get(s)) else { continue };
        transfer[n] |= walks.contains(&station.id);
        let text = name(station, &options.language).trim();
        if !text.is_empty() {
            names[n] = Some((station, text));
            lists[n] = positions(n, p, text, size, &scene, false);
        }
    }
    let groups = runs(graph, routed);
    for run in &groups {
        plan(run, &routed.at, &mut lists);
    }
    let mut picked = assign(&lists, &transfer);
    for run in &groups {
        refit(run, &routed.at, &mut lists, &mut picked, &transfer);
    }
    // The wider search is costly on long rows. Reserve it for the
    // few names still missing, then reconsider their neighbours.
    for run in &groups {
        let mut changed = false;
        for &n in &run.nodes {
            let Some((_, text)) = names[n] else { continue };
            if picked[n].is_none() {
                let mut list = positions(n, routed.at[n], text, size, &scene, true);
                if list.choices.len() > lists[n].choices.len() {
                    // Planning compares pairs of adjacent choices. Limit
                    // the cost of a row of tightly packed names.
                    list.choices.truncate(180);
                    lists[n] = list;
                    changed = true;
                }
            }
        }
        if changed {
            for &n in &run.nodes {
                if picked[n].is_none() {
                    picked[n] =
                        lists[n].choices.iter().find(|c| picked.iter().flatten().all(|p| !p.rect.overlaps(c.rect))).copied();
                }
            }
            refit(run, &routed.at, &mut lists, &mut picked, &transfer);
        }
    }
    picked
        .into_iter()
        .enumerate()
        .filter_map(|(n, c)| {
            let (station, text) = names[n]?;
            if c.is_none() {
                missed(n, lists[n].stage);
            }
            Some(c?.label(station, text, size))
        })
        .collect()
}

// The retry loop compares sorted node indices, including when platforms
// have merged or stations use translated names.
pub(crate) fn place_with_missing(
    network: &Network,
    graph: &Graph,
    routed: &Routed,
    order: &[Vec<usize>],
    options: &Options,
) -> (Vec<Label>, Vec<usize>) {
    let mut missing = Vec::new();
    let labels = layout(network, graph, routed, order, options, |n, _| missing.push(n));
    (labels, missing)
}

/// Place transfer names first, returning the accepted labels in graph order.
/// Omit a name if no clear, unambiguous position survives.
pub fn place(network: &Network, graph: &Graph, routed: &Routed, order: &[Vec<usize>], options: &Options) -> Vec<Label> {
    layout(network, graph, routed, order, options, |_, _| {})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph,
        model::{Line, Map, MapStation, Track},
        order, quality, route, shape,
    };
    use std::time::Instant;

    // Reconstruct the four corners from the public result. This check uses
    // segment distances and edge crossings, independent of the layout's projections.
    type Polygon = [Point; 4];

    fn corners(label: &Label, size: f64) -> Polygon {
        let width = label.text.iter().map(|s| text_width(s, size)).fold(0., f64::max);
        let x = match label.anchor {
            Anchor::Start => 0.,
            Anchor::End => -width,
            Anchor::Middle => -0.5 * width,
        };
        let top = -0.85 * size;
        let bottom = (0.25 + 1.15 * label.text.len().saturating_sub(1) as f64) * size;
        let (s, c) = label.angle.to_radians().sin_cos();
        [[x, top], [x + width, top], [x + width, bottom], [x, bottom]]
            .map(|[u, v]| [label.at[0] + u * c - v * s, label.at[1] + u * s + v * c])
    }

    fn edges(poly: &Polygon) -> impl Iterator<Item = (Point, Point)> + '_ {
        (0..4).map(|i| (poly[i], poly[(i + 1) % 4]))
    }

    fn cross(a: Point, b: Point, p: Point) -> f64 {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    }

    fn distance(p: Point, a: Point, b: Point) -> f64 {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (x, y) = (p[0] - a[0], p[1] - a[1]);
        let t = ((x * dx + y * dy) / (dx * dx + dy * dy).max(f64::MIN_POSITIVE)).clamp(0., 1.);
        (x - t * dx).hypot(y - t * dy)
    }

    fn touches(poly: &Polygon, a: Point, b: Point, radius: f64) -> bool {
        if (0..2)
            .any(|i| poly.iter().all(|q| q[i] < a[i].min(b[i]) - radius) || poly.iter().all(|q| q[i] > a[i].max(b[i]) + radius))
        {
            return false;
        }
        edges(poly).all(|(p, q)| cross(p, q, a) >= 0.)
            || edges(poly).any(|(p, q)| {
                (cross(a, b, p) * cross(a, b, q) < 0. && cross(p, q, a) * cross(p, q, b) < 0.)
                    || distance(p, a, b) <= radius
                    || distance(a, p, q) <= radius
                    || distance(b, p, q) <= radius
            })
    }

    /// Count affected labels, including both parties to a label-label collision.
    fn collisions(map: &Map, size: f64) -> usize {
        let boxes: Vec<_> = map.labels.iter().map(|l| corners(l, size)).collect();
        let mut hits = vec![false; boxes.len()];
        for (i, poly) in boxes.iter().enumerate() {
            hits[i] |= map.stations.iter().any(|s| touches(poly, s.at, s.at, 0.2))
                || map.tracks.iter().any(|t| t.points.windows(2).any(|w| touches(poly, w[0], w[1], 0.08 * t.lines.len() as f64)));
            for (j, other) in boxes[..i].iter().enumerate() {
                if edges(other).any(|(a, b)| touches(poly, a, b, 1e-9)) || touches(other, poly[0], poly[0], 1e-9) {
                    hits[i] = true;
                    hits[j] = true;
                }
            }
        }
        hits.into_iter().filter(|&hit| hit).count()
    }

    #[test]
    fn checker_detects_all_three_kinds_of_overlap() {
        let label = Label { text: vec!["中".into()], ..Label::default() };
        let mut map = Map { labels: vec![label.clone()], ..Map::default() };
        map.tracks.push(Track { points: vec![[-1., 0.38], [2., 0.38]], lines: vec![0] });
        assert_eq!(collisions(&map, 1.), 0);
        map.tracks[0].lines.push(1);
        assert_eq!(collisions(&map, 1.), 1);
        map.tracks.clear();
        map.stations.push(MapStation { at: [1.15, 0.], ..MapStation::default() });
        assert_eq!(collisions(&map, 1.), 1);
        map.stations.clear();
        map.labels.push(Label { angle: 45., at: [0.4, -0.1], ..label });
        assert_eq!(collisions(&map, 1.), 2);
    }

    fn check_ownership(city: &str, map: &Map, size: f64) {
        for label in &map.labels {
            let own = map.stations.iter().find(|s| s.id == label.station).unwrap();
            let box_corners = corners(label, size);
            let gap = |p| edges(&box_corners).map(|(a, b)| distance(p, a, b)).fold(f64::INFINITY, f64::min);
            let d = gap(own.at);
            assert!(matches!(label.angle, 0. | -45.), "{city} {:?}", label.text);
            // Check the four triangles swept from the marker to the box
            // edges. This uses segment intersection and Euclidean distance,
            // independently of the separating axes used during placement.
            let blocked = |a: Point, b: Point, radius: f64| {
                edges(&box_corners).any(|(p, q)| {
                    if cross(own.at, p, q) >= 0. {
                        return false;
                    }
                    touches(&[own.at, q, p, own.at], a, b, radius)
                })
            };
            for other in map.stations.iter().filter(|s| s.id != own.id) {
                assert!(gap(other.at) + 1e-9 >= 2. * d, "{city} {:?}: own {d}, other {}", label.text, gap(other.at));
                assert!(!blocked(other.at, other.at, 0.2), "{city} {:?} hidden by a stop", label.text);
            }
            for t in &map.tracks {
                for w in t.points.windows(2) {
                    if !w.contains(&own.at) {
                        assert!(!blocked(w[0], w[1], 0.08 * t.lines.len() as f64), "{city} {:?} hidden by track", label.text);
                    }
                }
            }
        }
    }

    fn measure(city: &str, net: &Network, graph: &Graph, routed: &Routed, order: &[Vec<usize>]) -> Map {
        let options = Options::default();
        let mut reasons = [0; 5];
        let start = Instant::now();
        let labels = layout(net, graph, routed, order, &options, |_, stage| reasons[stage as usize] += 1);
        let elapsed = start.elapsed();
        let map = Map::assemble(net, graph, routed, order, labels);
        let report = quality::measure(graph, &map);
        let horizontal = map.labels.iter().filter(|l| l.angle == 0.).count();
        let hits = collisions(&map, options.text_size);
        println!("{city} stations={} placed={} horizontal={horizontal} missing={} [clearance,visibility,distance,labels,alignment]={reasons:?} overlaps={hits} ms={:.2}",
            report.stations,report.labelled,report.stations-report.labelled,elapsed.as_secs_f64()*1000.);
        assert_eq!(hits, 0, "{city}");
        assert_eq!((report.label_label_overlaps, report.label_marker_overlaps, report.label_track_overlaps), (0, 0, 0), "{city}");
        assert!(report.labelled > 0, "{city}");
        assert_eq!(report.labelled, map.labels.iter().map(|l| &l.station).collect::<BTreeSet<_>>().len());
        assert_eq!(report.stations, report.labelled + reasons.iter().sum::<usize>());
        map
    }

    #[test]
    fn example_networks_check_every_label() {
        for city in ["berlin", "chengdu", "guangzhou", "london", "paris", "tiny", "tokyo", "vienna"] {
            let path = format!("../../examples/{city}.json");
            let bytes = match std::fs::read(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                result => result.unwrap(),
            };
            let net: Network = serde_json::from_slice(&bytes).unwrap();
            let graph = graph::build(&net).unwrap();
            let mut options = Options::default();
            let route = |opts: &Options| route::lay_out(&graph, &shape::plan(&graph, opts), opts);
            // Guangzhou currently has no default routing. Retry the same
            // network at a different spread so every station is exercised.
            let routed = route(&options).unwrap_or_else(|err| {
                assert_eq!(err, crate::Error::NoLayout);
                options.spread = 0.5;
                println!("{city} NoLayout at default spread, retrying spread={}", options.spread);
                route(&options).unwrap()
            });
            let order = order::bundle(&graph, &routed);
            let map = measure(city, &net, &graph, &routed, &order);
            check_ownership(city, &map, options.text_size);
            let mut varied = [0; 4];
            for g in runs(&graph, &routed) {
                let styles = g
                    .nodes
                    .iter()
                    .filter_map(|&n| {
                        let station = graph.nodes[n].station?;
                        let l = map.labels.iter().find(|l| l.station == net.stations[station].id)?;
                        let poly = corners(l, options.text_size);
                        let center = std::array::from_fn(|i| (poly[0][i] + poly[2][i]) / 2.);
                        Some((l.angle, dot(sub(center, routed.at[n]), normal(g.axis)) < 0.))
                    })
                    .collect::<Vec<_>>();
                if styles.len() > 1 {
                    varied[0] += 1;
                    if styles.iter().any(|s| s.0 != styles[0].0) {
                        varied[1] += 1;
                        if g.axis == EAST {
                            varied[2] += 1;
                        }
                    }
                    if styles.iter().any(|s| s.1 != styles[0].1) {
                        varied[3] += 1;
                    }
                }
            }
            assert_eq!(varied[2], 0, "{city} has mixed angles on horizontal track");
            println!("{city} runs [total, angle changes, horizontal angle changes, side changes]={varied:?}");
            for name in ["锦城广场东", "Stephansplatz"] {
                if let Some(station) = net.stations.iter().find(|s| s.name == name) {
                    println!("{city} {name} placed={}", map.labels.iter().any(|l| l.station == station.id));
                }
            }
        }
    }

    fn straight_paths(graph: &Graph, at: Vec<Point>) -> Routed {
        let paths = graph.edges.iter().map(|e| e.ends.map(|n| at[n]).to_vec()).collect();
        Routed { at, paths }
    }

    fn grid(rows: usize, columns: usize) -> (Network, Graph, Routed) {
        let mut net = Network::default();
        let mut at = Vec::new();
        for y in 0..rows {
            let mut path = Vec::new();
            for x in 0..columns {
                let id = at.len().to_string();
                path.push(id.clone());
                net.stations.push(Station { id, name: "Central Park".into(), ..Station::default() });
                at.push([x as f64, 4. * y as f64]);
            }
            net.lines.push(Line { id: y.to_string(), paths: vec![path], ..Line::default() });
        }
        let mut graph = Graph::default();
        for (n, &point) in at.iter().enumerate() {
            let line = n / columns;
            graph.nodes.push(graph::Node { station: Some(n), at: point, lines: vec![line] });
            if n % columns != 0 {
                graph.edges.push(graph::Edge { ends: [n - 1, n], lines: vec![line] });
            }
        }
        let routed = straight_paths(&graph, at);
        (net, graph, routed)
    }

    #[test]
    fn dense_horizontal_runs() {
        let (net, graph, routed) = grid(20, 20);
        let order: Vec<_> = graph.edges.iter().map(|e| e.lines.clone()).collect();
        let map = measure("grid", &net, &graph, &routed, &order);
        assert_eq!(map.labels.len(), 400);
        for row in map.labels.chunks(20) {
            assert!(row.iter().all(|l| l.angle == -45. && l.anchor == row[0].anchor));
        }
    }

    #[test]
    fn vertical_bundle_uses_horizontal_labels_in_the_requested_language() {
        let (mut net, mut graph, _) = grid(1, 6);
        for s in &mut net.stations {
            s.names.insert("zh".into(), "公园".into());
        }
        for edge in &mut graph.edges {
            edge.lines = vec![0, 1, 2, 3];
        }
        graph.nodes[2].station = None;
        let options = Options { text_size: 0.45, language: "zh".into(), ..Options::default() };
        let at: Vec<_> = (0..6).map(|i| [0., i as f64]).collect();
        let routed = straight_paths(&graph, at);
        let order: Vec<_> = graph.edges.iter().map(|e| e.lines.clone()).collect();
        let labels = place(&net, &graph, &routed, &order, &options);
        assert_eq!(labels.len(), 5);
        assert!(labels.iter().all(|l| l.text == ["公园"] && l.angle == 0. && l.anchor == labels[0].anchor));
        let map = Map::assemble(&net, &graph, &routed, &order, labels);
        assert_eq!(collisions(&map, options.text_size), 0);
    }

    #[test]
    fn bends_crossings_and_a_ring_seam() {
        let (_, mut graph, _) = grid(1, 6);
        graph.edges.push(graph::Edge { ends: [5, 0], lines: vec![0] });
        graph.nodes[1].station = None;
        let at = [[1., 0.], [2., 0.], [3., 0.], [3., 2.], [0., 2.], [0., 0.]];
        let mut routed = straight_paths(&graph, at.to_vec());
        routed.paths[2] = vec![at[2], [4., 1.], at[3]];
        let groups = runs(&graph, &routed);
        assert_eq!(groups[0].nodes, [5, 0, 2]);
        assert_eq!(groups.iter().map(|r| r.nodes.len()).sum::<usize>(), 5);
        assert!(!groups.iter().any(|r| r.nodes.contains(&2) && r.nodes.contains(&3)));
    }

    #[test]
    fn a_later_stop_can_change_the_preferred_side_of_an_earlier_one() {
        let (mut net, graph, mut routed) = grid(1, 5);
        for s in &mut net.stations {
            s.name = "A".into();
        }
        routed.paths.push(vec![[3.5, 0.45], [4.5, 0.45]]);
        let labels = place(&net, &graph, &routed, &[], &Options::default());
        assert_eq!(labels.len(), 5);
        assert!(labels.iter().all(|l| l.angle == 0. && l.at[1] < 0.));
    }

    #[test]
    fn a_clear_box_can_still_be_hidden_or_too_close_to_another_stop() {
        let track = Stroke { a: [0.36, -1.], b: [0.36, 1.], normal: EAST, radius: HALF_LINE, ends: [None; 2] };
        let c =
            Choice { rect: Rect { center: [1., 0.], axis: EAST, half: [0.25, 0.1] }, anchor: Anchor::Start, rows: 1, cost: 0. };
        let check = |tracks, markers| Nearby { tracks, markers }.check(0, [0., 0.], c, 0.75 * 0.75);
        assert_eq!(check(vec![&track], vec![]), Stage::Visibility);
        assert_eq!(check(vec![], vec![[0.4, 0.]]), Stage::Visibility);
        assert_eq!(check(vec![], vec![[0., 0.]]), Stage::Visibility);
        assert_eq!(check(vec![], vec![[2.74, 0.]]), Stage::Distance);
        assert_eq!(check(vec![], vec![[2.75, 0.]]), Stage::Labels);
    }

    #[test]
    fn a_single_tight_gap_tilts_the_whole_row() {
        let (mut net, graph, _) = grid(1, 7);
        for (i, s) in net.stations.iter_mut().enumerate() {
            s.name = if i == 3 { "Central Park" } else { "A" }.to_owned();
        }
        let roomy = straight_paths(&graph, (0..7).map(|n| [4. * n as f64, 0.]).collect());
        let tight = straight_paths(&graph, (0..7).map(|n| [n as f64, 0.]).collect());
        for (routed, angle) in [(roomy, 0.), (tight, -45.)] {
            let labels = place(&net, &graph, &routed, &[], &Options::default());
            assert_eq!(labels.len(), 7);
            assert!(labels.iter().all(|l| l.angle == angle && l.text.len() == 1));
            let top = corners(&labels[0], 0.3)[0][1] < 0.;
            assert!(labels.iter().all(|l| corners(l, 0.3).iter().all(|p| (p[1] < 0.) == top)));
        }
    }

    #[test]
    fn rerouting_a_conflict_preserves_priority() {
        let at =
            |x| Choice { rect: Rect { center: [x, 0.], half: [0.5, 0.2], axis: EAST }, anchor: Anchor::Start, rows: 1, cost: 0. };
        let positions = |choices| Positions { choices, stage: Stage::Labels };
        let lists = [positions(vec![at(0.)]), positions(vec![at(0.)]), positions(vec![at(1.), at(3.)])];
        let picked = assign(&lists, &[false, true, true]);
        assert!(picked[0].is_none());
        assert!(picked[1].is_some());
        assert_eq!(picked[2].unwrap().rect.center, [3., 0.]);
    }

    #[test]
    fn malformed_geometry_and_missing_nodes() {
        let (net, mut graph, mut routed) = grid(1, 3);
        graph.edges[0].ends[0] = usize::MAX;
        graph.nodes[1].station = Some(usize::MAX);
        routed.at.pop();
        routed.paths[1].clear();
        routed.at[0][0] = f64::NAN;
        assert!(place(&net, &graph, &routed, &[], &Options::default()).is_empty());
        for text_size in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(place(&net, &graph, &routed, &[], &Options { text_size, ..Options::default() }).is_empty());
        }
    }

    #[test]
    fn a_name_fits_between_eight_rays_without_losing_its_owner() {
        let (mut net, mut graph, _) = grid(1, 9);
        for station in &mut net.stations {
            station.name.clear();
        }
        net.stations[0].name = "大手町".into();
        graph.nodes[0].lines = vec![0, 1, 2, 3];
        for (i, edge) in graph.edges.iter_mut().enumerate() {
            edge.ends = [0, i + 1];
        }
        let mut at = vec![[0., 0.]];
        for axis in [EAST, UPHILL, normal(EAST), normal(UPHILL)] {
            for d in [-4., 4.] {
                at.push(offset([0., 0.], axis, d, 0.));
            }
        }
        let routed = straight_paths(&graph, at);
        let order: Vec<_> = graph.edges.iter().map(|e| e.lines.clone()).collect();
        let options = Options::default();
        let labels = place(&net, &graph, &routed, &order, &options);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].text, ["大手町"]);
        let map = Map::assemble(&net, &graph, &routed, &order, labels);
        assert_eq!(collisions(&map, options.text_size), 0);
        check_ownership("junction", &map, options.text_size);
    }

    #[test]
    fn a_transfer_separates_two_straight_runs() {
        let (_, mut graph, _) = grid(1, 5);
        graph.nodes[2].lines = vec![0, 1];
        let route = straight_paths(&graph, (0..5).map(|i| [i as f64, 0.]).collect());
        let rows: Vec<_> = runs(&graph, &route).into_iter().map(|r| r.nodes).collect();
        assert_eq!(rows, [vec![0, 1], vec![3, 4], vec![2]]);
    }

    #[test]
    fn tight_spaces_can_use_shorter_rows_without_changing_the_text() {
        assert_eq!(wrap_pair("Central Park"), Some(["Central", "Park"]));
        assert_eq!(wrap_pair("Alexanderplatz"), Some(["Alexander", "platz"]));
        assert_eq!(wrap_pair("二重橋前〈丸の内〉"), Some(["二重橋前", "〈丸の内〉"]));
        assert_eq!(wrap_pair("Waterloo"), None);
        assert_eq!(wrap_three("Grand Central Square"), Some(["Grand", "Central", "Square"]));
        assert_eq!(wrap_three("Central Park"), None);
    }

    #[test]
    fn widths_and_breaks() {
        assert_eq!(text_width("城駅역", 0.5), 1.5);
        assert!(text_width("iii ", 1.) < text_width("WWW", 1.));
        assert_eq!(text_width("e\u{301}", 1.), text_width("e", 1.));
        for short in ["Central Park", "Saint-Paul", "天河公园", "一二三四五路", "Abcdefg Hijklmn", "Waterloo"] {
            assert_eq!(split_name(short), None);
        }
        assert_eq!(split_name("Alexanderplatz West"), Some(["Alexanderplatz", "West"]));
        assert_eq!(split_name("Stadion-Hauptbahnhof"), Some(["Stadion-", "Hauptbahnhof"]));
        assert_eq!(split_name("一二三四五六站"), Some(["一二三四五六", "站"]));
        assert_eq!(split_name("一二三四五大道东"), Some(["一二三四五", "大道东"]));
        assert_eq!(split_name("一二三四五公园"), Some(["一二三四五", "公园"]));
        assert_eq!(split_name("一二三四五广场"), Some(["一二三四五", "广场"]));
        assert_eq!(split_name("一二三四五六七"), None);
    }
}
