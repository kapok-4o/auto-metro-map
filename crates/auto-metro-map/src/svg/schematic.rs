//! Paint a finished layout. All lengths in the network use the lane pitch,
//! while the heading and key use the width of the finished foreground.
use super::*;
use std::collections::BTreeMap;

mod furniture;
mod markers;
mod ticks;
mod trial;
pub(super) mod walking;
pub(super) use furniture::{badge, badge_size};
pub(super) use markers::Marker;

const DARK_INK: Color = Color([0x1b, 0x24, 0x30]);

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub(super) bg: Color,
    pub(super) ink: Color,
    face: Color,
    sub: Color,
    rule: Color,
    sample: Color,
    dark: bool,
}

impl Palette {
    pub(super) fn new(theme: &Theme) -> Self {
        let background = Color::parse(&theme.background);
        let dark = background.is_some_and(|c| c.light() < 0.18);
        let mut p = if dark {
            Self {
                dark,
                bg: Color([0x14, 0x18, 0x1f]),
                ink: Color([0xec, 0xea, 0xe4]),
                face: Color([0x14, 0x18, 0x1f]),
                sub: Color([0x9a, 0xa3, 0xad]),
                rule: Color([0x39, 0x41, 0x4c]),
                sample: Color([0x6b, 0x74, 0x80]),
            }
        } else {
            Self {
                dark,
                bg: Color([0xf6, 0xf4, 0xee]),
                ink: DARK_INK,
                face: Color([255; 3]),
                sub: Color([0x5d, 0x66, 0x72]),
                rule: Color([0xc9, 0xc5, 0xba]),
                sample: Color([0xa9, 0xb0, 0xb8]),
            }
        };
        // Theme's public defaults also serve the two historical renderers.
        if let Some(c) = background.filter(|c| !matches!(c.0, [255, 255, 255] | [20, 26, 36])) {
            p.bg = c;
            if dark {
                p.face = c;
            }
        }
        if let Some(c) = Color::parse(&theme.ink).filter(|c| !matches!(c.0, [28, 28, 30] | [243, 245, 250])) {
            p.ink = c;
        }
        p
    }

    pub(super) fn line<'a>(self, line: &'a MapLine, config: Option<&dyn RenderConfig>) -> LinePaint<'a> {
        let parsed = Color::parse(&line.color);
        let color = parsed.unwrap_or(self.ink);
        let contrast = config.is_some_and(RenderConfig::high_contrast_badges);
        let letters = if contrast { color.high_contrast_lettering() } else { color.lettering() };
        LinePaint {
            color: if parsed.is_some() { Cow::Borrowed(&line.color) } else { Cow::Owned(color.to_string()) },
            edge: (self.dark && color.light() < 0.08).then_some(Color([0x77, 0x81, 0x8e])),
            lettering: if letters == "#000" { "#1b2430" } else { "#ffffff" },
            construction: config.is_some_and(|c| c.is_under_construction(&line.id)),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Script {
    Chinese,
    Japanese,
    Cyrillic,
    Latin,
}

impl Script {
    pub(super) fn of(map: &Map) -> Self {
        let mut han = false;
        let mut cyrillic = false;
        for ch in map.labels.iter().flat_map(|l| l.text.first()).flat_map(|r| r.chars()).chain(map.name.chars()) {
            match ch as u32 {
                0x3040..=0x30ff | 0xff66..=0xff9f => return Self::Japanese,
                0x4e00..=0x9fff => han = true,
                0x400..=0x52f => cyrillic = true,
                _ => (),
            }
        }
        if han {
            Self::Chinese
        } else if cyrillic {
            Self::Cyrillic
        } else {
            Self::Latin
        }
    }

    pub(super) fn lang(self) -> &'static str {
        match self {
            Self::Chinese => "zh",
            Self::Japanese => "ja",
            Self::Cyrillic => "ru",
            Self::Latin => "en",
        }
    }

    pub(super) fn font(self) -> &'static str {
        match self {
            Self::Chinese => "'Avenir Next', Inter, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, 'PingFang SC', 'Noto Sans CJK SC', 'Source Han Sans SC', 'Microsoft YaHei', sans-serif",
            Self::Japanese => "'Avenir Next', Inter, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, 'Hiragino Sans', 'Noto Sans CJK JP', 'Source Han Sans JP', 'Yu Gothic', sans-serif",
            Self::Cyrillic => "Inter, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif",
            Self::Latin => "'Avenir Next', Inter, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif",
        }
    }

    pub(super) fn words(self) -> [&'static str; 4] {
        match self {
            Self::Chinese => ["轨道交通线路图", "车站", "换乘站", "步行换乘"],
            Self::Japanese => ["路線図", "駅", "乗換駅", "徒歩連絡"],
            Self::Cyrillic => ["Схема линий", "Станция", "Пересадка", "Пешеходный переход"],
            Self::Latin => ["Rail network map", "Station", "Interchange", "Walking transfer"],
        }
    }
}

