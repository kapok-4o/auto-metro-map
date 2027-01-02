//! Draw in screen coordinates. In particular, the right normal of an eastbound
//! track points down, and a positive turn sweeps clockwise.

use crate::model::{Anchor, Label, Map, MapLine, MapStation, PaperOmissions, Point, Track};
use crate::text::{text_width, LEADING};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
#[cfg(test)]
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::{self, Write};

mod legend;
mod schematic;
pub use schematic::name_stats;
pub(crate) use schematic::{EditInk, StationInk};
mod signs;
mod stations;
mod tracks;
pub mod wayfinding;

use legend::legend;
pub(crate) use schematic::walking::trial_walks;
pub use schematic::walking::{walk_metrics, WalkMetrics};
use signs::signs;
use stations::{station, terminal, walks};
pub(crate) use tracks::river;
use tracks::{key, tracks, Arm, Junctions};

pub(crate) const DEFAULT_SCALE: f64 = 40.;
pub(crate) const MIN_SEGMENT_PX: f64 = 0.001;

// Follow the same two steps as the SVG writer. A point can survive
// coalescing in courses but still print at the preceding coordinate.
pub(crate) fn visible_hop(points: &[Point]) -> bool {
    let Some((&first, rest)) = points.split_first() else { return false };
    let mut last = pixels(first, DEFAULT_SCALE);
    let start = last.map(hundredths);
    for &p in rest {
        let next = pixels(p, DEFAULT_SCALE);
        if distance(last, next) < MIN_SEGMENT_PX {
            continue;
        }
        if next.map(hundredths) != start {
            return true;
        }
        last = next;
    }
    false
}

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
            scale: DEFAULT_SCALE,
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
    fn linear(self) -> [f64; 3] {
        self.0.map(|v| {
            let c = f64::from(v) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                crate::math::powf((c + 0.055) / 1.055, 2.4)
            }
        })
    }

    fn light(self) -> f64 {
        let [r, g, b] = self.linear();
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

    fn high_contrast_lettering(self) -> &'static str {
        let light = self.light();
        let black = (light + 0.05) / 0.05;
        let white = 1.05 / (light + 0.05);
        if black >= white {
            "#000"
        } else {
            "#fff"
        }
    }

    // Keep the hue by mixing toward black or white. Only the hairline
    // under the original route colour uses this shade.
    fn edge(self, light: f64, paper: f64) -> Option<Self> {
        if (light.max(paper) + 0.05) >= 3. * (light.min(paper) + 0.05) {
            return None;
        }
        let dark = paper < 0.18;
        (1..=16)
            .map(|step| {
                Self(self.0.map(|v| {
                    let v = u16::from(v);
                    ((v * (16 - step) + if dark { 255 * step } else { 0 }) / 16) as u8
                }))
            })
            .find(|shade| {
                let y = shade.light();
                y.max(paper) + 0.05 >= 3. * (y.min(paper) + 0.05)
            })
    }

    fn on(self, background: Self) -> Self {
        let base = background.light();
        if base < 0.18 {
            // Lift black to neutral grey on dark paper. An outline would
            // widen that lane and cover its neighbour in a shared bundle.
            let contrast = if self.0 == [0; 3] { 5.0 } else { 3.0 };
            let target = (contrast * (base + 0.05)).min(1.05);
            for step in 0..=20 {
                let mixed = Self(self.0.map(|v| v + ((255 - u16::from(v)) * step / 20) as u8));
                if mixed.light() + 0.05 >= target {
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

// Validate once per service. Preserve the exact input spelling, even
// for short hex and uppercase digits. Never copy arbitrary CSS into SVG.
#[derive(Clone, Default)]
struct LinePaint<'a> {
    color: Cow<'a, str>,
    edge: Option<Color>,
    lettering: &'static str,
    construction: bool,
}

impl<'a> LinePaint<'a> {
    fn new(line: &'a MapLine, ink: Color, bg: Color, transit: bool, construction: bool, high_contrast: bool) -> Self {
        let parsed = Color::parse(&line.color);
        let color = parsed.unwrap_or(ink);
        if !transit {
            let color = color.on(bg);
            return Self {
                color: color.to_string().into(),
                edge: None,
                lettering: if high_contrast { color.high_contrast_lettering() } else { color.lettering() },
                construction,
            };
        }
        let light = color.light();
        Self {
            color: if parsed.is_some() { Cow::Borrowed(&line.color) } else { ink.to_string().into() },
            edge: color.edge(light, bg.light()),
            lettering: if high_contrast {
                color.high_contrast_lettering()
            } else if light > 0.179 {
                "#000"
            } else {
                "#fff"
            },
            construction,
        }
    }

    // Use the outer width for both strokes so an inset colour and its
    // contrast edge break at the same places, even on the inside of a bend.
    fn dashes(&self, out: &mut impl Write, width: f64) {
        if self.construction {
            let _ = write!(out, r#" stroke-dasharray="{} {}" stroke-linecap="butt""#, Num(3. * width), Num(2. * width));
        }
    }
}

// Quantize only when writing SVG. Rounding directions before offsetting a
// bundle would make adjacent lanes drift apart on long segments.
struct Num(f64);

fn hundredths(value: f64) -> i64 {
    (value * 100.0).round() as i64
}

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = hundredths(self.0);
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

#[cfg(test)]
thread_local! {
    static ESCAPE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn escape(s: &str) -> String {
    #[cfg(test)]
    ESCAPE_CALLS.set(ESCAPE_CALLS.get() + 1);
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
    crate::math::hypot(b[0] - a[0], b[1] - a[1])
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

    fn nearest(self, [x, y]: Point) -> Point {
        [x.clamp(self.min[0], self.max[0]), y.clamp(self.min[1], self.max[1])]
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
#[derive(Clone, Copy)]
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
    station: String,
    bounds: Rect,
    axis: Point,
    half: Point,
    ink_half: Point,
}

impl NameBox {
    // The widest separating gap on either rectangle's axes measures
    // how much room remains for the eye to distinguish adjacent names.
    fn separation(&self, rect: Rect) -> f64 {
        let d = delta(rect.center(), self.bounds.center());
        let mut gap = f64::NEG_INFINITY;
        for axis in [[1., 0.], [0., 1.], self.axis, right(self.axis)] {
            let extent = self.half[0] * dot(axis, self.axis).abs() + self.half[1] * dot(axis, right(self.axis)).abs();
            gap = gap.max(dot(d, axis).abs() - extent - rect.reach(axis));
        }
        gap
    }

    fn hits(&self, rect: Rect) -> bool {
        if !self.bounds.overlaps(rect) {
            return false;
        }
        let d = delta(rect.center(), self.bounds.center());
        [self.axis, right(self.axis)].into_iter().zip(self.half).all(|(axis, half)| dot(d, axis).abs() <= rect.reach(axis) + half)
    }

    fn ink_extent(&self, axis: Point) -> f64 {
        self.ink_half[0] * dot(axis, self.axis).abs() + self.ink_half[1] * dot(axis, right(self.axis)).abs()
    }
}

fn names_clear(names: &[NameBox], gap: f64) -> bool {
    let mut rows: Vec<_> = names.iter().collect();
    rows.sort_unstable_by(|a, b| a.bounds.min[0].total_cmp(&b.bounds.min[0]));
    for (i, a) in rows.iter().enumerate() {
        for &b in rows[i + 1..].iter().take_while(|b| b.bounds.min[0] < a.bounds.max[0] + gap) {
            if a.station == b.station || a.bounds.min[1] > b.bounds.max[1] + gap || b.bounds.min[1] > a.bounds.max[1] + gap {
                continue;
            }
            let d = delta(a.bounds.center(), b.bounds.center());
            if [a.axis, right(a.axis), b.axis, right(b.axis)]
                .into_iter()
                .all(|axis| dot(d, axis).abs() < a.ink_extent(axis) + b.ink_extent(axis) + gap)
            {
                return false;
            }
        }
    }
    true
}

// Measure collision geometry without constructing markup for every candidate.
struct Markup(Option<String>);

impl Default for Markup {
    fn default() -> Self {
        Self(Some(String::new()))
    }
}

impl Markup {
    fn is_enabled(&self) -> bool {
        self.0.is_some()
    }

    fn push_str(&mut self, text: &str) {
        if let Some(body) = &mut self.0 {
            body.push_str(text);
        }
    }

    fn push(&mut self, ch: char) {
        if let Some(body) = &mut self.0 {
            body.push(ch);
        }
    }
}

impl Write for Markup {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push_str(text);
        Ok(())
    }

    fn write_fmt(&mut self, args: fmt::Arguments<'_>) -> fmt::Result {
        if let Some(body) = &mut self.0 {
            body.write_fmt(args)
        } else {
            Ok(())
        }
    }
}

#[derive(Default)]
struct Drawing<'a> {
    config: Option<&'a dyn RenderConfig>,
    paper_color: Option<Color>,
    rails: Vec<Rail>,
    routes: Vec<wayfinding::Route>,
    audit_rails: bool,
    walk_rails: Vec<Rail>,
    connectors: Vec<Rail>,
    body: Markup,
    badges: Vec<[usize; 2]>,
    missing_badges: Vec<[usize; 2]>,
    drawn_walks: Vec<[usize; 2]>,
    anchors: Vec<Point>,
    // Split platforms have several painted islands but only one walk anchor.
    station_centers: Vec<Point>,
    occupied: Vec<Rect>,
    names: Vec<NameBox>,
    name_area: f64,
    edit_markers: Vec<schematic::Marker>,
    schematic: bool,
    name_ground: Option<&'static str>,
    #[cfg(test)]
    painted: Vec<Label>,
}

impl Drawing<'_> {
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

fn label(drawing: &mut Drawing, label: &Label, scale: f64, size: f64, hub: bool) {
    let base = size;
    let size = label.size(base);
    let at = pixels(label.at, scale);
    let [x, y] = at.map(Num);
    let angle = if label.angle.is_finite() { label.angle % 360.0 } else { 0.0 };
    let (sin, cos) = crate::math::sin_cos(angle.to_radians());
    let rtl = drawing.config.is_some_and(|config| config.is_rtl(&label.station));
    // SVG start/end follow the reading direction. The layout factor stays
    // relative to the physical left edge, including on a rotated baseline.
    let (anchor, factor) = match label.anchor {
        Anchor::Start => (if rtl { "end" } else { "start" }, 0.0),
        Anchor::Middle => ("middle", 0.5),
        Anchor::End => (if rtl { "start" } else { "end" }, 1.0),
    };
    // unicode-bidi is not inherited. Isolate each tspan independently.
    let bidi = if rtl { r#" direction="rtl" unicode-bidi="isolate""# } else { "" };
    let _ = write!(drawing.body, r#"<text x="{x}" y="{y}" text-anchor="{anchor}"{bidi}"#);
    if let Some(color) = drawing.name_ground {
        let _ = write!(drawing.body, r#" stroke="{color}""#);
    }
    if hub {
        drawing.body.push_str(if drawing.schematic { r#" font-weight="600""# } else { r#" font-weight="700""# });
    }
    if size != base && drawing.schematic {
        let _ = write!(drawing.body, r#" font-size="{}""#, Num(size));
    } else if size != base {
        let _ = write!(
            drawing.body,
            r#" font-size="{}" stroke-width="{}""#,
            Num(size),
            Num(size * if drawing.paper_color.is_some() { 0.13 } else { 0.25 })
        );
    }
    if angle != 0.0 {
        let _ = write!(drawing.body, r#" transform="rotate({} {x} {y})""#, Num(angle));
    }
    let single = label.text.len() == 1;
    if !single {
        drawing.body.push('>');
    }
    let mut widest = 0_f64;
    for (i, row) in label.text.iter().enumerate() {
        let dy = i as f64 * LEADING * size;
        let size = label.row_size(i, size);
        let w = crate::text::text_width(row, size);
        widest = widest.max(w);
        if drawing.body.is_enabled() {
            if !single {
                let _ = write!(drawing.body, r#"<tspan x="{x}" y="{}"{bidi}"#, Num(at[1] + dy));
            }
            if label.bilingual && i == 1 {
                let weight = if drawing.schematic {
                    if hub {
                        600
                    } else {
                        500
                    }
                } else {
                    400
                };
                let _ = write!(drawing.body, r#" font-size="{}" font-weight="{weight}""#, Num(size));
            }
            // Give each row its own length so a fallback font uses the same
            // horizontal space that placement and collision checks reserved.
            if w > 0.0 && !drawing.schematic {
                let _ = write!(drawing.body, r#" textLength="{}" lengthAdjust="spacingAndGlyphs""#, Num(w));
            }
            drawing.body.push('>');
            drawing.body.push_str(&escape(row));
            if !single {
                drawing.body.push_str("</tspan>");
            }
        }
        let center = along(along(at, [cos, sin], w * (0.5 - factor)), [-sin, cos], dy - size * 0.3);
        let (s, c) = (sin.abs(), cos.abs());
        let half = [w * 0.5 + size * 0.18, size * 0.88];
        let extent = [dot(half, [c, s]), dot(half, [s, c])];
        let bounds = Rect::centered(center, extent.map(|v| 2.0 * v));
        drawing.names.push(NameBox {
            station: label.station.clone(),
            bounds,
            axis: [cos, sin],
            half,
            ink_half: [w * 0.5, size * 0.5],
        });
    }
    drawing.name_area += widest * crate::text::name_height(label.text.len(), size);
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
    [(badge_text_width(line, size) + size * 0.85).max(size * 1.75), size * 1.55]
}

fn badge_text_width(line: &MapLine, size: f64) -> f64 {
    text_width(short(line), size * 1.05)
}

fn badge(out: &mut impl Write, line: &MapLine, paint: &LinePaint, [x, y]: Point, size: f64, modern: bool) {
    let [w, h] = badge_size(line, size);
    let _ = out.write_str("<rect");
    if modern {
        let _ = write!(out, r#" data-badge="{}""#, escape(&line.id));
    }
    let color = &paint.color;
    let _ = write!(
        out,
        r#" x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{color}"/><text x="{}" y="{}" text-anchor="middle" font-weight="700" font-size="{}" textLength="{}" lengthAdjust="spacingAndGlyphs" fill="{}">{}</text>"#,
        Num(x - w / 2.0),
        Num(y - h / 2.0),
        Num(w),
        Num(h),
        Num(size * 0.36),
        Num(x),
        Num(y + size * 0.35),
        Num(size),
        Num(badge_text_width(line, size)),
        paint.lettering,
        escape(short(line))
    );
}

fn continuations(drawing: &mut Drawing, map: &Map, colors: &[LinePaint], scale: f64, size: f64) {
    use crate::{continuation, label::continuation_boxes};
    if map.continuations.is_empty() {
        return;
    }
    drawing.body.push_str(r#"<g id="continuations">"#);
    for sign in &map.continuations {
        let (Some(color), Some(head), Some(boxes)) =
            (colors.get(sign.line), continuation::head(sign.shaft), continuation_boxes(sign, size / scale))
        else {
            continue;
        };
        let color = &color.color;
        let [[x, y], [u, v]] = sign.shaft.map(|p| pixels(p, scale).map(Num));
        let [[a, b], [c, d], [e, f]] = head.map(|p| pixels(p, scale).map(Num));
        let _ = write!(
            drawing.body,
            r#"<g data-toward="{}"><path d="M{x} {y}L{u} {v}" stroke="{color}" stroke-width="{}" stroke-linecap="round"/><path d="M{a} {b}L{c} {d}L{e} {f}Z" fill="{color}"/>"#,
            escape(&sign.toward),
            Num(2. * continuation::SHAFT_RADIUS * scale),
        );
        let size = size * continuation::TEXT_SCALE;
        let [x, y] = pixels(sign.at, scale);
        let _ = write!(
            drawing.body,
            r#"<text x="{}" y="{}" text-anchor="middle" font-size="{}" textLength="{}" lengthAdjust="spacingAndGlyphs">{}</text></g>"#,
            Num(x),
            Num(y + 0.3 * size),
            Num(size),
            Num(text_width(&sign.text, size)),
            escape(&sign.text),
        );
        drawing.occupied.extend(boxes.map(|r| {
            let dimensions = [[1., 0.], [0., 1.]].map(|axis| 2. * scale * r.extent(axis));
            Rect::centered(pixels(r.center, scale), dimensions)
        }));
    }
    drawing.body.push_str("</g>");
}

fn platforms(map: &Map, colors: &[LinePaint], theme: Ink, drawing: &mut Drawing) -> (Junctions, Vec<crate::label::Walk>) {
    let Ink { scale, width, ink, bg, .. } = theme;
    let ends = tracks(drawing, map, colors, scale, width);
    let mut visible = stations::visible_walks(map);
    let linked: BTreeSet<_> = visible.iter().flatten().copied().collect();
    let grouped: BTreeSet<_> = map.station_groups.iter().flatten().copied().collect();
    if !map.station_groups.is_empty() {
        // Paint the link over the tracks' white casing, under both circles.
        let mut internal = Vec::new();
        visible.retain(|&ends| {
            if !map.internal_link(ends) {
                return true;
            }
            internal.push(crate::label::Walk { ends, points: ends.map(|i| map.stations[i].at).to_vec() });
            false
        });
        let paths = walks(drawing, &internal, scale, width, ink, bg, true);
        drawing.body.push_str(&paths);
    }
    drawing.body.push_str(r##"<g id="stations" fill="#fff" stroke="#192230">"##);
    let mut anchors = Vec::with_capacity(map.stations.len());
    for (i, s) in map.stations.iter().enumerate() {
        let at = pixels(s.at, scale);
        let arms = if grouped.contains(&i) { &[][..] } else { ends.get(&key(at)).map_or(&[][..], Vec::as_slice) };
        let first = drawing.occupied.len();
        anchors.push(station(drawing, s, at, arms, width, linked.contains(&i) || grouped.contains(&i)));
        if map.style == crate::Style::Schematic {
            let islands = &drawing.occupied[first..];
            let sum = islands.iter().fold([0.; 2], |acc, b| along(acc, b.center(), 1.));
            drawing.station_centers.push(sum.map(|x| x / islands.len() as f64));
        }
    }
    let links: Vec<_> = visible
        .into_iter()
        .map(|ends| crate::label::Walk { ends, points: ends.map(|i| anchors[i].map(|x| x / scale)).to_vec() })
        .collect();
    drawing.anchors = anchors;
    (ends, links)
}

// Include offset lanes, the sag of each curved segment and the actual
// platform anchors of walking connections in the final typesetting pass.
pub(crate) fn strokes(map: &Map, size: f64) -> Vec<(Point, Point, f64)> {
    let scale = DEFAULT_SCALE;
    let width = crate::text::pitch(size) * scale * map.pen_scale();
    let bg = Color([255; 3]);
    let theme = Ink { bg, ink: bg, scale, width, size: size * scale };
    let mut drawing = Drawing { paper_color: Some(bg), body: Markup(None), ..Drawing::default() };
    let (_, mut links) = platforms(map, &vec![LinePaint::default(); map.lines.len()], theme, &mut drawing);
    let mut out: Vec<_> =
        drawing.rails.into_iter().map(|r| (r.a.map(|x| x / scale), r.b.map(|x| x / scale), r.radius / scale)).collect();
    // Leave a route around a crowded name even if the enlarged name
    // next door would otherwise occupy the only available detour.
    out.extend(links.iter().map(|walk| (walk.points[0], walk.points[1], 0.41 * width / scale)));
    let _ = crate::label::avoid_walks(map, &mut links, width / scale, size);
    for walk in links.iter().filter(|w| w.points.len() > 2) {
        out.extend(walk.points.array_windows().map(|&[a, b]| (a, b, 0.41 * width / scale)));
    }
    out
}

// Try visible corners of several names together when the direct transfer
// and the short detours around a single name are all obstructed.
pub(crate) fn route_walk(
    walk: &mut crate::label::Walk,
    boxes: &[crate::label::Rect],
    stops: &[(usize, Point)],
    radius: f64,
    u: f64,
) {
    let clear = |a, b| {
        !boxes.iter().any(|r| r.intersects_track([a, b], radius + 0.04 * u))
            && !stops.iter().any(|&(i, p)| !walk.ends.contains(&i) && point_distance(p, a, b) < radius + u)
    };
    let &[a, b] = walk.points.as_slice() else { return };
    if boxes.iter().any(|r| r.intersects_track([a, b], radius)) {
        // A second label can obstruct both corners of the first one.
        // Search their visible corners together, with a local length cap.
        let cap = distance(a, b) + 36. * u;
        let mut points = vec![a, b];
        for r in boxes {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    let q = along(
                        along(r.center, r.axis, x * (r.half[0] + radius + 0.35 * u)),
                        right(r.axis),
                        y * (r.half[1] + radius + 0.35 * u),
                    );
                    if distance(q, a) + distance(q, b) < cap && points.len() < 128 {
                        points.push(q);
                    }
                }
            }
        }
        for &(_, p) in stops {
            if distance(p, a) + distance(p, b) >= cap {
                continue;
            }
            for k in 0..8 {
                let (s, c) = crate::math::sin_cos(k as f64 * std::f64::consts::FRAC_PI_4);
                if points.len() < 192 {
                    points.push(along(p, [c, s], radius + 1.35 * u));
                }
            }
        }
        let mut cost = vec![cap; points.len()];
        let mut done = vec![false; points.len()];
        let mut prev = vec![0; points.len()];
        cost[0] = 0.;
        while let Some(i) = (0..points.len()).filter(|&i| !done[i] && cost[i] < cap).min_by(|&i, &j| cost[i].total_cmp(&cost[j]))
        {
            if i == 1 {
                let mut path = vec![b];
                let mut k = i;
                while k != 0 {
                    k = prev[k];
                    path.push(points[k]);
                }
                path.reverse();
                walk.points = path;
                break;
            }
            done[i] = true;
            for j in 1..points.len() {
                let next = cost[i] + distance(points[i], points[j]);
                if !done[j] && next < cost[j] && clear(points[i], points[j]) {
                    prev[j] = i;
                    cost[j] = next;
                }
            }
        }
    }
}

// Finish placing every map feature before looking for room for the legend.
fn network(map: &Map, colors: &[LinePaint], theme: Ink, drawing: &mut Drawing, paper: bool) -> String {
    let Ink { scale, width, size, ink, bg } = theme;
    let (ends, mut links) = platforms(map, colors, theme, drawing);
    let labels = crate::label::avoid_walks(map, &mut links, width / scale, size / scale);
    let paths = walks(drawing, &links, scale, width, ink, bg, false);
    #[cfg(test)]
    drawing.painted.extend_from_slice(&labels);
    let _ = write!(
        drawing.body,
        r#"</g><g id="labels" xml:space="preserve" stroke="{bg}" stroke-width="{}" stroke-linejoin="round" paint-order="stroke fill">"#,
        Num(size * if drawing.paper_color.is_some() { 0.13 } else { 0.25 })
    );
    let hubs: BTreeSet<_> = map
        .stations
        .iter()
        .filter(|s| s.lines.len() > 1)
        .chain(map.links.iter().flatten().filter_map(|&n| map.stations.get(n)))
        .map(|s| s.id.as_str())
        .collect();
    for l in labels.iter() {
        let strong = hubs.contains(l.station.as_str());
        label(drawing, l, scale, size, strong);
    }
    drawing.body.push_str("</g>");
    continuations(drawing, map, colors, scale, size);
    signs(drawing, &ends, map, colors, theme, paper);
    paths
}

#[derive(Clone, Copy)]
struct Ink {
    scale: f64,
    width: f64,
    size: f64,
    bg: Color,
    ink: Color,
}

struct Page<'a> {
    drawing: Drawing<'a>,
    walks: String,
    water_bounds: Rect,
    bounds: Rect,
    nominal: Rect,
    ink: Ink,
}

fn page(map: &Map, theme: &Theme, target: Option<f64>, emit: bool, position: LegendPosition) -> Page<'static> {
    page_with(map, theme, target, if emit { schematic::Pass::Paint } else { schematic::Pass::Measure }, position, None)
}

fn page_with<'a>(
    map: &Map,
    theme: &Theme,
    target: Option<f64>,
    pass: schematic::Pass,
    position: LegendPosition,
    config: Option<&'a dyn RenderConfig>,
) -> Page<'a> {
    let emit = pass == schematic::Pass::Paint;
    let defaults = Theme::default();
    let scale = positive(theme.scale, defaults.scale);
    let modern = map.style == crate::Style::Transit;
    let width = if modern && theme.line_width == defaults.line_width {
        crate::text::pitch(positive(theme.text_size, defaults.text_size)) * scale
    } else {
        (positive(theme.line_width, defaults.line_width) * scale).max(0.1)
    };
    let size = (positive(theme.text_size, defaults.text_size) * scale).max(0.1);
    if map.style == crate::Style::Schematic {
        let palette = schematic::Palette::new(theme);
        let ink = Ink { scale, width: width * map.pen_scale(), size, bg: palette.bg, ink: palette.ink };
        return schematic::page(map, ink, palette, pass, position, config);
    }
    let bg = Color::parse(&theme.background).unwrap_or(Color([255; 3]));
    let ink = Color::parse(&theme.ink).unwrap_or(Color([28, 28, 30])).on(bg);
    let colors: Vec<_> = if emit {
        map.lines
            .iter()
            .map(|line| {
                LinePaint::new(
                    line,
                    ink,
                    bg,
                    modern,
                    config.is_some_and(|c| c.is_under_construction(&line.id)),
                    config.is_some_and(RenderConfig::high_contrast_badges),
                )
            })
            .collect()
    } else {
        vec![LinePaint::default(); map.lines.len()]
    };
    let ink = Ink { scale, width: width * map.pen_scale(), size, bg, ink };
    let mut drawing = Drawing {
        config,
        paper_color: modern.then_some(bg),
        body: if emit { Markup::default() } else { Markup(None) },
        ..Drawing::default()
    };
    let walks = network(map, &colors, ink, &mut drawing, target.is_some());
    let margin = size.max(width) * if modern { 1.25 } else { 1.7 };
    // Water ends at the network margin even if the legend needs more space.
    let foreground = drawing.bounds();
    let water_bounds = foreground.grow(margin);
    let paper = target.map(|ratio| (ratio, margin));
    let (ordinary_legend, heading) = if !emit && map.legend.routing && position == LegendPosition::Auto {
        (legend::trial(&mut drawing, map, size, foreground, paper), None)
    } else {
        (
            legend(&mut drawing, map, &colors, size, foreground, paper, position),
            legend::header(&mut drawing, map, legend::type_size(foreground, size), margin),
        )
    };
    if modern && emit && !config.is_some_and(RenderConfig::midline_badges) {
        signs::repeat(&mut drawing, map, &colors, ink, foreground);
    }
    let nominal = ordinary_legend.into_iter().chain(heading).fold(foreground, Rect::union).grow(margin);
    let mut bounds = drawing.bounds().grow(margin);
    if let Some(target) = target.filter(|_| map.aspect.is_some() && !map.legend.is_empty()) {
        // A finished, explicitly sized sheet may spend a little more room
        // outside the drawing. Search candidates still have to fit the
        // physical diagram and the route key before this allowance applies.
        let [w, h] = delta(bounds.max, bounds.min);
        let (axis, extra) = if w / h < target { (0, 0.975 * target * h - w) } else { (1, w / (1.025 * target) - h) };
        if extra > 0. && extra <= 0.25 * [w, h][axis] {
            bounds.min[axis] -= extra * 0.5;
            bounds.max[axis] += extra * 0.5;
        }
    }
    Page { drawing, walks, water_bounds, bounds, nominal, ink }
}

// Absorb small differences from typesetting and the legend at the edge
// of the sheet. More distant proportions need a different layout.
fn paper(mut bounds: Rect, target: Option<f64>, final_margin: bool) -> Rect {
    let [w, h] = delta(bounds.max, bounds.min);
    if let Some(target) = target.filter(|r| r.is_finite() && *r > 0.) {
        let factor = w / h / target;
        let ratio = if (1. / 1.015..=1.015).contains(&factor) {
            target
        } else if final_margin && factor > 1. && factor <= 1.07 {
            (w / h).min(target * 1.027)
        } else if final_margin && (1. / 1.07..1.).contains(&factor) {
            (w / h).max(target * 0.973)
        } else {
            return bounds;
        };
        let (axis, extra) = if ratio > w / h { (0, h * ratio - w) } else { (1, w / ratio - h) };
        if extra > 0. {
            bounds.min[axis] -= extra * 0.5;
            bounds.max[axis] += extra * 0.5;
        }
    }
    bounds
}

pub(crate) struct PageDetails {
    // Painted platform centres in pixels, in station order.
    pub anchors: Vec<Point>,
    pub size: Point,
    pub nominal_size: Point,
    pub name_area: f64,
    pub badges: Vec<[usize; 2]>,
    pub walks: Vec<[usize; 2]>,
    pub missing_badges: Vec<[usize; 2]>,
}

impl PageDetails {
    pub(crate) fn label_fill(&self, target: Option<f64>) -> f64 {
        let [w, h] = page_size(self.size, target);
        if w > 0. && h > 0. {
            self.name_area / (w * h)
        } else {
            0.
        }
    }

    pub(crate) fn omissions(&self, map: &Map) -> Option<PaperOmissions> {
        let termini = self
            .missing_badges
            .iter()
            .map(|&[station, line]| [map.stations[station].id.clone(), map.lines[line].id.clone()])
            .collect::<Vec<_>>();
        let walks = map
            .protected_walks
            .iter()
            .filter(|pair| !self.walks.contains(pair))
            .filter_map(|&[a, b]| Some([map.stations.get(a)?.id.clone(), map.stations.get(b)?.id.clone()]))
            .collect::<Vec<_>>();
        (!termini.is_empty() || !walks.is_empty()).then_some(PaperOmissions { termini, walks })
    }
}

// Width trials must use the unadjusted names for every layout style.
pub(crate) fn schematic_trial_width(map: &Map, text_size: f64) -> f64 {
    let (local, _) = local_map(map, DEFAULT_SCALE);
    let theme = Theme { text_size, ..Theme::default() };
    page_with(&local, &theme, None, schematic::Pass::Trial, LegendPosition::Auto, None).details().size[0]
}

fn measure_page(map: &Map, text_size: f64, target: Option<f64>) -> Page<'static> {
    let (local, _) = local_map(map, DEFAULT_SCALE);
    page(&local, &Theme { text_size, ..Theme::default() }, target, false, LegendPosition::Auto)
}

impl Page<'_> {
    fn details(self) -> PageDetails {
        PageDetails {
            size: delta(self.bounds.max, self.bounds.min),
            nominal_size: delta(self.nominal.max, self.nominal.min),
            name_area: self.drawing.name_area,
            anchors: self.drawing.anchors,
            badges: self.drawing.badges,
            walks: self.drawing.drawn_walks,
            missing_badges: self.drawing.missing_badges,
        }
    }
}

pub(crate) fn page_details(map: &Map, text_size: f64, target: Option<f64>) -> PageDetails {
    measure_page(map, text_size, target).details()
}

pub(crate) fn compact_page_details(map: &Map, text_size: f64, target: Option<f64>) -> Option<PageDetails> {
    let (page, clear) = page_with_name_clearance(map, text_size, target);
    clear.then_some(page)
}

pub(crate) fn page_with_name_clearance(map: &Map, text_size: f64, target: Option<f64>) -> (PageDetails, bool) {
    let page = measure_page(map, text_size, target);
    // Check the names after labels have made room for walking links.
    // The extra thousandth of a cell covers SVG coordinate rounding.
    let gap = (2. * crate::label::PAD + 0.001) * DEFAULT_SCALE;
    let clear = names_clear(&page.drawing.names, gap);
    (page.details(), clear)
}

pub(crate) fn fitted_aspect([w, h]: Point, target: f64) -> f64 {
    let [w, h] = page_size([w, h], Some(target));
    w / h
}

pub(crate) fn page_size(size: Point, target: Option<f64>) -> Point {
    rounded_page_size(size, target, true)
}

// Compare the underlying geometry before spending the last bit of room
// at the edge of the sheet.
pub(crate) fn search_page_size(size: Point, target: f64) -> Point {
    rounded_page_size(size, Some(target), false)
}

fn rounded_page_size(size: Point, target: Option<f64>, final_margin: bool) -> Point {
    let bounds = paper(Rect::between([0.; 2], size), target, final_margin);
    delta(bounds.max, bounds.min).map(|n| hundredths(n) as f64 / 100.)
}

// Keep painted coordinates below a range where browsers can lose subpixel
// precision. An integral shift preserves grid and pixel rounding.
fn local_map(map: &Map, scale: f64) -> (std::borrow::Cow<'_, Map>, Point) {
    let at = map.stations.iter().map(|s| &s.at).chain(map.tracks.iter().flat_map(|t| &t.points));
    let origin = at.into_iter().find(|p| p.iter().all(|v| v.is_finite())).copied().unwrap_or([0.; 2]);
    let origin = origin.map(|v| if (v * scale).abs() > 65_536. { v.round() } else { 0. });
    if origin == [0.; 2] {
        return (std::borrow::Cow::Borrowed(map), origin);
    }
    let mut map = map.clone();
    let shift = |point: &mut Point| *point = delta(*point, origin);
    map.stations.iter_mut().for_each(|s| shift(&mut s.at));
    map.tracks.iter_mut().flat_map(|t| &mut t.points).for_each(shift);
    map.labels.iter_mut().for_each(|l| shift(&mut l.at));
    for sign in &mut map.continuations {
        sign.shaft.iter_mut().for_each(shift);
        shift(&mut sign.at);
    }
    for water in &mut map.water {
        use crate::water::Geometry;
        match &mut water.geometry {
            Geometry::River { points, .. } | Geometry::Channel { points, .. } => points.iter_mut().for_each(shift),
            Geometry::Area { rings } => rings.iter_mut().flatten().for_each(shift),
        }
    }
    (std::borrow::Cow::Owned(map), origin)
}

/// Placement of the line list, map name and attribution in the exported SVG.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LegendPosition {
    /// Find free space in the drawing or extend the page as needed.
    #[default]
    Auto,
    /// Omit the line list, automatically placing any map name and attribution.
    Hidden,
    Top,
    Right,
    Bottom,
    Left,
}

/// Optional plain text for screen readers. Blank fields count as absent.
/// Use [`Self::with_legend`] to control the printed legend,
/// [`Self::with_construction`] to mark lines under construction and
/// [`Self::with_rtl`] to set the reading direction of station names.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RenderOptions {
    /// Accessible name. A description without a title uses the map name, if available.
    pub title: Option<String>,
    /// A longer introduction to the network.
    pub description: Option<String>,
}

impl RenderOptions {
    /// Choose the legend after layout. A side places it outside the foreground
    /// without rerouting lines. The final SVG dimensions can therefore differ
    /// from the aspect ratio reported for the original layout.
    pub fn with_legend(self, legend: LegendPosition) -> RenderOptionsWithLegend {
        RenderOptionsWithLegend { options: self, legend, ..Default::default() }
    }

    /// Draw the given [`MapLine`] IDs as dashed routes and show their line
    /// samples in the legend. Unknown IDs are ignored.
    pub fn with_construction(self, ids: impl IntoIterator<Item = impl Into<String>>) -> RenderOptionsWithLegend {
        self.with_legend(LegendPosition::Auto).with_construction(ids)
    }

    /// Render each row of the given station IDs right to left, preserving
    /// character order and the space reserved by layout. Unknown IDs are ignored.
    pub fn with_rtl(self, ids: impl IntoIterator<Item = impl Into<String>>) -> RenderOptionsWithLegend {
        self.with_legend(LegendPosition::Auto).with_rtl(ids)
    }

    /// Show small line numbers between stations (on by default).
    /// Disable to reproduce historical output, including Transit's old repeat signs.
    pub fn with_midline_badges(self, enabled: bool) -> RenderOptionsWithLegend {
        self.with_legend(LegendPosition::Auto).with_midline_badges(enabled)
    }

    /// Use whichever black or white badge lettering has the higher contrast.
    pub fn with_high_contrast_badges(self) -> RenderOptionsWithLegend {
        self.with_legend(LegendPosition::Auto).with_high_contrast_badges()
    }

    fn metadata(&self, map_name: &str) -> String {
        let title = self.title.as_deref().filter(|s| !s.trim().is_empty());
        let description = self.description.as_deref().filter(|s| !s.trim().is_empty());
        let mut xml = String::new();
        if title.is_none() && description.is_none() {
            return xml;
        }
        let title = title.unwrap_or(map_name);
        if !title.trim().is_empty() {
            let _ = write!(xml, "<title>{}</title>", escape(title));
        }
        if let Some(description) = description {
            let _ = write!(xml, "<desc>{}</desc>", escape(description));
        }
        // XML parsers normalize literal CR and CRLF to LF before decoding character references.
        if xml.contains('\r') {
            xml = xml.replace('\r', "&#13;");
        }
        xml
    }
}

/// Extended rendering options. Keeping them separate preserves existing
/// two-field [`RenderOptions`] literals.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RenderOptionsWithLegend {
    #[serde(flatten)]
    pub options: RenderOptions,
    #[serde(default)]
    pub legend: LegendPosition,
    /// Exact line IDs to show under construction.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub construction: BTreeSet<String>,
    /// Exact station IDs whose name rows use a right-to-left base direction.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub rtl: BTreeSet<String>,
    /// Choose black or white lettering by the relative luminance of each badge.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub high_contrast_badges: bool,
    /// None inherits the default (enabled).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midline_badges: Option<bool>,
}

impl RenderOptionsWithLegend {
    /// Set the legend position while retaining the line and station selections.
    pub fn with_legend(mut self, legend: LegendPosition) -> Self {
        self.legend = legend;
        self
    }

    /// Replace the construction selection while retaining other options.
    pub fn with_construction(mut self, ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.construction = ids.into_iter().map(Into::into).collect();
        self
    }

    /// Replace the right-to-left station selection while retaining other options.
    pub fn with_rtl(mut self, ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.rtl = ids.into_iter().map(Into::into).collect();
        self
    }

    /// Keep all other rendering options, including the legend position.
    pub fn with_midline_badges(mut self, enabled: bool) -> Self {
        self.midline_badges = Some(enabled);
        self
    }

    /// Enable or retain higher-contrast lettering on line-number badges.
    pub fn with_high_contrast_badges(mut self) -> Self {
        self.high_contrast_badges = true;
        self
    }
}

/// Options accepted by [`render_with`], with or without a legend override.
pub trait RenderConfig {
    fn settings(&self) -> (&RenderOptions, LegendPosition);

    fn is_under_construction(&self, _id: &str) -> bool {
        false
    }

    /// Whether this station's name rows read right to left.
    fn is_rtl(&self, _station: &str) -> bool {
        false
    }

    fn midline_badges(&self) -> bool {
        true
    }

    fn high_contrast_badges(&self) -> bool {
        false
    }
}

impl RenderConfig for RenderOptions {
    fn settings(&self) -> (&RenderOptions, LegendPosition) {
        (self, LegendPosition::Auto)
    }
}

impl RenderConfig for RenderOptionsWithLegend {
    fn settings(&self) -> (&RenderOptions, LegendPosition) {
        (&self.options, self.legend)
    }

    fn is_under_construction(&self, id: &str) -> bool {
        self.construction.contains(id)
    }

    fn is_rtl(&self, station: &str) -> bool {
        self.rtl.contains(station)
    }

    fn midline_badges(&self) -> bool {
        self.midline_badges.unwrap_or(true)
    }

    fn high_contrast_badges(&self) -> bool {
        self.high_contrast_badges
    }
}

/// Render a self-contained SVG with editable text and no external resources.
pub fn render(map: &Map, theme: &Theme) -> String {
    render_with(map, theme, &RenderOptions::default())
}

// The walking tree is only a drawing convention. In the description
// retain even the third side of a triangle and spell out both names.
fn transfer_description(map: &Map, custom: bool) -> String {
    if map.links.is_empty() && map.station_groups.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    if !custom && !map.station_groups.is_empty() {
        parts.push(map.labels.iter().map(|label| label.text.join(" ")).collect::<Vec<_>>().join(", "));
    }
    let pairs: BTreeSet<_> = map
        .links
        .iter()
        .filter_map(|&[a, b]| {
            let pair = [a.min(b), a.max(b)];
            (a != b && pair[1] < map.stations.len() && !map.internal_link(pair)).then_some(pair)
        })
        .collect();
    if !pairs.is_empty() {
        let names: std::collections::BTreeMap<_, _> = map.labels.iter().map(|l| (&l.station, l.text.join(" "))).collect();
        let caption = schematic::Script::of(map).words()[3];
        for pair in pairs {
            let [a, b] = pair.map(|i| {
                let id = &map.stations[i].id;
                names.get(id).unwrap_or(id)
            });
            parts.push(format!("{caption} {a} ↔ {b}"));
        }
    }
    parts.join(". ")
}

/// Render the map as one accessible image when a title or description is supplied.
/// With default options or an explicit [`LegendPosition::Auto`] and no
/// accessibility text, construction lines or RTL stations the SVG is byte-for-byte identical to [`render`].
///
/// ```
/// use auto_metro_map::svg::{render_with, LegendPosition, RenderOptions, Theme};
/// # let map = auto_metro_map::Map::default();
/// let options = RenderOptions::default().with_legend(LegendPosition::Right).with_construction(["L2"]);
/// let svg = render_with(&map, &Theme::light(), &options);
/// ```
pub fn render_with(map: &Map, theme: &Theme, config: &impl RenderConfig) -> String {
    compose(map, theme, config, None)
}

fn compose(map: &Map, theme: &Theme, config: &impl RenderConfig, report: Option<&mut wayfinding::Report>) -> String {
    let (options, position) = config.settings();
    let (map, [ox, oy]) = local_map(map, positive(theme.scale, DEFAULT_SCALE));
    let target = map.aspect.map(|fit| fit.target);
    let Page { mut drawing, walks, water_bounds, bounds, ink: Ink { scale, width, size, bg, ink }, .. } =
        page_with(&map, theme, target, schematic::Pass::Paint, position, Some(config));
    let sheet = paper(bounds, target, true);
    let Rect { min: [x, y], max: [x2, y2] } = sheet;
    let clear = |a, b| drawing.clear(Rect::between(a, b));
    let Rect { min: [left, top], max: [right, bottom] } = water_bounds;
    let mut rivers = Vec::new();
    let water =
        crate::water::render(&map, [scale, width, size, left, top, right, bottom], bg.light() < 0.18, escape, clear, &mut rivers);
    if config.midline_badges() {
        drawing.occupied.extend(rivers.into_iter().map(|(a, b)| Rect::between(a, b).grow(size * 0.12)));
        let mut frame = sheet;
        if drawing.schematic {
            // The key and heading live outside the foreground. Keep unused
            // margins available even on a one-row diagram.
            // The closest heading baseline and key rule are at least
            // 1.8% of the drawing width outside the foreground.
            frame = water_bounds.grow(0.01 * (right - left));
            if map.name.trim().is_empty() && map.legend.date.trim().is_empty() && position != LegendPosition::Top {
                frame.min[1] = sheet.min[1];
            }
            if !matches!(position, LegendPosition::Auto | LegendPosition::Bottom) && map.attribution.trim().is_empty() {
                frame.max[1] = sheet.max[1];
            }
            if position != LegendPosition::Left {
                frame.min[0] = sheet.min[0];
            }
            if position != LegendPosition::Right {
                frame.max[0] = sheet.max[0];
            }
        }
        let palette = schematic::Palette::new(theme);
        let colors: Vec<_> = map
            .lines
            .iter()
            .map(|line| {
                if drawing.schematic {
                    palette.line(line, Some(config))
                } else {
                    LinePaint::new(
                        line,
                        ink,
                        bg,
                        drawing.paper_color.is_some(),
                        config.is_under_construction(&line.id),
                        config.high_contrast_badges(),
                    )
                }
            })
            .collect();
        wayfinding::place(&mut drawing, &map, Ink { scale, width, size, bg, ink }, frame, &colors, report);
    }
    let (w, h) = (Num(x2 - x), Num(y2 - y));
    let [x, y] = [x, y].map(Num);
    let origin = if ox != 0. || oy != 0. { format!(r#" data-origin="{ox} {oy}""#) } else { String::new() };
    let cell = if scale != DEFAULT_SCALE { format!(r#" data-cell="{scale}""#) } else { String::new() };
    let description = transfer_description(&map, options.description.is_some());
    let metadata = if description.is_empty() {
        options.metadata(&map.name)
    } else {
        let mut options = options.clone();
        let mut text = options.description.take().unwrap_or_default();
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&description);
        options.description = Some(text);
        options.metadata(&map.name)
    };
    let script = schematic::Script::of(&map);
    let (font, extra) = if drawing.schematic {
        let font = if theme.font == Theme::default().font { script.font() } else { &theme.font };
        (font, format!(r#" lang="{}" data-unit="{}""#, script.lang(), Num(width / 1.25)))
    } else {
        (theme.font.as_str(), String::new())
    };
    let role = if metadata.is_empty() { "" } else { r#" role="img""# };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x} {y} {w} {h}" width="{w}" height="{h}" font-family="{}" font-size="{}" fill="{ink}"{origin}{cell}{extra}{role}>{metadata}<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{bg}"/>{water}{walks}{}</svg>"#,
        escape(font),
        Num(size),
        drawing.body.0.unwrap_or_default()
    )
}

#[cfg(test)]
mod tests;
