//! Drawing.

use crate::model::{Anchor, Map, Point};
use std::fmt::Write;

#[derive(Clone, Debug)]
pub struct Theme {
    /// Pixels per grid cell.
    pub scale: f64,
    /// Width of one line, in grid cells.
    pub line_width: f64,
    pub text_size: f64,
    pub font: String,
    pub background: String,
    pub ink: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            scale: 40.0,
            line_width: 0.16,
            text_size: 0.3,
            font: "Inter, 'PingFang SC', 'Noto Sans CJK SC', sans-serif".into(),
            background: "#ffffff".into(),
            ink: "#1c1c1e".into(),
        }
    }
}

pub fn render(map: &Map, theme: &Theme) -> String {
    let k = theme.scale;
    let points = map.stations.iter().map(|s| s.at).chain(map.tracks.iter().flat_map(|t| t.points.iter().copied()));
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in points {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let margin = 3.0;
    let at = |p: Point| ((p[0] - lo[0] + margin) * k, (p[1] - lo[1] + margin) * k);
    let (w, h) = ((hi[0] - lo[0] + 2.0 * margin) * k, (hi[1] - lo[1] + 2.0 * margin) * k);
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.1} {h:.1}" width="{w:.0}" height="{h:.0}"><rect width="100%" height="100%" fill="{}"/><g fill="none" stroke-width="{:.2}" stroke-linecap="round" stroke-linejoin="round">"#,
        theme.background,
        theme.line_width * k
    );
    for track in &map.tracks {
        for (i, line) in track.lines.iter().enumerate() {
            let shift = (i as f64 - (track.lines.len() - 1) as f64 / 2.0) * theme.line_width;
            let _ = write!(
                out,
                r#"<path stroke="{}" d="{}"/>"#,
                escape(&map.lines[*line].color),
                path(&offset(&track.points, shift), &at)
            );
        }
    }
    let _ = write!(
        out,
        r#"</g><g fill="{}" stroke="{}" stroke-width="{:.2}">"#,
        theme.background,
        theme.ink,
        theme.line_width * k * 0.35
    );
    for s in &map.stations {
        let (x, y) = at(s.at);
        let _ = write!(out, r#"<circle cx="{x:.1}" cy="{y:.1}" r="{:.2}"/>"#, theme.line_width * k * 0.75);
    }
    let _ = write!(
        out,
        r#"</g><g fill="{}" font-family="{}" font-size="{:.2}">"#,
        theme.ink,
        escape(&theme.font),
        theme.text_size * k
    );
    for l in &map.labels {
        let (x, y) = at(l.at);
        let anchor = match l.anchor {
            Anchor::Start => "start",
            Anchor::Middle => "middle",
            Anchor::End => "end",
        };
        let _ = write!(
            out,
            r#"<text x="{x:.1}" y="{y:.1}" text-anchor="{anchor}" transform="rotate({:.0} {x:.1} {y:.1})">"#,
            l.angle
        );
        for (i, row) in l.text.iter().enumerate() {
            let _ = write!(out, r#"<tspan x="{x:.1}" dy="{}em">{}</tspan>"#, if i == 0 { 0.0 } else { 1.15 }, escape(row));
        }
        out.push_str("</text>");
    }
    out.push_str("</g></svg>");
    out
}

fn path(points: &[Point], at: &impl Fn(Point) -> (f64, f64)) -> String {
    let mut d = String::new();
    for (i, p) in points.iter().enumerate() {
        let (x, y) = at(*p);
        let _ = write!(d, "{}{x:.1} {y:.1}", if i == 0 { "M" } else { " L" });
    }
    d
}

/// Moves a course sideways, to the right of its direction.
fn offset(points: &[Point], by: f64) -> Vec<Point> {
    let normal = |a: Point, b: Point| {
        let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
        [-(b[1] - a[1]) / len, (b[0] - a[0]) / len]
    };
    let last = points.len().saturating_sub(1);
    let corner = |i: usize| {
        let before = (i > 0).then(|| normal(points[i - 1], points[i]));
        let after = (i < last).then(|| normal(points[i], points[i + 1]));
        let (a, b) = (before.or(after).unwrap_or([0.0; 2]), after.or(before).unwrap_or([0.0; 2]));
        let m = [a[0] + b[0], a[1] + b[1]];
        let k = 2.0 / (m[0] * m[0] + m[1] * m[1]).max(0.3);
        [points[i][0] + m[0] * k * by, points[i][1] + m[1] * k * by]
    };
    (0..points.len()).map(corner).collect()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