// Trial measurements keep the input label positions. Only finished
// sheets align ordinary names, identically for measurement and painting.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pass {
    Stations,
    Circles,
    Trial,
    Measure,
    Paint,
}

struct Prepared<'m> {
    ends: Junctions,
    markers: Vec<Marker>,
    names: Cow<'m, [Label]>,
    links: Vec<walking::Link>,
    dots: Vec<(usize, &'static str)>,
}

fn prepare<'m>(map: &'m Map, colors: &[LinePaint], ink: Ink, drawing: &mut Drawing, pass: Pass) -> Prepared<'m> {
    let route_walks = !matches!(pass, Pass::Stations | Pass::Circles);
    let align = matches!(pass, Pass::Measure | Pass::Paint);
    let Ink { scale, width, size, bg, .. } = ink;
    let u = width / 1.25;
    let (ends, mut links) = platforms(map, colors, ink, drawing);
    // The natural sheet has already placed names against the straight
    // marker-to-marker links. The older pass may bend a link that the
    // schematic painter will then draw straight.
    let names = if !route_walks
        || map.aspect.is_none()
            && map.station_groups.is_empty()
            && map.continuations.is_empty()
            && map.labels.len() == map.stations.len()
            && !map.labels.iter().any(|l| l.bilingual)
    {
        Cow::Borrowed(map.labels.as_slice())
    } else {
        crate::label::avoid_walks(map, &mut links, width / scale, size / scale)
    };
    walks(drawing, &links, scale, width, ink.ink, bg, false);
    let linked: BTreeSet<_> = drawing.drawn_walks.iter().flatten().copied().collect();
    let mut markers: Vec<_> = map
        .stations
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let arms = ends.get(&key(pixels(s.at, scale))).map_or(&[][..], Vec::as_slice);
            Marker::new(
                s,
                drawing.station_centers[i],
                arms,
                linked.contains(&i),
                colors,
                matches!(pass, Pass::Stations | Pass::Trial).then_some(u),
            )
        })
        .collect();
    // Merged strands can move a marker onto a different arc. Measure names
    // and route walks from the same faces even when no SVG is requested.
    if pass == Pass::Paint {
        drawing.body = Markup::default();
    }
    let rails = align || drawing.audit_rails || (route_walks && !drawing.drawn_walks.is_empty());
    tracks::strands::paint(drawing, map, colors, ink, &mut markers, rails);
    // Route once. A new name position and its tick must both clear the
    // resulting walk, including either leg of a detour.
    let mut links = vec![];
    if route_walks && !drawing.drawn_walks.is_empty() {
        let rows = name_rows(map, &markers, &names, ink);
        for &pair in &drawing.drawn_walks {
            let mut link = walking::Link::new(pair, &markers, u);
            link.route(map, &markers, &drawing.walk_rails, &rows, u);
            links.push(link);
        }
    }
    let mut sheet = Prepared { ends, markers, names, links, dots: vec![] };
    if align {
        ticks::place(map, &mut sheet, colors, &drawing.walk_rails, ink);
    }
    sheet
}

fn name_rows(map: &Map, markers: &[Marker], names: &[Label], ink: Ink) -> Vec<NameBox> {
    let by_id: BTreeMap<_, _> = map.stations.iter().zip(markers).rev().map(|(s, m)| (&s.id, m)).collect();
    let mut text = Drawing { body: Markup(None), ..Default::default() };
    for original in names {
        let mut name = original.clone();
        if let Some(m) = by_id.get(&name.station) {
            m.move_name(&mut name, ink);
        }
        label(&mut text, &name, ink.scale, ink.size, false);
    }
    text.names
}

