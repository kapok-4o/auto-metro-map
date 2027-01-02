use super::*;
use crate::svg::tracks::strands::groups;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Stop,
    Hub,
}

impl Kind {
    // Outer radius, including half the stroke, in painted line widths.
    pub(super) fn radius(self, u: f64) -> f64 {
        u * match self {
            Self::Stop => 0.6,
            Self::Hub => 1.2,
        }
    }

    fn border(self, u: f64) -> f64 {
        u * match self {
            Self::Stop => 0.22,
            Self::Hub => 0.35,
        }
    }

    pub(super) fn paint(self, out: &mut Markup, at: Point, u: f64, p: Palette) {
        let [x, y] = at.map(Num);
        let stroke = self.border(u);
        let _ = write!(
            out,
            r#"<circle cx="{x}" cy="{y}" r="{}" fill="{}" stroke="{}" stroke-width="{}"/>"#,
            Num(self.radius(u) - stroke / 2.),
            p.face,
            p.ink,
            Num(stroke)
        );
    }
}

pub(in crate::svg) struct Marker {
    kind: Kind,
    pub(super) trial: Option<Box<trial::Envelope>>,
    center: Point,
    pub(super) drift: Point,
    pub(super) tick: Option<Point>,
    pub(super) name_anchor: Option<Anchor>,
}

// Use the two extremes, even when several services share one outer lane.
fn midpoint(points: impl Iterator<Item = Point>) -> Option<Point> {
    points.map(|p| Rect::between(p, p)).reduce(Rect::union).map(|r| r.center())
}

impl Marker {
    pub(super) fn new(
        station: &MapStation,
        anchor: Point,
        arms: &[Arm],
        linked: bool,
        colors: &[LinePaint],
        trial_unit: Option<f64>,
    ) -> Self {
        let kind = match *station.lines.as_slice() {
            _ if linked || station.lines.len() > 1 => Kind::Hub,
            [line] if terminal(arms, line) || arms.iter().filter(|a| a.lines.contains(&line)).count() > 2 => Kind::Hub,
            _ => Kind::Stop,
        };
        let mut points = Vec::new();
        let mut original = Vec::new();
        for arm in arms {
            let lanes = groups(&arm.lines, colors);
            let mut index = 0;
            for (j, lines) in lanes.iter().enumerate() {
                let offset = (j as f64 - (lanes.len() - 1) as f64 / 2.) * arm.width;
                let at = along(arm.at, right(arm.dir), offset);
                for line in *lines {
                    if station.lines.contains(line) {
                        points.push(at);
                        original.push(arm.lane(index));
                    }
                    index += 1;
                }
            }
        }

        if let Some(u) = trial_unit {
            let shape = match (kind, station.lines.as_slice()) {
                (Kind::Stop, _) => trial::Kind::Stop,
                (_, [line]) if !linked && terminal(arms, *line) => trial::Kind::End,
                _ => trial::Kind::Hub,
            };
            let envelope = trial::Envelope::new(shape, anchor, points, original, u);
            return Self {
                kind,
                center: envelope.center(),
                drift: envelope.drift,
                trial: Some(Box::new(envelope)),
                tick: None,
                name_anchor: None,
            };
        }
        let before = midpoint(original.into_iter()).unwrap_or(anchor);
        let after = midpoint(points.into_iter()).unwrap_or(anchor);
        let drift = delta(after, before);
        Self { kind, trial: None, center: along(anchor, drift, 1.), tick: None, name_anchor: None, drift }
    }

    // Follow the actual contacts after merging strands and rounding bends.
    // A single platform can retain a small slide along its serving track.
    pub(in crate::svg) fn align(&mut self, station: &MapStation, contacts: &[(usize, Point)], u: f64) {
        if let Some(e) = &mut self.trial {
            e.align(station, contacts, u);
            self.center = e.center();
            return;
        }
        let serving = contacts.iter().filter(|c| station.lines.contains(&c.0)).map(|c| c.1);
        if let Some(center) = midpoint(serving) {
            if station.lines.len() > 1 || distance(self.center, center) > 0.3 * u {
                self.center = center;
            }
        }
    }

    pub(super) fn center(&self) -> Point {
        self.center
    }

    pub(super) fn strong(&self) -> bool {
        self.kind == Kind::Hub
    }

    pub(super) fn radius(&self, u: f64) -> f64 {
        if let Some(e) = &self.trial {
            return e.radius(u);
        }
        self.kind.radius(u)
    }

    pub(in crate::svg) fn covers(&self, p: Point, u: f64) -> bool {
        if let Some(e) = &self.trial {
            return e.covers(p, u);
        }
        self.strong() && distance(p, self.center) <= self.radius(u) - self.kind.border(u)
    }

