//! Fit each name next to its marker before comparing positions along a straight track.
//! A missing name can be retried after spacing changes. A misleading name cannot.

pub use crate::text::text_width;
use crate::{
    continuation::Request,
    graph::Graph,
    math,
    model::{Anchor, Continuation, Label, Map, Network, Options, Point, Station},
    route::Routed,
    text::{advance, cjk, em, LEADING},
};
use std::{cmp::Reverse, collections::BTreeSet, f64::consts::FRAC_1_SQRT_2};

mod arrows;
mod attribution;
pub(crate) use attribution::Attribution;
mod enlarge;
pub(crate) use enlarge::{pinned, refit_larger};
mod exchange;
mod han;
mod transit;
pub(crate) use arrows::boxes as continuation_boxes;
pub(crate) use transit::restyle;
mod polish;
pub(crate) use polish::{bolden, clarify, fit_import, ink as row_ink, open_slots, polish};
mod wrap;
pub(crate) use wrap::{finalize_wraps, size_sheet, uniform};

pub(crate) const MARKER: f64 = 0.2;
pub(crate) const HALF_LINE: f64 = 0.08;
pub(crate) const PAD: f64 = 0.01;
const CLEARANCE: f64 = 1.2 * PAD;
const EAST: Point = [1., 0.];
const UPHILL: Point = [FRAC_1_SQRT_2, -FRAC_1_SQRT_2];

pub(crate) fn name<'a>(station: &'a Station, language: &str) -> &'a str {
    match station.names.get(language) {
        Some(text) if !language.is_empty() && !text.trim().is_empty() => text,
        _ => &station.name,
    }
}

fn split_name(text: &str) -> Option<[&str; 2]> {
    let east_asian = text.chars().any(cjk);
    if (east_asian && text.chars().count() <= 6) || (!east_asian && text.chars().filter(|c| c.is_alphabetic()).count() <= 14) {
        return None;
    }

    wrap_pair(text)
}

fn wrap_pair(text: &str) -> Option<[&str; 2]> {
    pair(text, false)
}

fn pair(text: &str, final_typesetting: bool) -> Option<[&str; 2]> {
    if final_typesetting && han::only(text) {
        return han::rows(text);
    }
    let east_asian = text.chars().any(cjk);
    let latin = final_typesetting && !east_asian && text.bytes().any(|b| b.is_ascii_alphabetic());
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
    // Frequent compounds can be followed by a facility word as part of a
    // single place name (for example 白云站, 新城东站 or 人民广场).
    let compounds = [
        "人民",
        "文化",
        "科技园",
        "科技",
        "会展",
        "新城",
        "高新",
        "世纪",
        "铁路",
        "白云",
        "青山",
        "东湖",
        "西湖",
        "南湖",
        "北湖",
    ];
    // Only split at a word boundary. Within CJK text a known suffix
    // is useful, but a single character on either row is too little.
    let mut best = None;
    let mut difference = f64::INFINITY;
    let mut protected = 0;
    let mut previous = ' ';
    let mut total = [0., 0.];
    for c in text.chars() {
        total[0] += advance(c);
        total[1] += em(c);
    }
    let mut before = [0_f64; 2];
    let mut trimmed = before;
    for (i, c) in text.char_indices() {
        let mut boundary =
            previous.is_whitespace() || matches!(c, '〈' | '（' | '(') || matches!(previous, '-' | '‐' | '–' | '·' | '・');
        if east_asian && i >= protected {
            if final_typesetting
                && compounds.iter().any(|&word| {
                    text[i..].strip_prefix(word).is_some_and(|rest| {
                        let rest = rest.strip_prefix(['东', '南', '西', '北']).unwrap_or(rest);
                        rest.is_empty() || suffixes.iter().any(|suffix| rest.starts_with(suffix))
                    })
                })
            {
                protected = text[i..]
                    .find(|ch: char| ch.is_whitespace() || matches!(ch, '〈' | '（' | '('))
                    .map_or(text.len(), |end| i + end);
                boundary = true;
            } else if let Some(suffix) = suffixes.iter().find(|&&s| text[i..].starts_with(s)) {
                protected = i + suffix.len();
                boundary = true;
            }
        } else if final_typesetting && i < protected {
            boundary = false;
        }
        if boundary && !c.is_whitespace() && i > 0 {
            let left = trimmed[0].max(trimmed[1]);
            let right = (total[0] - before[0]).max(total[1] - before[1]);
            let delta = (left - right).abs();
            if delta < difference {
                let rows = [text[..i].trim_end(), &text[i..]];
                if rows.iter().all(|s| !s.is_empty() && (!east_asian || s.chars().nth(1).is_some()))
                    && (!latin || has_multiple_words(rows[1]))
                {
                    difference = delta;
                    best = Some(rows);
                }
            }
        }
        before[0] += advance(c);
        before[1] += em(c);
        if !c.is_whitespace() {
            trimmed = before;
        }
        previous = c;
    }
    best
}