pub(super) fn page<'a>(
    map: &Map,
    ink: Ink,
    palette: Palette,
    pass: Pass,
    position: LegendPosition,
    config: Option<&'a dyn RenderConfig>,
) -> Page<'a> {
    let emit = pass == Pass::Paint;
    let Ink { scale, width, size, bg, .. } = ink;
    let u = width / 1.25;
    let colors: Vec<_> = map.lines.iter().map(|line| palette.line(line, config)).collect();
    // Place terminal signs against the final marker centres, transfer
    // detours and name rows, including when measuring without markup.
    let mut drawing = Drawing { config, body: Markup(None), ..Drawing::default() };
    let Prepared { ends, markers, names, links, .. } = prepare(map, &colors, ink, &mut drawing, pass);
    drawing.rails.retain(|rail| rail.line != usize::MAX);
    for link in &links {
        let path = &link.points;
        let radius = link.radius(u);
        drawing.rails.extend(path.array_windows().map(|&[a, b]| Rail { a, b, radius, line: usize::MAX }));
    }
    if emit {
        for link in &links {
            let path = &link.points;
            let radius = link.radius(u);
            drawing.connectors.extend(path.array_windows().map(|&pair| {
                let [a, b] = pair.map(|p| p.map(wayfinding::route::printed));
                Rail { a, b, radius, line: usize::MAX }
            }));
        }
        markers::paint(&mut drawing.body, map, &markers, &colors, &links, palette, u);
    }
    drawing.schematic = true;
    drawing.occupied = markers.iter().map(|m| m.bounds(u)).collect();
    let by_id: BTreeMap<_, _> = map.stations.iter().zip(&markers).rev().map(|(s, m)| (&s.id, m)).collect();
    // Reserve the name boxes for the signs without painting them. The
    // visible names follow in their own layer, in their final weights.
    let painted = std::mem::replace(&mut drawing.body, Markup(None));
    for name in names.iter() {
        let mut name = name.clone();
        if let Some(marker) = by_id.get(&name.station) {
            marker.move_name(&mut name, ink);
        }
        label(&mut drawing, &name, scale, size, false);
    }
    drawing.body = painted;
    continuations(&mut drawing, map, &colors, scale, size);
    signs(&mut drawing, &ends, map, &colors, ink, map.aspect.is_some());
    drawing.names.clear();
    drawing.name_area = 0.;
    let _ = write!(
        drawing.body,
        r#"<g id="labels" xml:space="preserve" font-weight="500" stroke="{bg}" stroke-width="{}" stroke-linejoin="round" paint-order="stroke fill">"#,
        Num(0.56 * u)
    );
    let bands = if emit { crate::water::river_bands(map, u / scale) } else { Vec::new() };
    let water = crate::water::palette(bg.light() < 0.18).0;
    for name in names.iter() {
        let marker = by_id.get(&name.station);
        let mut name = name.clone();
        if let Some(m) = marker {
            m.move_name(&mut name, ink);
        }
        if !bands.is_empty() {
            let rect = crate::label::name_box(&name, size / scale);
            let wet = bands.iter().any(|(line, radius)| line.array_windows().any(|&edge| rect.intersects_track(edge, *radius)));
            drawing.name_ground = wet.then_some(water);
        }
        label(&mut drawing, &name, scale, size, marker.is_some_and(|m| m.strong()));
    }
    drawing.body.push_str("</g>");
    let foreground = drawing.bounds();
    let mut bounds = furniture::paint(&mut drawing, map, &colors, ink, palette, foreground, position);
    // A wide sheet needs room for both the heading and the symbol
    // key. Pad the shorter dimension without rescaling any map feature.
    // Keep reporting a shortfall for extreme requests on rigid networks.
    if let Some(fit) = map.aspect {
        let [w, h] = delta(bounds.max, bounds.min);
        let (axis, extra) = if w / h < fit.target { (0, fit.target * h - w) } else { (1, w / fit.target - h) };
        if extra > 0. && extra <= 0.5 * [w, h][axis] {
            bounds.min[axis] -= extra / 2.;
            bounds.max[axis] += extra / 2.;
        }
    }
    drawing.edit_markers = markers;
    Page { drawing, walks: String::new(), water_bounds: foreground, bounds, nominal: bounds, ink }
}