    pub(super) fn bounds(&self, u: f64) -> Rect {
        if let Some(e) = &self.trial {
            return e.bounds(u);
        }
        let face = Rect::between(self.center, self.center).grow(self.radius(u));
        self.tick.map_or(face, |tip| face.union(Rect::between(tip, tip).grow(ticks::HALF * u)))
    }

    pub(super) fn move_name(&self, name: &mut Label, ink: Ink) {
        if let Some(e) = &self.trial {
            return e.move_name(name, ink);
        }
        let Ink { scale, width, size, .. } = ink;
        let u = width / 1.25;
        name.at = along(name.at, self.drift, 1. / scale);
        if !self.strong() && name.angle == 0. {
            // Keep the aligned edge fixed even if the browser substitutes
            // a font with different advances. Multi-row names retain the
            // common anchor used to check their individual rectangles.
            if let (Some(anchor), [text]) = (self.name_anchor, name.text.as_slice()) {
                if name.anchor != anchor {
                    let factor = |a| match a {
                        Anchor::Start => 0.,
                        Anchor::Middle => 0.5,
                        Anchor::End => 1.,
                    };
                    name.at[0] += (factor(anchor) - factor(name.anchor)) * crate::text::text_width(text, name.size(size)) / scale;
                    name.anchor = anchor;
                }
            }
        }
        // Measure each row in its own axes. A translation away from the
        // closest point preserves the baseline and works for slanted type.
        let center = self.center.map(|x| x / scale);
        let clear = (self.radius(u) + 0.4 * u) / scale;
        let rows = crate::label::row_ink(name, size / scale);
        let Some(row) = rows.iter().min_by(|a, b| a.distance2(center).total_cmp(&b.distance2(center))) else { return };
        let nearest = row.closest(center);
        let gap = distance(center, nearest);
        if gap >= clear {
            return;
        }
        let shift = if gap > 1e-8 {
            direction(center, nearest).map(|v| v * (clear - gap))
        } else {
            // Inside a row, leave by the nearest side of the whole block.
            [row.axis, right(row.axis)]
                .into_iter()
                .flat_map(|axis| [axis, axis.map(|v| -v)])
                .map(|n| {
                    let reach = rows.iter().map(|r| r.extent(n) - dot(delta(r.center, center), n)).fold(0., f64::max);
                    (reach, n)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(reach, n)| n.map(|v| v * (clear + reach)))
                .unwrap()
        };
        name.at = along(name.at, shift, 1.);
    }
}

pub(super) fn stroke(out: &mut Markup, points: &[Point], width: f64, color: Color) {
    out.push_str(r#"<path d=""#);
    for (i, p) in points.iter().enumerate() {
        let [x, y] = p.map(Num);
        let _ = write!(out, "{}{x} {y}", if i == 0 { 'M' } else { 'L' });
    }
    let _ = write!(
        out,
        r#"" fill="none" stroke="{color}" stroke-width="{}" stroke-linecap="round" stroke-linejoin="round"/>"#,
        Num(width)
    );
}

pub(super) fn paint(
    out: &mut Markup,
    map: &Map,
    markers: &[Marker],
    colors: &[LinePaint],
    walks: &[walking::Link],
    p: Palette,
    u: f64,
) {
    out.push_str(r#"<g id="stations"><g class="walks">"#);
    for internal in [false, true] {
        if internal {
            if map.station_groups.is_empty() {
                break;
            }
            out.push_str(r#"<g id="station-connectors">"#);
        }
        for walk in walks.iter().filter(|w| map.internal_link(w.ends) == internal) {
            out.push_str(r#"<g class="walk">"#);
            stroke(out, &walk.points, walking::WIDTH * u, p.ink);
            out.push_str("</g>");
        }
        if internal {
            out.push_str("</g>");
        }
    }
    out.push_str("</g>");
    for (kind, class) in [(Kind::Stop, "stops"), (Kind::Hub, "hubs")] {
        let _ = write!(out, r#"<g class="{class}">"#);
        for (station, m) in map.stations.iter().zip(markers).filter(|(_, m)| m.kind == kind) {
            let paint = station.lines.first().and_then(|&i| colors.get(i));
            if let (Some(tip), Some(edge)) = (m.tick, paint.and_then(|c| c.edge)) {
                stroke(out, &[m.center, along(tip, direction(tip, m.center), ticks::HALF * u)], 0.88 * u, edge);
            }
            let _ = write!(out, r#"<g data-station="{}">"#, escape(&station.id));
            if let (Some(tip), Some(line)) = (m.tick, paint) {
                ticks::paint(out, m.center, tip, &line.color, u);
            } else {
                kind.paint(out, m.center, u, p);
            }
            out.push_str("</g>");
        }
        out.push_str("</g>");
    }
    out.push_str("</g>");
}