fn has_multiple_words(text: &str) -> bool {
    text.split_whitespace().nth(1).is_some()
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
    let len = math::hypot(x, y);
    (len.is_finite() && len > 1e-9).then_some([x / len, y / len])
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Rect {
    pub(crate) center: Point,
    pub(crate) axis: Point,
    pub(crate) half: Point,
}

impl Rect {
    pub(crate) fn distance2(self, p: Point) -> f64 {
        let d = sub(p, self.center);
        let x = (dot(d, self.axis).abs() - self.half[0]).max(0.);
        let y = (dot(d, normal(self.axis)).abs() - self.half[1]).max(0.);
        x * x + y * y
    }

    pub(crate) fn closest(self, p: Point) -> Point {
        let d = sub(p, self.center);
        let [w, h] = self.half;
        offset(self.center, self.axis, dot(d, self.axis).clamp(-w, w), dot(d, normal(self.axis)).clamp(-h, h))
    }

    pub(crate) fn extent(self, dir: Point) -> f64 {
        self.half[0] * dot(self.axis, dir).abs() + self.half[1] * dot(normal(self.axis), dir).abs()
    }

    pub(crate) fn intersects_track(self, [a, b]: [Point; 2], radius: f64) -> bool {
        unit(sub(b, a)).is_some_and(|axis| {
            let stroke = Stroke { a, b, normal: normal(axis), radius, ends: [None; 2] };
            Blocked::touches(self, &stroke)
        })
    }

    // Different signs must not read as consecutive lines of one name.
    // Measure the strip of white space normal to parallel baselines.
    pub(crate) fn stacked(self, b: Self) -> bool {
        if self.axis != b.axis {
            return false;
        }
        let d = sub(self.center, b.center);
        let h = self.half[1].max(b.half[1]);
        dot(d, normal(self.axis)).abs() < self.half[1] + b.half[1] + h * (1. - 1e-6)
            && dot(d, self.axis).abs() < self.half[0] + b.half[0] - 1e-6 * h
    }

    pub(crate) fn overlaps(self, b: Self) -> bool {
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
    reserved: Vec<Rect>,
    // Built only for ordinary placement, after the scene is complete.
    gaps: Vec<f64>,
    blocks: Vec<(f64, f64, f64)>,
}

const BLOCK_SIZE: usize = 16;

impl Obstacles {
    fn index(&mut self, count: usize) {
        self.gaps = vec![MARKER; count];
        for s in &self.tracks {
            for &n in s.ends.iter().flatten() {
                if let Some(r) = self.gaps.get_mut(n) {
                    *r = r.max(s.radius);
                }
            }
        }
        self.markers.sort_unstable_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        self.tracks.sort_unstable_by(|a, b| a.a[0].min(a.b[0]).total_cmp(&b.a[0].min(b.b[0])));
        self.blocks = self
            .tracks
            .chunks(BLOCK_SIZE)
            .map(|chunk| {
                let lo = chunk[0].a[0].min(chunk[0].b[0]);
                let hi = chunk.iter().map(|s| s.a[0].max(s.b[0])).fold(lo, f64::max);
                let radius = chunk.iter().map(|s| s.radius).fold(0., f64::max);
                (lo, hi, radius)
            })
            .collect();
    }

    fn nearby(&self, n: usize, at: Point, extent: f64, reach: f64) -> Nearby<'_> {
        let near =
            |a: Point, b: Point, extra: f64| (0..2).all(|i| a[i].min(b[i]) <= at[i] + extra && a[i].max(b[i]) >= at[i] - extra);
        let mut markers = self.markers.as_slice();
        if !self.gaps.is_empty() {
            let start = markers.partition_point(|(_, p)| p[0] < at[0] - reach);
            let end = markers.partition_point(|(_, p)| p[0] <= at[0] + reach);
            markers = &markers[start..end];
        }
        let mut tracks = Vec::new();
        for (i, chunk) in self.tracks.chunks(BLOCK_SIZE).enumerate() {
            if let Some(&(lo, hi, radius)) = self.blocks.get(i) {
                let extra = extent + radius + PAD;
                if lo > at[0] + extra || hi < at[0] - extra {
                    continue;
                }
            }
            tracks.extend(chunk.iter().filter(|s| near(s.a, s.b, extent + s.radius + PAD)));
        }
        Nearby { markers: markers.iter().filter_map(|&(m, p)| (m != n && near(p, p, reach)).then_some(p)).collect(), tracks }
    }

    fn new(graph: &Graph, routed: &Routed, order: &[Vec<usize>]) -> Self {
        let mut scene = Self::default();
        for (n, (node, &p)) in graph.nodes.iter().zip(&routed.at).enumerate() {
            if node.station.is_some() && p.into_iter().all(f64::is_finite) {
                scene.markers.push((n, p));
            }
        }
        for &[u, v] in graph.station_groups.iter().flat_map(|g| g.array_windows()) {
            let [a, b] = [u, v].map(|i| routed.at[i]);
            if let Some(axis) = unit(sub(b, a)) {
                scene.tracks.push(Stroke { a, b, normal: normal(axis), radius: HALF_LINE, ends: [Some(u), Some(v)] });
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
        } else if self.rect.axis == [0., -1.] {
            -90.
        } else if self.rect.axis[1] > 0. {
            45.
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
            2 => wrap_pair(text).or_else(|| transit::hub_rows(text)).map(|p| p.to_vec()),
            3 => wrap_three(text).map(|p| p.to_vec()),
            _ => None,
        };
        Label {
            station: station.id.clone(),
            text: rows.map_or_else(|| vec![text.to_owned()], |pair| pair.into_iter().map(str::to_owned).collect()),
            at: self.baseline(size),
            angle: self.angle(),
            anchor: self.anchor,
            font_scale: None,
            bilingual: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Typeset {
    half: Point,
    row_widths: [f64; 3],
    secondary: f64,
    rows: usize,
}

// Only the rescue pass tries a third row. Bound the number of word
// boundaries examined even for an arbitrarily long input string.
fn wrap_three(text: &str) -> Option<[&str; 3]> {
    stack(text, false)
}

fn stack(text: &str, final_typesetting: bool) -> Option<[&str; 3]> {
    let [a, b] = pair(text, final_typesetting)?;
    let latin = final_typesetting && !text.chars().any(cjk) && text.bytes().any(|b| b.is_ascii_alphabetic());
    let breaks: Vec<_> = text.match_indices(char::is_whitespace).map(|(i, _)| i).take(10).collect();
    let mut best = None;
    let mut width = f64::INFINITY;
    for (k, &i) in breaks.iter().enumerate() {
        for &j in &breaks[k + 1..] {
            let lines = [&text[..i], text[i..j].trim(), text[j..].trim()];
            if lines.iter().all(|s| !s.is_empty() && (!s.chars().any(cjk) || s.chars().nth(1).is_some()))
                && (!latin || has_multiple_words(lines[2]))
            {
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
        let [x, y] = pair(a, final_typesetting)?;
        Some([x, y, b])
    } else {
        let [x, y] = pair(b, final_typesetting)?;
        Some([a, x, y])
    }
}

impl Typeset {
    fn new(rows: [&str; 3], size: f64) -> Self {
        Self::measure(rows.into_iter().filter(|row| !row.is_empty()), size)
    }

    fn drawn(label: &Label, size: f64) -> Self {
        if let [a, b] = &label.text[..] {
            if label.bilingual {
                return Self::pair(a, b, size);
            }
        }
        Self::measure(label.text.iter().map(String::as_str), size)
    }

    fn pair(a: &str, b: &str, size: f64) -> Self {
        let mut layout = Self::new([a, b, ""], size);
        layout.secondary = crate::text::SECONDARY;
        layout.row_widths[1] = text_width(b, size * layout.secondary);
        layout.half[0] = layout.row_widths[0].max(layout.row_widths[1]) / 2.;
        layout
    }

    fn rect(self, label: &Label, size: f64) -> Rect {
        let (sin, cos) = math::sin_cos((label.angle % 360.).to_radians());
        let axis = [cos, sin];
        let x = match label.anchor {
            Anchor::Start => self.half[0],
            Anchor::Middle => 0.,
            Anchor::End => -self.half[0],
        };
        let center = offset(label.at, axis, x, self.half[1] - 0.85 * size);
        Rect { center, axis, half: self.half }
    }

    fn measure<'a>(lines: impl Iterator<Item = &'a str>, size: f64) -> Self {
        let mut row_widths = [0.; 3];
        let mut width = 0_f64;
        let mut rows = 0_usize;
        for line in lines {
            let w = text_width(line, size);
            width = width.max(w);
            // Imported labels can have more rows than the three we place.
            if let Some(slot) = row_widths.get_mut(rows) {
                *slot = w;
            }
            rows += 1;
        }
        Self { half: [width / 2., crate::text::name_height(rows, size) / 2.], row_widths, rows, secondary: 1. }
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
            let ratio = if i == 1 { self.secondary } else { 1. };
            let center = offset(base, axis, align * w, (i as f64 * LEADING - 0.3 * ratio) * size);
            best = best.min(Rect { center, axis, half: [w / 2., ratio * size / 2.] }.distance2(p));
        }
        best.max(choice.rect.distance2(p))
    }
}

pub(crate) fn name_box(label: &Label, base_size: f64) -> Rect {
    let size = label.size(base_size);
    Typeset::drawn(label, size).rect(label, size)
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

    fn touches(rect: Rect, stroke: &Stroke) -> bool {
        let a = sub(stroke.a, rect.center);
        let b = sub(stroke.b, rect.center);
        [rect.axis, normal(rect.axis), stroke.normal].into_iter().all(|axis| {
            let r = rect.extent(axis) + stroke.radius + PAD;
            let (u, v) = (dot(a, axis), dot(b, axis));
            u.min(v) - r <= 0. && u.max(v) + r >= 0.
        })
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        self.x[0] <= x && x <= self.x[1] && self.contains_y(x, y)
    }

    fn contains_y(&self, x: f64, y: f64) -> bool {
        if y < self.y[0] || y > self.y[1] {
            return false;
        }
        let d = dot([x, y], self.direction);
        self.across[0] <= d && d <= self.across[1]
    }
}

struct Nearby<'a> {
    markers: Vec<Point>,
    tracks: Vec<&'a Stroke>,
}

impl Nearby<'_> {
    fn check(&self, n: usize, at: Point, choice: Choice, gap2: f64, reached: Stage) -> Stage {
        let rect = choice.rect;
        if !rect.center.into_iter().all(f64::is_finite) || !gap2.is_finite() || rect.distance2(at) <= math::square(MARKER + PAD) {
            return Stage::Clearance;
        }
        let mut stage = Stage::Labels;
        for &p in &self.markers {
            let d2 = rect.distance2(p);
            if d2 <= math::square(MARKER + PAD) {
                return Stage::Clearance;
            }
            if d2 < 4. * gap2 {
                // This choice cannot place a label. Once another choice
                // reached Distance, a finer failure reason cannot help.
                if reached >= Stage::Distance {
                    return Stage::Distance;
                }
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

pub(crate) struct Walk {
    pub ends: [usize; 2],
    pub points: Vec<Point>,
}

impl Walk {
    // If a crowded station has no second site for its name, try the
    // two corners on either end of that name. Keep the same platforms.
    pub(crate) fn around(&mut self, boxes: &[Rect], markers: &[(usize, Point)], radius: f64, flexible: bool) {
        let &[a, b] = self.points.as_slice() else { return };
        let obstruction = |a, b| {
            let stroke = Stroke { a, b, normal: unit(sub(b, a)).map(normal).unwrap_or(EAST), radius, ends: self.ends.map(Some) };
            boxes.iter().find(|&&rect| Blocked::touches(rect, &stroke))
        };
        let Some(rect) = obstruction(a, b) else { return };
        let [w, h] = rect.half.map(|v| v + radius + 3. * PAD);
        // A trip around a long name must still look like a local transfer.
        let mut limit = math::hypot(b[0] - a[0], b[1] - a[1]) + 2.5;
        let mut best = None;
        let mut consider = |path: &[Point]| {
            let len = path.array_windows().map(|&[x, y]| math::hypot(y[0] - x[0], y[1] - x[1])).sum::<f64>();
            if len >= limit {
                return;
            }
            for &[x, y] in path.array_windows() {
                if obstruction(x, y).is_some() {
                    return;
                }
                let d = sub(y, x);
                for &(n, m) in markers {
                    if self.ends.contains(&n) {
                        continue;
                    }
                    let t = (dot(sub(m, x), d) / dot(d, d).max(1e-12)).clamp(0., 1.);
                    let gap = sub(m, offset(x, d, t, 0.));
                    if dot(gap, gap) < math::square(MARKER + radius) {
                        return;
                    }
                }
            }
            limit = len;
            best = Some(path.to_vec());
        };
        for (u, v) in [(w, h), (w, -h), (-w, h), (-w, -h)] {
            let p = offset(rect.center, rect.axis, u, v);
            for q in [offset(rect.center, rect.axis, u, -v), offset(rect.center, rect.axis, -u, v)] {
                consider(&[a, p, q, b]);
            }
        }
        // The marker beside a name can block both of its near corners.
        // Try a single bend beyond the marker on either side of the link.
        if let Some(axis) = unit(sub(b, a)) {
            let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
            for step in 1..=8 {
                for sign in [-1., 1.] {
                    consider(&[a, offset(mid, axis, 0., sign * step as f64 * MARKER), b]);
                }
            }
        }
        if flexible {
            // The near corner of a shorter name can fall on a neighbouring
            // marker. Widen the detour before testing the same two turns.
            for extra in [0.025, 0.05, 0.075, 0.1, 0.15, 0.25, 0.4] {
                for u in [w + extra, -w - extra] {
                    for v in [h + 0.02, h + extra, h, -h, -h - extra, -h - 0.02] {
                        consider(&[a, offset(rect.center, rect.axis, u, v), b]);
                        consider(&[a, offset(rect.center, rect.axis, u, v), offset(rect.center, rect.axis, u, -v), b]);
                    }
                }
            }
        }
        if flexible {
            // Where one platform sits close to a label, put the two turns
            // at different distances from the ends of the short link.
            if let Some(axis) = unit(sub(b, a)) {
                for side in [-1., 1.] {
                    for step in 1..=14 {
                        let d = side * step as f64 * 0.1;
                        for along in [-0.3, 0., 0.25, 0.5] {
                            let p = offset(a, axis, along, d);
                            let q = offset(b, axis, -along, d);
                            consider(&[a, p, b]);
                            consider(&[a, q, b]);
                            consider(&[a, p, q, b]);
                        }
                    }
                }
            }
        }
        if let Some(path) = best {
            self.points = path;
        }
    }
}

// Walks are selected and anchored on the painted platforms by the renderer.
// Search again only for names touched by those strokes. Keep the positions
// of all other names and the original map used for subsequent edits.
pub(crate) fn avoid_walks<'a>(map: &'a Map, walks: &mut [Walk], width: f64, size: f64) -> std::borrow::Cow<'a, [Label]> {
    use crate::space::rows::{clear, Row};
    use std::borrow::Cow;
    let mut labels = Cow::Borrowed(map.labels.as_slice());
    let mut scene = Obstacles::default();
    for walk in walks.iter() {
        let &[a, b] = walk.points.as_slice() else { continue };
        if let Some(axis) = unit(sub(b, a)) {
            scene.tracks.push(Stroke {
                a,
                b,
                normal: normal(axis),
                radius: if map.style == crate::Style::Transit { 0.41 } else { 0.3 } * width,
                ends: walk.ends.map(Some),
            });
        }
    }
    if scene.tracks.is_empty() {
        return labels;
    }
    scene.reserved.extend(map.continuations.iter().filter_map(|sign| arrows::boxes(sign, size)).flatten());
    let layouts: Vec<_> = map.labels.iter().map(|l| Typeset::drawn(l, l.size(size))).collect();
    let mut boxes: Vec<_> = map.labels.iter().zip(&layouts).map(|(l, layout)| layout.rect(l, l.size(size))).collect();
    let affected: Vec<_> = boxes
        .iter()
        .enumerate()
        .filter_map(|(i, &rect)| scene.tracks.iter().any(|s| Blocked::touches(rect, s)).then_some(i))
        .collect();
    if affected.is_empty() && scene.reserved.is_empty() {
        return labels;
    }
    scene.markers.extend(map.stations.iter().enumerate().map(|(i, s)| (i, s.at)));
    let key = |p: Point| p.map(|x| if x == 0. { 0 } else { x.to_bits() });
    let stations: std::collections::BTreeMap<_, _> = scene.markers.iter().map(|&(i, p)| (key(p), i)).collect();
    for t in &map.tracks {
        for &[a, b] in t.points.array_windows() {
            if let Some(axis) = unit(sub(b, a)) {
                scene.tracks.push(Stroke {
                    a,
                    b,
                    normal: normal(axis),
                    radius: 0.5 * width * t.lines.len().max(1) as f64,
                    ends: [a, b].map(|p| stations.get(&key(p)).copied()),
                });
            }
        }
    }
    let mut rows =
        (!map.legend.routing && !affected.is_empty()).then(|| map.labels.iter().map(|l| Row::of(l, size)).collect::<Vec<_>>());
    for i in affected {
        let Some(n) = map.stations.iter().position(|s| s.id == map.labels[i].station) else { continue };
        let layout = layouts[i];
        let em = map.labels[i].size(size);
        if !(1..=3).contains(&layout.rows) {
            continue;
        }
        let original = &map.labels[i].text;
        let shift = |c: &Choice| {
            let mut l = map.labels[i].clone();
            if let [row] = original.as_slice() {
                let strict = !map.legend.routing;
                let wrapped = match c.rows {
                    2 => pair(row, strict).map(|rows| rows.map(str::to_owned).to_vec()),
                    3 => stack(row, strict).map(|rows| rows.map(str::to_owned).to_vec()),
                    _ => None,
                };
                if let Some(text) = wrapped {
                    l.text = text;
                }
            }
            l.anchor = c.anchor;
            l.at = c.baseline(em);
            l.angle = c.angle();
            l
        };
        let fits = |c: &Choice| {
            let marker = MARKER * map.pen_scale();
            (map.ink_scale.is_none() || scene.markers.iter().all(|&(_, p)| c.rect.distance2(p) >= math::square(marker + PAD)))
                && boxes.iter().enumerate().all(|(j, &b)| j == i || !c.rect.overlaps(b))
                && scene.reserved.iter().all(|&b| !c.rect.overlaps(b))
                && rows.as_ref().is_none_or(|rows| {
                    let moved = Row::of(&shift(c), size);
                    rows.iter().enumerate().all(|(j, other)| j == i || clear(&moved, other))
                })
        };
        let hub = map.style == crate::Style::Transit
            && (map.stations[n].lines.len() > 1 || map.links.iter().any(|link| link.contains(&n)));
        let choice = walk_position(n, original, layout, em, &scene, (hub, !map.legend.routing), fits);
        if let Some(c) = choice {
            let l = shift(&c);
            if let Some(rows) = &mut rows {
                rows[i] = Row::of(&l, size);
            }
            labels.to_mut()[i] = l;
            boxes[i] = c.rect;
        }
    }
    boxes.extend(scene.reserved);
    for walk in walks {
        let radius = if map.style == crate::Style::Transit { 0.41 } else { 0.3 } * width;
        walk.around(&boxes, &scene.markers, radius, map.style == crate::Style::Transit || map.ink_scale.is_some());
        if walk.points.len() == 2 && boxes.iter().any(|r| r.intersects_track([walk.points[0], walk.points[1]], radius)) {
            // A shorter second line leaves a usable corner. Keep the full
            // ascender and descender clearance used by the classic painter.
            let mut rows: Vec<_> = labels
                .iter()
                .flat_map(|l| {
                    let mut rows = row_ink(l, size);
                    for row in &mut rows {
                        row.half[1] *= 1.1;
                    }
                    rows
                })
                .collect();
            rows.extend_from_slice(&boxes[labels.len()..]);
            crate::svg::route_walk(walk, &rows, &scene.markers, radius, width / 1.25);
        }
        if map.protected_walks.contains(&walk.ends)
            && walk.points.array_windows().any(|&[a, b]| {
                let Some(axis) = unit(sub(b, a)) else { return false };
                let stroke = Stroke { a, b, normal: normal(axis), radius, ends: walk.ends.map(Some) };
                boxes.iter().any(|&rect| Blocked::touches(rect, &stroke))
            })
        {
            walk.points.clear();
        }
    }
    labels
}

fn walk_position(
    n: usize,
    original: &[String],
    layout: Typeset,
    size: f64,
    scene: &Obstacles,
    (hub, strict): (bool, bool),
    fits: impl Fn(&Choice) -> bool,
) -> Option<Choice> {
    let at = scene.markers[n].1;
    let mut variants = [Some(layout), None, None];
    if let [row] = original {
        variants[1] = pair(row, strict).map(|[a, b]| Typeset::new([a, b, ""], size));
        variants[2] = stack(row, strict).map(|rows| Typeset::new(rows, size));
    }
    let list = choices_for(n, at, size, scene, true, variants);
    if hub {
        // A walking connection may force the renderer to move a name
        // after typesetting. Keep the same priority for a level baseline.
        let flat = list.choices.iter().find(|c| c.rect.axis == EAST && c.rows <= 2 && fits(c)).copied().or_else(|| {
            variants[..2].iter().flatten().find_map(|&t| search_side((n, at), scene, t, size, 40, Angles::Horizontal, &fits))
        });
        if flat.is_some() {
            return flat;
        }
    }
    list.choices
        .into_iter()
        .find(&fits)
        .or_else(|| variants.into_iter().flatten().find_map(|layout| side_position(n, at, scene, layout, size, &fits)))
}

// The regular search leaves a wide gap to the next station. At a tight
// interchange slide the name in smaller steps, keeping its owner nearest.
fn side_position(
    n: usize,
    at: Point,
    scene: &Obstacles,
    layout: Typeset,
    size: f64,
    fits: impl Fn(&Choice) -> bool,
) -> Option<Choice> {
    search_side((n, at), scene, layout, size, 40, Angles::Any, fits)
}

#[derive(Clone, Copy, PartialEq)]
enum Angles {
    Vertical,
    Horizontal,
    Any,
}

#[inline(never)]
fn search_side(
    (n, at): (usize, Point),
    scene: &Obstacles,
    layout: Typeset,
    size: f64,
    steps: i32,
    angles: Angles,
    fits: impl Fn(&Choice) -> bool,
) -> Option<Choice> {
    let w = layout.half[0];
    let min_gap = math::square(MARKER + PAD);
    let reach = w * 2. + layout.half[1] * 2. + 2.;
    let nearby: Vec<_> = scene
        .tracks
        .iter()
        .filter(|s| (0..2).all(|k| s.a[k].min(s.b[k]) <= at[k] + reach && s.a[k].max(s.b[k]) >= at[k] - reach))
        .collect();
    // Every sampled box lies inside this square. Even when the first
    // row is shorter, the closest glyph cannot be farther than its
    // diagonal. Only these stations can steal a candidate.
    let mut markers: Vec<_> = scene
        .markers
        .iter()
        .filter_map(|&(j, p)| (n != j && sub(p, at).iter().all(|x| x.abs() <= 3. * reach)).then_some(p))
        .collect();
    // Nearby stations reject most of the densely sampled positions.
    markers.sort_unstable_by(|&a, &b| {
        let d = |p| {
            let v = sub(p, at);
            dot(v, v)
        };
        d(a).total_cmp(&d(b))
    });
    let mut best = None;
    let mut cost = f64::INFINITY;
    let mut blocked = Vec::with_capacity(nearby.len());
    let mut column = Vec::with_capacity(nearby.len());
    for axis in [EAST, UPHILL, [FRAC_1_SQRT_2; 2]]
        .into_iter()
        .chain((layout.secondary < 1. || angles == Angles::Vertical).then_some([0., -1.]))
    {
        if angles == Angles::Vertical && axis != [0., -1.] {
            continue;
        }
        if angles == Angles::Horizontal && axis != EAST {
            break;
        }
        let rect = Rect { center: at, axis, half: layout.half };
        let penalty = if axis == EAST { 0. } else { 0.08 };
        if min_gap + penalty >= cost {
            continue;
        }
        blocked.clear();
        blocked.extend(nearby.iter().map(|s| Blocked::new(rect, s)));
        for sign in [-1., 1.] {
            let step = 0.035 * (40 / steps) as f64;
            for dx in -steps..=steps {
                let x = sign * w + dx as f64 * step;
                // The gap and the distance penalty can only increase
                // away from y = 0. Discard a whole column when possible.
                let dx_gap = (x.abs() - w).max(0.);
                if (dx_gap * dx_gap).max(min_gap) + penalty + 0.01 * x * x > cost + 1e-10 {
                    continue;
                }
                column.clear();
                column.extend(blocked.iter().enumerate().filter_map(|(i, b)| (b.x[0] <= x && x <= b.x[1]).then_some(i)));
                let mut dy = -steps;
                while dy <= steps {
                    let y = dy as f64 * step;
                    dy += 1;
                    // The distance from the owner to the box plus the
                    // offset penalty is monotone on either side of zero.
                    // Use the same rounding allowance as the column test.
                    let dy_gap = (y.abs() - layout.half[1]).max(0.);
                    let bound = (dx_gap * dx_gap + dy_gap * dy_gap).max(min_gap) + penalty + 0.01 * (x * x + y * y);
                    if bound > cost + 1e-10 {
                        if y >= 0. {
                            break;
                        }
                        continue;
                    }
                    if let Some(b) = column.iter().map(|&i| &blocked[i]).find(|b| b.contains_y(x, y)) {
                        // At fixed x a stroke excludes a single interval.
                        // Jump to its first free sample, using the exact
                        // same rounded offsets as the individual tests.
                        let mut end = steps + 1;
                        while dy < end {
                            let mid = dy + (end - dy) / 2;
                            if b.contains_y(x, mid as f64 * step) {
                                dy = mid + 1;
                            } else {
                                end = mid;
                            }
                        }
                        continue;
                    }
                    let center = offset(at, axis, x, y);
                    let rect = Rect { center, ..rect };
                    let gap = rect.distance2(at);
                    let score = gap + penalty + 0.01 * (x * x + y * y);
                    if score >= cost || !(min_gap..=2.25).contains(&gap) {
                        continue;
                    }
                    let c = Choice { rect, anchor: Anchor::Middle, rows: layout.rows, cost: score };
                    let margin = layout.gap2(c, at, size);
                    // A clear name on the far side of an unrelated track
                    // can still appear to belong to a different station.
                    if markers.iter().any(|&p| {
                        let d = rect.distance2(p);
                        d < margin && (d < min_gap || layout.gap2(c, p, size) < margin)
                    }) || !fits(&c)
                        || nearby.iter().any(|s| !s.ends.contains(&Some(n)) && rect.hits(s, at))
                    {
                        continue;
                    }
                    best = Some(c);
                    cost = score;
                }
            }
        }
    }
    best
}

fn positions(n: usize, at: Point, text: &str, size: f64, scene: &Obstacles, rescue: bool) -> Positions {
    let single = Typeset::new([text, "", ""], size);
    let wrapped = (if rescue { wrap_pair(text) } else { split_name(text) }).map(|[a, b]| Typeset::new([a, b, ""], size));
    let triple = if rescue { wrap_three(text).map(|rows| Typeset::new(rows, size)) } else { None };
    choices_for(n, at, size, scene, rescue, [Some(single), wrapped, triple])
}

fn choices_for(n: usize, at: Point, size: f64, scene: &Obstacles, rescue: bool, layouts: [Option<Typeset>; 3]) -> Positions {
    let mut out = candidates(n, at, size, scene, rescue, layouts, Angles::Any);
    out.choices.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    out
}

fn candidates(
    n: usize,
    at: Point,
    size: f64,
    scene: &Obstacles,
    rescue: bool,
    layouts: [Option<Typeset>; 3],
    angles: Angles,
) -> Positions {
    collect_candidates::<false>(n, at, size, scene, rescue, layouts, angles)
}

// The spacing solver only needs to know whether the stop can be labelled
// in isolation. Stop at the first feasible pair of edge samples.
fn collect_candidates<const FIRST_ONLY: bool>(
    n: usize,
    at: Point,
    size: f64,
    scene: &Obstacles,
    rescue: bool,
    layouts: [Option<Typeset>; 3],
    angles: Angles,
) -> Positions {
    let mut out = Positions::default();
    let [Some(single), wrapped, triple] = layouts else { return out };
    let gap =
        scene.gaps.get(n).copied().unwrap_or_else(|| {
            scene.tracks.iter().filter(|s| s.ends.contains(&Some(n))).map(|s| s.radius).fold(MARKER, f64::max)
        }) + CLEARANCE;
    // Include stations beyond the text itself: the distance test looks
    // twice as far as the gap, which can grow for unequal rows.
    // The extended search moves the near corner by at most
    // hypot(1.05, 0.56) cells. Keep the ordinary search local.
    let margin = if rescue { 1.3 } else { 0.5 };
    let height = triple.as_ref().or(wrapped.as_ref()).unwrap_or(&single).half[1] * 2.;
    let extent = 2. * single.half[0] + height + gap + margin;
    let ink_inset = (single.half[0] - single.row_widths[0] / 2.) + size * 0.05;
    let reach = if wrapped.is_some() || single.rows > 1 { 3. * extent } else { extent + 2. * (gap + margin + ink_inset) };
    if !reach.is_finite() || single.half[0] <= 0. {
        return out;
    }
    let mut nearby = scene.nearby(n, at, extent, reach);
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
    // A tilted name frees space along a horizontal track only.
    let tilt = angles == Angles::Any && nearby.tracks.iter().any(|s| s.ends.contains(&Some(n)) && (s.a[1] - s.b[1]).abs() < 1e-8);
    let mut blocked = Vec::with_capacity(nearby.tracks.len());
    for layout in std::iter::once(single).chain(wrapped).chain(triple) {
        let [w, h] = layout.half;
        for axis in std::iter::once(EAST).chain(tilt.then_some(UPHILL)) {
            let rect = Rect { center: at, axis, half: layout.half };
            blocked.clear();
            blocked.extend(nearby.tracks.iter().map(|s| Blocked::new(rect, s)));
            let mut offer = |dx: f64, dy: f64, anchor: Anchor, penalty: f64| {
                if blocked.iter().any(|b| b.contains(dx, dy)) {
                    return 0;
                }
                let rect = Rect { center: offset(at, axis, dx, dy), axis, half: layout.half };
                if scene.reserved.iter().any(|&b| rect.overlaps(b)) {
                    return 0;
                }
                let mut c = Choice { rect, anchor, rows: layout.rows, cost: penalty };
                let gap2 = layout.gap2(c, at, size);
                let stage = nearby.check(n, at, c, gap2, out.stage);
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
                    if FIRST_ONLY && count > 0 {
                        return out;
                    }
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
fn straight_runs(graph: &Graph, routed: &Routed) -> Vec<Run> {
    let count = graph.nodes.len().min(routed.at.len());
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
            if straight {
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
    groups
}

// Give each name one owner for choosing its angle and resolving collisions.
// Transfers need independent angles, but still take part in side planning.
fn rows(graph: &Graph, runs: &[Run], transfer: &[bool]) -> Vec<Run> {
    let count = transfer.len();
    let mut groups = Vec::new();
    for run in runs {
        for section in run.nodes.chunk_by(|&a, &b| !transfer[a] && !transfer[b]) {
            groups.push(Run { axis: run.axis, nodes: section.to_vec() });
        }
    }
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
fn best_path(run: &Run, nodes: &[usize], at: &[Point], lists: &[Positions]) -> Vec<usize> {
    let mut costs = Vec::<Score>::new();
    let mut next = Vec::new();
    let mut ranked = Vec::new();
    let mut trace = Vec::with_capacity(nodes.len());
    for (i, &n) in nodes.iter().enumerate() {
        next.clear();
        let mut prev = Vec::with_capacity(lists[n].choices.len());
        // A transition can only add cost. Stop at the first path that
        // already costs more than the best transition found so far.
        ranked.clear();
        ranked.extend(0..costs.len());
        ranked.sort_unstable_by_key(|&i| (costs[i], i));
        for &c in &lists[n].choices {
            let mut best = Score::default();
            let mut parent = 0;
            if i > 0 {
                let m = nodes[i - 1];
                best.conflicts = usize::MAX;
                for &k in &ranked {
                    let cost = costs[k];
                    if (cost, k) >= (best, parent) {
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
        std::mem::swap(&mut costs, &mut next);
        trace.push(prev);
    }
    let mut path = Vec::with_capacity(nodes.len());
    if let Some(mut k) = (0..costs.len()).min_by_key(|&i| costs[i]) {
        for parents in trace.into_iter().rev() {
            path.push(k);
            k = parents[k];
        }
    }
    path.reverse();
    path
}

fn plan(run: &Run, at: &[Point], lists: &mut [Positions]) {
    let nodes: Vec<_> = run.nodes.iter().copied().filter(|&n| !lists[n].choices.is_empty()).collect();
    for (&n, k) in nodes.iter().zip(best_path(run, &nodes, at, lists)) {
        let list = &mut lists[n].choices;
        let chosen = list[k];
        list.swap(0, k);
        list[1..].sort_by_key(|&c| {
            let mut score = Score::default().append(run, (at[n], chosen), (at[n], c));
            score.cost = score.cost.saturating_add((c.cost * 100.) as u64);
            score
        });
    }
}

fn assign(lists: &[Positions], priority: &[usize]) -> Vec<Option<Choice>> {
    let mut order: Vec<_> = (0..lists.len()).filter(|&n| !lists[n].choices.is_empty()).collect();
    order.sort_by_key(|&n| (Reverse(priority[n]), lists[n].choices.len()));
    let mut picked = vec![None::<Choice>; lists.len()];
    for &n in &order {
        let list = &lists[n].choices;
        if let Some(&c) = list.iter().find(|c| picked.iter().flatten().all(|q| !c.rect.overlaps(q.rect))) {
            picked[n] = Some(c);
            continue;
        }
        picked[n] = move_neighbour(list, lists, &mut picked);
    }
    picked
}

// Move an earlier name only if both names will fit. In particular an
// ordinary stop cannot evict a transfer.
fn move_neighbour(list: &[Choice], lists: &[Positions], picked: &mut [Option<Choice>]) -> Option<Choice> {
    let close: Vec<_> = picked.iter().enumerate().filter_map(|(m, &p)| p.map(|q| (m, q))).collect();
    for &c in list {
        let mut blockers = close.iter().filter(|(_, q)| c.rect.overlaps(q.rect));
        if let (Some(&(m, _)), None) = (blockers.next(), blockers.next()) {
            for &other in &lists[m].choices {
                if !other.rect.overlaps(c.rect) && close.iter().all(|&(j, p)| j == m || !p.rect.overlaps(other.rect)) {
                    picked[m] = Some(other);
                    return Some(c);
                }
            }
        }
    }
    None
}

fn nearby_names<'a>(list: &[Choice], at: Point, fixed: impl Iterator<Item = &'a Choice>) -> Vec<&'a Choice> {
    let reach = list
        .iter()
        .map(|c| {
            let [x, y] = sub(c.rect.center, at);
            x.abs().max(y.abs()) + c.rect.half[0] + c.rect.half[1] + 2. * PAD
        })
        .fold(0., f64::max);
    fixed.filter(|p| p.rect.distance2(at) <= 2. * reach * reach).collect()
}

fn available(list: &[Choice], at: Point, picked: &[Option<Choice>]) -> Vec<Choice> {
    let near = nearby_names(list, at, picked.iter().flatten());
    list.iter().copied().filter(|c| near.iter().all(|p| !p.rect.overlaps(c.rect))).collect()
}

// Another line may take a position that was free during planning. Refit
// the affected run with all outside names fixed. Compare the four
// uniform styles before asking for more space on the next pass.
fn refit(run: &Run, at: &[Point], lists: &mut [Positions], picked: &mut [Option<Choice>], importance: &[usize]) {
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
    let priority: Vec<_> = run.nodes.iter().map(|&n| importance[n]).collect();
    let available: Vec<_> = run.nodes.iter().map(|&n| available(&lists[n].choices, at[n], picked)).collect();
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
                lost += importance[n];
                missing += 1;
            }
        }
        (missing, lost, score)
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

// Without local spacing corrections, moving rows of wide names can
// close corridors used for line extensions. Use the typical half-width
// plus marker clearance as a one-cell budget. Ignore unplaced names.
fn room_to_align(picked: &[Option<Choice>]) -> bool {
    let mut wide = 0usize;
    let mut total = 0usize;
    for c in picked.iter().flatten() {
        wide += usize::from(c.rect.half[0] + MARKER + CLEARANCE > 1.);
        total += 1;
    }
    2 * wide <= total
}

// Keep uniform angles and coverage found above. A row that already
// mixes angles may need to tilt together to fit on one side.
fn align_sides(
    runs: &[Run],
    at: &[Point],
    lists: &[Positions],
    picked: &mut [Option<Choice>],
    transfer: &[bool],
    links: &[[usize; 2]],
) {
    // A name on a walking link will have to move when the link is drawn.
    let mut walks: Vec<_> = (0..picked.len()).map(|_| Vec::new()).collect();
    for &[a, b] in links {
        let (Some(&p), Some(&q)) = (at.get(a), at.get(b)) else { continue };
        let Some(axis) = unit(sub(q, p)) else { continue };
        for n in [a, b] {
            if let Some(list) = walks.get_mut(n) {
                list.push(Stroke { a: p, b: q, normal: normal(axis), radius: 0.6 * HALF_LINE, ends: [Some(a), Some(b)] });
            }
        }
    }
    let clear = |n: usize, c: Choice| walks[n].iter().all(|s| !Blocked::new(c.rect, s).contains(0., 0.));
    let mut fixed = vec![false; picked.len()];
    let mut free: Vec<_> = (0..picked.len()).map(|_| Positions::default()).collect();
    for run in runs {
        let rank = |path: &[Choice]| {
            let mut ordinary = 0;
            let mut flips = 0;
            for (&[a, b], &[u, v]) in run.nodes.array_windows().zip(path.array_windows()) {
                if side(run.axis, at[a], u) != side(run.axis, at[b], v) {
                    ordinary += usize::from(!transfer[a] && !transfer[b]);
                    flips += 1;
                }
            }
            (ordinary, flips)
        };
        let Some(old) = run.nodes.iter().map(|&n| picked[n]).collect::<Option<Vec<_>>>() else { continue };
        let before = rank(&old);
        let blocked = run.nodes.iter().zip(&old).any(|(&n, &c)| !clear(n, c));
        if before.1 > 0 || blocked {
            let mixed = run.axis == EAST && old.iter().any(|c| c.rect.axis != old[0].rect.axis);
            for &n in &run.nodes {
                picked[n] = None;
            }
            for (&n, &current) in run.nodes.iter().zip(&old) {
                // A junction already planned on a longer line anchors this line too.
                let choices = &mut free[n].choices;
                choices.clear();
                if fixed[n] || clear(n, current) {
                    choices.push(current);
                }
                if !fixed[n] {
                    choices.extend(available(&lists[n].choices, at[n], picked).into_iter().filter(|&c| {
                        (mixed || c.rect.axis == current.rect.axis) && c.rect.center != current.rect.center && clear(n, c)
                    }));
                }
                if choices.is_empty() {
                    choices.push(current);
                }
            }
            let path: Vec<_> =
                best_path(run, &run.nodes, at, &free).into_iter().zip(&run.nodes).map(|(k, &n)| free[n].choices[k]).collect();
            // The DP checks neighbours. A long name can also reach across
            // the next stop, so validate the complete replacement together.
            // Never move a switch into the middle of an ordinary row.
            let after = rank(&path);
            let better = after.0 <= before.0
                && (!mixed || path.iter().all(|c| c.rect.axis == path[0].rect.axis))
                && (after.1 < before.1 || blocked && after.1 == before.1)
                && path.iter().enumerate().all(|(i, c)| path[..i].iter().all(|q| !c.rect.overlaps(q.rect)));
            for (&n, c) in run.nodes.iter().zip(if better { path } else { old }) {
                picked[n] = Some(c);
            }
        }
        for &n in &run.nodes {
            fixed[n] = true;
        }
    }
}

fn layout(
    network: &Network,
    graph: &Graph,
    routed: &Routed,
    order: &[Vec<usize>],
    options: &Options,
    (requests, mut missed, compact): (&[Request], impl FnMut(usize, Stage), bool),
    mut uneven: impl FnMut(usize),
) -> (Vec<Label>, Vec<Continuation>) {
    let size = options.text_size;
    if size <= 0. || !size.is_finite() {
        return (Vec::new(), Vec::new());
    }
    let mut scene = Obstacles::new(graph, routed, order);
    let continuations = arrows::place(requests, network, graph, routed, &mut scene, size, |n| missed(n, Stage::Clearance));
    let count = graph.nodes.len().min(routed.at.len());
    let walks: BTreeSet<_> = network.links.iter().flatten().collect();
    scene.index(count);
    let mut transfer = interchanges(graph, count);
    let mut lists: Vec<_> = (0..count).map(|_| Positions::default()).collect();
    let mut names = vec![None; count];
    for &(n, p) in &scene.markers {
        let node = &graph.nodes[n];
        let Some(station) = node.station.and_then(|s| network.stations.get(s)) else { continue };
        if graph.station_groups.iter().any(|g| g[1..].contains(&n)) {
            continue;
        }
        transfer[n] |= walks.contains(&station.id);
        let text = name(station, &options.language).trim();
        let font_scale = options.label_scale();
        let height = size * font_scale;
        if !text.is_empty() && height.is_finite() && height > 0. {
            names[n] = Some((station, text, font_scale));
            lists[n] = positions(n, p, text, height, &scene, false);
        }
    }
    let mut runs = straight_runs(graph, routed);
    let groups = rows(graph, &runs, &transfer);
    runs.retain(|run| run.nodes.len() >= 2);
    runs.sort_by_key(|run| Reverse(run.nodes.len()));
    let priority: Vec<_> =
        graph.nodes.iter().zip(&transfer).map(|(node, &walk)| node.lines.len() * 2 + usize::from(walk)).collect();
    for run in &groups {
        plan(run, &routed.at, &mut lists);
    }
    let mut picked = assign(&lists, &priority);
    for run in &groups {
        refit(run, &routed.at, &mut lists, &mut picked, &priority);
    }
    // Only search the wider offsets for missing labels or where a
    // shorter word-wrapped label might keep a row on one side.
    for run in &groups {
        let mut changed = false;
        let mut styles = run.nodes.iter().filter_map(|&n| picked[n].map(|c| (c.rect.axis, side(run.axis, routed.at[n], c))));
        let first = styles.next();
        let mixed = styles.any(|s| Some(s) != first);
        for &n in &run.nodes {
            let Some((_, text, font_scale)) = names[n] else { continue };
            if picked[n].is_none() || mixed && wrap_pair(text).is_some() {
                let mut list = positions(n, routed.at[n], text, size * font_scale, &scene, true);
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
            refit(run, &routed.at, &mut lists, &mut picked, &priority);
        }
    }
    // Use nearby free space for the remaining names on a tighter sheet.
    if compact || options.target_aspect_ratio.is_some() || !graph.station_groups.is_empty() {
        let mut missing: Vec<_> = (0..picked.len()).filter(|&n| picked[n].is_none() && names[n].is_some()).collect();
        if compact && missing.len() > (count / 24).clamp(3, 12) {
            missing.clear();
        }
        missing.sort_by_key(|&n| Reverse(priority[n]));
        let steps = if compact && missing.len() > 2 { 20 } else { 40 };
        for n in missing {
            let Some((_, text, font_scale)) = names[n] else { continue };
            let at = routed.at[n];
            let size = size * font_scale;
            let reach = text_width(text, size) + 4. * size + 3.;
            let neighbours: Vec<_> = picked.iter().flatten().filter(|q| q.rect.distance2(at) <= reach * reach).collect();
            let fits = |c: &Choice| {
                neighbours.iter().all(|p| !p.rect.overlaps(c.rect)) && scene.reserved.iter().all(|&b| !c.rect.overlaps(b))
            };
            let variants = [
                Some(Typeset::new([text, "", ""], size)),
                wrap_pair(text).map(|[a, b]| Typeset::new([a, b, ""], size)),
                wrap_three(text).map(|rows| Typeset::new(rows, size)),
            ];
            let choices = choices_for(n, at, size, &scene, true, variants).choices;
            picked[n] = choices.iter().copied().find(&fits).or_else(|| {
                variants.into_iter().flatten().find_map(|t| search_side((n, at), &scene, t, size, steps, Angles::Any, fits))
            });
            // The name belongs to the whole stop. A free sector at either
            // end of a chain can be closer and clearer than the primary.
            if picked[n].is_none() {
                if let Some(group) = graph.station_groups.iter().find(|g| g.first() == Some(&n)) {
                    picked[n] = group[1..].iter().find_map(|&v| {
                        let at = routed.at[v];
                        let fits = |c: &Choice| {
                            picked.iter().flatten().all(|p| !p.rect.overlaps(c.rect))
                                && scene.reserved.iter().all(|b| !c.rect.overlaps(*b))
                        };
                        choices_for(v, at, size, &scene, true, variants).choices.into_iter().find(&fits).or_else(|| {
                            variants
                                .into_iter()
                                .flatten()
                                .find_map(|t| search_side((v, at), &scene, t, size, steps, Angles::Any, fits))
                        })
                    });
                }
            }
            if (compact || !graph.station_groups.is_empty()) && picked[n].is_none() {
                picked[n] = move_neighbour(&choices, &lists, &mut picked);
            }
        }
    }
    if options.target_aspect_ratio.is_none() && (graph.local_refinements() || room_to_align(&picked)) {
        // Exchanges can change the pressure that drives the spacing
        // solver. Reserve them for a compact layout with fixed tracks.
        if compact {
            exchange::improve(graph, routed, &lists, &mut picked);
        }
        align_sides(&runs, &routed.at, &lists, &mut picked, &transfer, &graph.links);
    }
    for run in &groups {
        for pair in run.nodes.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if let (Some(u), Some(v)) = (picked[a], picked[b]) {
                if u.rect.axis != v.rect.axis || side(run.axis, routed.at[a], u) != side(run.axis, routed.at[b], v) {
                    for &n in &run.nodes {
                        uneven(n);
                    }
                    break;
                }
            }
        }
    }
    let labels = picked
        .into_iter()
        .enumerate()
        .filter_map(|(n, c)| {
            let (station, text, font_scale) = names[n]?;
            if c.is_none() {
                missed(n, lists[n].stage);
            }
            let mut label = c?.label(station, text, size * font_scale);
            label.font_scale = (font_scale != 1.).then_some(font_scale);
            Some(label)
        })
        .collect();
    (labels, continuations)
}

// Feedback uses graph indices so platform merges and translations do
// not change which gaps the spacing solver opens.
pub(crate) fn place_with_feedback(
    network: &Network,
    graph: &Graph,
    routed: &Routed,
    order: &[Vec<usize>],
    options: &Options,
    uneven: impl FnMut(usize),
) -> (Vec<Label>, Vec<usize>) {
    let mut missing = Vec::new();
    let (labels, _) = layout(network, graph, routed, order, options, (&[], |n, _| missing.push(n), false), uneven);
    (labels, missing)
}

pub(crate) fn place_with_continuations(
    network: &Network,
    graph: &Graph,
    routed: &Routed,
    order: &[Vec<usize>],
    options: &Options,
    requests: &[Request],
    uneven: impl FnMut(usize),
) -> (Vec<Label>, Vec<Continuation>, Vec<usize>) {
    let mut missing = Vec::new();
    let (labels, signs) = layout(network, graph, routed, order, options, (requests, |n, _| missing.push(n), false), uneven);
    (labels, signs, missing)
}

pub(crate) fn place_compact(
    network: &Network,
    graph: &Graph,
    routed: &Routed,
    order: &[Vec<usize>],
    options: &Options,
    requests: &[Request],
) -> (Vec<Label>, Vec<Continuation>) {
    layout(network, graph, routed, order, options, (requests, |_, _| {}, true), |_| {})
}

pub(crate) fn place_with_missing(
    network: &Network,
    graph: &Graph,
    routed: &Routed,
    order: &[Vec<usize>],
    options: &Options,
) -> (Vec<Label>, Vec<usize>) {
    place_with_feedback(network, graph, routed, order, options, |_| {})
}

/// Place transfer names first, returning the accepted labels in graph order.
/// Omit a name if no clear, unambiguous position survives.
pub fn place(network: &Network, graph: &Graph, routed: &Routed, order: &[Vec<usize>], options: &Options) -> Vec<Label> {
    place_with_missing(network, graph, routed, order, options).0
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
        let bottom = (0.25 + LEADING * label.text.len().saturating_sub(1) as f64) * size;
        let (s, c) = math::sin_cos(label.angle.to_radians());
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
        math::hypot(x - t * dx, y - t * dy)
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
        let (labels, _) =
            layout(net, graph, routed, order, &options, (&[], |_, stage| reasons[stage as usize] += 1, false), |_| {});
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
            let net = crate::canonical_network(serde_json::from_slice(&bytes).unwrap());
            let graph = graph::build(&net).unwrap();
            let mut options = Options::default();
            let route = |opts: &Options| route::lay_out(&graph, &shape::plan(&graph, opts), opts);
            // Retry local networks that do not route at the default spread.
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
            for g in rows(&graph, &straight_runs(&graph, &routed), &interchanges(&graph, graph.nodes.len())) {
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
    fn obstacle_index_preserves_candidate_order_and_failure_stage() {
        let (_, graph, routed) = grid(4, 12);
        let mut scene = Obstacles::new(&graph, &routed, &[]);
        let choices = |scene: &Obstacles| {
            routed
                .at
                .iter()
                .enumerate()
                .map(|(n, &at)| {
                    let list = positions(n, at, "Central Park", 0.3, scene, n % 2 == 0);
                    let order: Vec<_> =
                        list.choices.iter().map(|c| (c.rect.center, c.rect.axis, c.anchor, c.rows, c.cost)).collect();
                    (list.stage, order)
                })
                .collect::<Vec<_>>()
        };
        let expected = choices(&scene);
        scene.index(graph.nodes.len());
        assert_eq!(choices(&scene), expected);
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
        let groups = rows(&graph, &straight_runs(&graph, &routed), &interchanges(&graph, graph.nodes.len()));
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
    fn a_straight_service_keeps_its_side_past_a_branch() {
        let (mut net, mut graph, mut route) = grid(1, 6);
        for station in &mut net.stations {
            station.name = "A".into();
        }
        net.lines[0].paths[0].pop();
        net.lines.push(Line { id: "branch".into(), paths: vec![vec!["2".into(), "5".into()]], ..Line::default() });
        graph.nodes[2].lines.push(1);
        graph.nodes[5].lines = vec![1];
        graph.edges[4] = graph::Edge { ends: [2, 5], lines: vec![1] };
        route.at[5] = [2., 2.];
        let routed = straight_paths(&graph, route.at);
        let options = Options::default();
        let labels = place(&net, &graph, &routed, &[], &options);
        assert_eq!(labels.len(), 6);
        // Only the transfer has its lower side blocked. Both halves
        // of the through service can follow it above the line.
        assert!(labels[..5].iter().all(|l| name_box(l, options.text_size).center[1] < 0.));
    }

    #[test]
    fn room_for_cross_row_moves_depends_on_placed_names() {
        let name = |width| {
            Some(Choice {
                rect: Rect { center: [0.; 2], half: [width / 2., 0.15], axis: EAST },
                anchor: Anchor::Middle,
                rows: 1,
                cost: 0.,
            })
        };
        // With marker clearance the wider names reach beyond one cell.
        assert!(room_to_align(&[name(1.5), name(1.6)]));
        assert!(!room_to_align(&[name(1.5), name(1.6), None, name(1.6)]));
    }

    #[test]
    fn long_line_keeps_its_side_across_a_transfer() {
        let (mut net, mut graph, mut route) = grid(2, 41);
        for station in &mut net.stations {
            station.name = "A".into();
        }
        // Turn the second line into a branch below the middle of the first.
        net.lines[1].paths[0].insert(0, "20".into());
        graph.nodes[20].lines.push(1);
        graph.edges.push(graph::Edge { ends: [20, 41], lines: vec![1] });
        graph.node_of = (0..net.stations.len()).map(Some).collect();
        for (i, p) in route.at[41..].iter_mut().enumerate() {
            *p = [20., 2. + i as f64];
        }
        let routed = straight_paths(&graph, route.at);
        let options = Options::default();
        let labels = place(&net, &graph, &routed, &[], &options);
        assert_eq!(labels.len(), net.stations.len());
        assert!(labels[..41].iter().all(|l| name_box(l, options.text_size).center[1] < 0.));
    }

    #[test]
    fn a_clear_box_can_still_be_hidden_or_too_close_to_another_stop() {
        let track = Stroke { a: [0.36, -1.], b: [0.36, 1.], normal: EAST, radius: HALF_LINE, ends: [None; 2] };
        let c =
            Choice { rect: Rect { center: [1., 0.], axis: EAST, half: [0.25, 0.1] }, anchor: Anchor::Start, rows: 1, cost: 0. };
        let check = |tracks, markers| Nearby { tracks, markers }.check(0, [0., 0.], c, 0.75 * 0.75, Stage::Clearance);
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
        let picked = assign(&lists, &[0, 1, 1]);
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
    fn names_stay_on_one_side_through_a_transfer_with_a_branch() {
        let (mut net, mut graph, _) = grid(1, 4);
        net.lines[0].paths[0].pop();
        net.lines.push(Line { id: "1".into(), paths: vec![vec!["3".into(), "1".into()]], ..Line::default() });
        graph.nodes[1].lines.push(1);
        graph.nodes[3].lines = vec![1];
        graph.edges[2] = graph::Edge { ends: [3, 1], lines: vec![1] };
        let route = straight_paths(&graph, vec![[0., -3.], [0., 0.], [0., 3.], [4., 0.]]);
        let options = Options::default();
        let labels = place(&net, &graph, &route, &[], &options);
        assert_eq!(labels.len(), 4);
        let x = |l: &Label| name_box(l, options.text_size).center[0];
        assert!(labels[..3].iter().all(|l| x(l) * x(&labels[1]) > 0.));
    }

    #[test]
    fn a_transfer_continues_a_straight_run() {
        let (_, mut graph, _) = grid(1, 5);
        graph.nodes[2].lines = vec![0, 1];
        let route = straight_paths(&graph, (0..5).map(|i| [i as f64, 0.]).collect());
        let rows: Vec<_> = straight_runs(&graph, &route).into_iter().map(|r| r.nodes).collect();
        assert_eq!(rows, [vec![0, 1, 2, 3, 4]]);
    }

    #[test]
    fn tight_spaces_can_use_shorter_rows_without_changing_the_text() {
        assert_eq!(wrap_pair("Central Park"), Some(["Central", "Park"]));
        assert_eq!(pair("Central Park", true), None);
        assert_eq!(pair("Clapham Common North", true), Some(["Clapham", "Common North"]));
        assert_eq!(pair("江城白云站", true), Some(["江城", "白云站"]));
        assert_eq!(pair("东部科技园大道", true), Some(["东部", "科技园大道"]));
        assert_eq!(pair("天安门东站", true), None);
        assert_eq!(wrap_pair("Alexanderplatz"), None);
        assert_eq!(wrap_pair("二重橋前〈丸の内〉"), Some(["二重橋前", "〈丸の内〉"]));
        assert_eq!(wrap_pair("Waterloo"), None);
        assert_eq!(wrap_three("Grand Central Square"), Some(["Grand", "Central", "Square"]));
        assert_eq!(wrap_three("Central Park"), None);
    }

    #[test]
    fn placement_and_walk_clearance_use_each_rows_ink_width() {
        let placed = Typeset::new(["WWWW", "iii", ""], 0.3);
        let drawn = Typeset::drawn(&Label { text: vec!["WWWW".into(), "iii".into()], ..Label::default() }, 0.3);
        assert_eq!(placed.row_widths, drawn.row_widths);
        assert_eq!(placed.half, drawn.half);
        assert!((placed.row_widths[0] - 1.128).abs() < 1e-10);
        assert!((placed.row_widths[1] - 0.45).abs() < 1e-10);
        assert!((placed.half[1] * 2. - (1.1 + 1.15) * 0.3).abs() < 1e-10);
    }

    #[test]
    fn moving_a_name_for_a_walk_keeps_it_on_the_station_side_of_the_track() {
        let at = [0., 0.];
        let mut scene = Obstacles { markers: vec![(0, at)], ..Obstacles::default() };
        let layout = Typeset::new(["A", "", ""], 0.3);
        let fits = |c: &Choice| c.rect.center[0] > 0.75;
        assert!(side_position(0, at, &scene, layout, 0.3, fits).is_some());
        scene.tracks.push(Stroke { a: [0.36, -3.], b: [0.36, 3.], normal: EAST, radius: HALF_LINE, ends: [None; 2] });
        assert!(side_position(0, at, &scene, layout, 0.3, fits).is_none());
    }

    #[test]
    fn a_walk_can_bend_around_a_marker_blocking_the_near_end_of_a_name() {
        let mut walk = Walk { ends: [0, 1], points: vec![[-1., 0.], [1., 0.]] };
        let name = Rect { center: [0., -1.], axis: EAST, half: [0.24, 1.05] };
        let marker = [0., 0.27];
        let radius = 0.048;
        walk.around(&[name], &[(2, marker)], radius, false);
        assert_eq!(walk.points.len(), 3);
        assert_eq!(walk.points[0], [-1., 0.]);
        assert_eq!(walk.points[2], [1., 0.]);
        for &[a, b] in walk.points.array_windows() {
            let d = sub(b, a);
            let t = (dot(sub(marker, a), d) / dot(d, d)).clamp(0., 1.);
            let v = sub(marker, offset(a, d, t, 0.));
            assert!(dot(v, v) > math::square(MARKER + radius));
            let stroke = Stroke { a, b, normal: normal(unit(d).unwrap()), radius, ends: [None; 2] };
            assert!(!Blocked::new(name, &stroke).contains(0., 0.));
        }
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
        assert_eq!(split_name("一二三四五六站"), None);
        assert_eq!(split_name("一二三四五大道东"), Some(["一二三四五", "大道东"]));
        assert_eq!(split_name("一二三四五公园"), Some(["一二三四五", "公园"]));
        assert_eq!(split_name("一二三四五广场"), Some(["一二三四五", "广场"]));
        assert_eq!(split_name("一二三四五六七"), None);
    }

    #[test]
    fn a_walking_link_can_push_the_whole_row_to_the_other_side() {
        let run = Run { axis: EAST, nodes: vec![0, 1] };
        let at = [[0., 0.], [2., 0.], [0., 2.]];
        let lists = at.map(|[x, y]| Positions {
            choices: [0.5, -0.5]
                .map(|dy| Choice {
                    rect: Rect { center: [x, y + dy], half: [0.2, 0.1], axis: EAST },
                    anchor: Anchor::Middle,
                    rows: 1,
                    cost: 0.,
                })
                .to_vec(),
            stage: Stage::Labels,
        });
        let mut picked = lists.each_ref().map(|list| Some(list.choices[0]));
        align_sides(&[run], &at, &lists, &mut picked, &[true, false, true], &[[0, 2]]);
        assert!(picked[..2].iter().all(|c| c.unwrap().rect.center[1] < 0.));
    }

    #[test]
    fn blocked_intervals_need_only_one_change_of_side() {
        let run = Run { axis: EAST, nodes: (0..6).collect() };
        let at: Vec<_> = run.nodes.iter().map(|&n| [n as f64, 0.]).collect();
        let choice = |n: usize, y| Choice {
            rect: Rect { center: [at[n][0], y], half: [0.2, 0.1], axis: EAST },
            anchor: Anchor::Middle,
            rows: 1,
            cost: 0.,
        };
        let mut picked = [1., -1., 1., -1., 1., -1.].into_iter().enumerate().map(|(n, y)| Some(choice(n, y))).collect::<Vec<_>>();
        let lists: Vec<_> = (0..6)
            .map(|n| Positions {
                choices: match n {
                    0 | 2 => vec![choice(n, 1.)],
                    3 | 5 => vec![choice(n, -1.)],
                    _ => vec![choice(n, 1.), choice(n, -1.)],
                },
                stage: Stage::Labels,
            })
            .collect();
        align_sides(&[run], &at, &lists, &mut picked, &[true; 6], &[]);
        let offsets: Vec<_> = picked.into_iter().map(|c| c.unwrap().rect.center[1]).collect();
        assert_eq!(offsets, [1., 1., 1., -1., -1., -1.]);
    }

    #[test]
    fn a_change_of_side_cannot_cost_a_name() {
        let run = Run { axis: [0., 1.], nodes: vec![0, 1] };
        let at = [[0., 0.], [0., 2.]];
        let mut picked = [[1., 0.], [-1., 2.]].map(|center| {
            Some(Choice { rect: Rect { center, half: [0.5, 0.2], axis: EAST }, anchor: Anchor::Start, rows: 1, cost: 0. })
        });
        let mut lists = picked.map(|p| Positions { choices: p.into_iter().collect(), stage: Stage::Labels });
        refit(&run, &at, &mut lists, &mut picked, &[1, 1]);
        assert!(picked.iter().all(Option::is_some));
    }

    #[test]
    fn the_busiest_transfer_gets_the_only_clear_position() {
        let lists = [1, 2, 5].map(|_| Positions {
            choices: vec![Choice {
                rect: Rect { center: [1., 0.], half: [0.5, 0.2], axis: EAST },
                anchor: Anchor::Start,
                rows: 1,
                cost: 0.,
            }],
            stage: Stage::Labels,
        });
        let picked = assign(&lists, &[1, 2, 5]);
        assert_eq!(picked.iter().map(Option::is_some).collect::<Vec<_>>(), [false, false, true]);
    }

    #[test]
    fn wrapping_balances_the_ink_on_each_row() {
        // The spaces between rows have no width after the split.
        assert_eq!(wrap_pair("North        City Hall"), Some(["North", "City Hall"]));
        assert_eq!(wrap_pair("中 山"), None);
        assert_eq!(wrap_three("上海 地铁 站"), None);
        assert_eq!(wrap_pair("中公园"), None);
    }
}