#[cfg(test)]
mod tests;

/// The furniture is placed only once the paths, line memberships and
/// platform shapes are known. Keep those decisions for the editor.
pub(crate) struct EditInk {
    ink: Ink,
    markers: Vec<Marker>,
    pub occupied: Vec<crate::label::Rect>,
    pub walks: Vec<([Point; 2], f64)>,
}

impl EditInk {
    pub fn new(map: &Map, size: f64) -> Self {
        let theme = Theme { text_size: size, ..Theme::default() };
        // The key sits outside the network and moves with its new edge.
        let sheet = super::page(map, &theme, map.aspect.map(|fit| fit.target), false, LegendPosition::Hidden);
        let ink = sheet.ink;
        let grid = |p: Point| p.map(|v| v / ink.scale);
        let drawing = sheet.drawing;
        let occupied = drawing
            .occupied
            .into_iter()
            .map(|r| crate::label::Rect {
                center: grid(r.center()),
                axis: [1., 0.],
                half: grid(delta(r.max, r.min)).map(|v| v * 0.5),
            })
            .collect();
        let walks = drawing
            .rails
            .into_iter()
            .filter(|r| r.line == usize::MAX)
            .map(|r| ([grid(r.a), grid(r.b)], r.radius / ink.scale))
            .collect();
        Self { ink, markers: drawing.edit_markers, occupied, walks }
    }

    pub fn rows(&self, i: usize, label: &Label) -> Vec<crate::label::Rect> {
        let base = self.ink.size / self.ink.scale;
        // Classic and Transit specify an exact textLength for each row.
        let Some(marker) = self.markers.get(i) else { return crate::label::row_ink(label, base) };
        let mut adjusted = label.clone();
        marker.move_name(&mut adjusted, self.ink);
        let mut rows = crate::label::row_ink(&adjusted, base);
        if marker.strong() {
            // Schematic uses 500 for stops and 600 for hubs and ends.
            // Interpolate the renderer's 500/700 advance estimates. CJK
            // ideographs keep their square advances at either weight.
            let side = match label.anchor {
                Anchor::Start => 1.,
                Anchor::Middle => 0.,
                Anchor::End => -1.,
            };
            for (j, r) in rows.iter_mut().enumerate() {
                let fs = label.row_size(j, label.size(base));
                let width = furniture::measure(&label.text[j], fs, 1.06);
                let extra = (width * 0.5 - r.half[0]).max(0.);
                r.center = along(r.center, r.axis, side * extra);
                r.half[0] += extra;
            }
        }
        rows
    }
}

pub(crate) struct StationInk {
    ink: Ink,
    markers: Vec<Marker>,
    pub walks: Vec<([Point; 2], f64)>,
}

impl StationInk {
    pub(crate) fn finished(map: &Map, size: f64) -> Self {
        Self::measure(map, size, Pass::Measure)
    }
    pub fn new(map: &mut Map, base: f64) -> Self {
        let style = map.style;
        map.style = crate::Style::Schematic;
        let ink = Self::measure(map, base, if style == crate::Style::Schematic { Pass::Circles } else { Pass::Stations });
        map.style = style;
        ink
    }

    // Geometry checks use the saved grid positions, before painted offsets.
    pub(crate) fn grid_discs(map: &Map) -> Vec<(Point, f64)> {
        let (local, _) = local_map(map, DEFAULT_SCALE);
        let sheet = Self::measure(&local, Theme::default().text_size, Pass::Circles);
        let u = sheet.ink.width / (1.25 * sheet.ink.scale);
        map.stations.iter().zip(sheet.markers).map(|(s, m)| (s.at, m.radius(u))).collect()
    }

    fn measure(map: &Map, base: f64, pass: Pass) -> Self {
        let theme = Theme::default();
        let palette = Palette::new(&theme);
        let scale = theme.scale;
        let width = theme.line_width * map.pen_scale() * scale;
        let ink = Ink { scale, width, size: base * scale, bg: palette.bg, ink: palette.ink };
        let colors: Vec<_> = map.lines.iter().map(|l| palette.line(l, None)).collect();
        let mut drawing = Drawing { body: Markup(None), ..Default::default() };
        let Prepared { markers, .. } = prepare(map, &colors, ink, &mut drawing, pass);
        let u = width / 1.25;
        let walks = drawing
            .drawn_walks
            .iter()
            .map(|&w| {
                let link = walking::Link::new(w, &markers, u);
                let pair = [link.points[0], link.points[1]];
                let radius = link.radius(u);
                (pair.map(|p| p.map(|v| v / scale)), radius / scale)
            })
            .collect();
        Self { ink, markers, walks }
    }
    pub fn center(&self, i: usize) -> Point {
        self.markers[i].center().map(|v| v / self.ink.scale)
    }
    pub fn adjust(&self, i: usize, l: &mut Label) {
        self.markers[i].move_name(l, self.ink)
    }
}

/// Measure the natural schematic in painted line widths, after the final
/// platform and walking adjustments. Use the same per-row ink as the SVG.
pub fn name_stats(map: &Map) -> serde_json::Value {
    use crate::label::Rect as Box2;
    use serde_json::json;
    let theme = Theme::default();
    let palette = Palette::new(&theme);
    let scale = theme.scale;
    let width = theme.line_width * map.pen_scale() * scale;
    let size = theme.text_size * scale;
    let ink = Ink { scale, width, size, bg: palette.bg, ink: palette.ink };
    let colors: Vec<_> = map.lines.iter().map(|l| palette.line(l, None)).collect();
    let mut drawing = Drawing { body: Markup(None), ..Default::default() };
    drawing.audit_rails = true;
    let Prepared { markers, names, links: walks, dots, .. } = prepare(map, &colors, ink, &mut drawing, Pass::Measure);
    let u = width / 1.25;
    let attribution = crate::label::Attribution::new(map, markers.iter().map(Marker::center).collect());
    let indices: BTreeMap<_, _> = map.stations.iter().enumerate().rev().map(|(i, s)| (&s.id, i)).collect();
    let mut ambiguous = vec![];
    let mut unclear = vec![];
    let mut bad_angle = vec![];
    let mut up = 0;
    let mut down = vec![];
    let mut wrapped = 0;
    let mut three = vec![];
    let mut far = vec![];
    let mut distant = vec![];
    let mut hits = vec![];
    let mut tight = vec![];
    let mut stacked = BTreeSet::new();
    let mut max_distance = 0f64;
    let mut min_gap = f64::INFINITY;
    let mut smallest = f64::INFINITY;
    let mut largest = 0f64;
    let mut boxes = Vec::<(usize, Box2)>::new();
    for (i, original) in names.iter().enumerate() {
        let Some(&owner) = indices.get(&original.station) else { continue };
        let m = &markers[owner];
        let mut name = original.clone();
        m.move_name(&mut name, ink);
        let text = || name.text.join(" ");
        if !matches!(name.angle, 0. | -45.) {
            bad_angle.push((text(), name.angle));
        }
        if name.angle < 0. {
            up += 1;
        } else if name.angle > 0. {
            down.push(text());
        }
        if name.text.len() > 1 {
            wrapped += 1;
        }
        if name.text.len() > 2 {
            three.push(text());
        }
        smallest = smallest.min(name.size(size));
        largest = largest.max(name.size(size));
        drawing.names.clear();
        label(&mut drawing, &name, scale, size, false);
        let mut rows = Vec::with_capacity(drawing.names.len());
        let mut walk = false;
        for row in &drawing.names {
            let r = Box2 { center: row.bounds.center(), axis: row.axis, half: row.ink_half };
            rows.push(r);
            walk |= walks.iter().any(|w| w.points.array_windows().any(|&edge| r.intersects_track(edge, w.radius(u))));
            for &(j, b) in &boxes {
                if j == i {
                    continue;
                }
                if r.stacked(b) {
                    stacked.insert([&names[j].station, &names[i].station]);
                }
                let v = delta(r.center, b.center);
                let gap = [r.axis, right(r.axis), b.axis, right(b.axis)]
                    .into_iter()
                    .map(|a| dot(v, a).abs() - r.extent(a) - b.extent(a))
                    .fold(f64::NEG_INFINITY, f64::max)
                    / u;
                min_gap = min_gap.min(gap);
                if gap < 0.5 - 1e-7 {
                    tight.push((text(), names[j].text.join(" "), gap));
                }
            }
            boxes.push((i, r));
        }
        let reading = attribution.measure(owner, &rows);
        let d = reading.owner / u;
        let id = |j: usize| &map.stations[j].id;
        let nearest = reading.nearest.map(|(b, j)| (b / u, id(j)));
        if let Some((b, other)) = nearest.filter(|_| reading.ambiguous()) {
            ambiguous.push(json!({"station":name.station, "name":text(), "other":other,
                "a":d,"b":b,"ratio":reading.ratio(),"along":reading.along.map(id)}));
        }
        if let Some((other, id)) = nearest.filter(|(other, _)| *other <= d + 1e-7) {
            unclear.push((text(), id, d, other));
        }
        if walk {
            hits.push(text());
        }
        if d > 2.5 + 1e-7 {
            far.push((text(), d));
            let p = m.center();
            let q = boxes[boxes.len() - drawing.names.len()..]
                .iter()
                .min_by(|a, b| a.1.distance2(p).total_cmp(&b.1.distance2(p)))
                .unwrap()
                .1
                .closest(p);
            distant.push((i, p, q, d, nearest));
        }
        max_distance = max_distance.max(d);
    }
    // Follow the shortest ray to the actual printed row. Test in both
    // directions: a nearby name can have an unambiguous owner of its own.
    let mut reach = vec![];
    for (i, p, q, d, nearest) in distant {
        let mut between = BTreeSet::new();
        let mut other = None;
        for &(j, r) in &boxes {
            if j == i {
                continue;
            }
            let dist = r.distance2(p).sqrt() / u;
            if other.is_none_or(|(best, _)| dist < best) {
                other = Some((dist, j));
            }
            if r.intersects_track([p, q], -crate::label::PAD) {
                between.insert(j);
            }
        }
        let label_id = |j: usize| json!([names[j].station, names[j].text]);
        let stations: Vec<_> = map
            .stations
            .iter()
            .zip(&markers)
            .filter(|(s, m)| s.id != names[i].station && point_distance(m.center(), p, q) <= m.radius(u))
            .map(|(s, _)| &s.id)
            .collect();
        // Ignore ink at the station itself. The line envelopes also
        // include the deviation of each arc from its chord.
        let m = &markers[indices[&names[i].station]];
        let start = along(p, direction(p, q), m.radius(u).max(0.65 * u));
        let lines: BTreeSet<_> =
            drawing.walk_rails.iter().filter(|r| segment_distance(r.a, r.b, start, q) <= r.radius).map(|r| r.line).collect();
        let walk = walks.iter().any(|w| w.points.array_windows().any(|&[a, b]| segment_distance(a, b, start, q) <= w.radius(u)));
        reach.push(
            json!({"label":label_id(i),"distance":d,"station":nearest,"neighbour":other.map(|(dist,j)|(dist,label_id(j))),
            "between":between.into_iter().map(label_id).collect::<Vec<_>>(),"lines":lines,"walk":walk,"markers":stations,
            "offset":delta(q,p).map(|v|v/u),"angle":names[i].angle}),
        );
    }
    let page = page_details(map, theme.text_size, None);
    let dots: BTreeMap<_, _> = dots.into_iter().map(|(i, reason)| (&map.stations[i].id, reason)).collect();
    json!({"ambiguous_count":ambiguous.len(),"ambiguous":ambiguous,"dots":dots,"stacked":stacked,"reach":reach,"unclear":unclear,"bad_angle":bad_angle,"count":names.len(),"up":up,"down":down,"wrapped":wrapped,"three":three,"far":far,"max_distance":max_distance,"min_gap":min_gap,"tight":tight,"walk":hits,"px":2600.*smallest/page.size[0],"ratio":largest/smallest,"width":page.size[0],"em":smallest,"pen":u})
}
