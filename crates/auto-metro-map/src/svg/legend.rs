use super::{along, badge, badge_size, delta, escape, short, Drawing, LegendPosition, LinePaint, Map, MapLine, Num, Point, Rect};
use crate::label::text_width;
use std::fmt::Write;

// Compare whole digit runs, even in names such as U10 and 3bis. Comparing
// significant digits by length avoids a fixed limit on line numbers.
pub(super) fn natural_order(left: &str, right: &str) -> std::cmp::Ordering {
    fn number(digits: &[u8]) -> (&[u8], &[u8]) {
        let len = digits.iter().take_while(|b| b.is_ascii_digit()).count();
        let zeros = digits[..len].iter().take_while(|&&b| b == b'0').count();
        (&digits[zeros..len], &digits[len..])
    }
    let (mut a, mut b) = (left.as_bytes(), right.as_bytes());
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let (m, rest_a) = number(a);
            let (n, rest_b) = number(b);
            (a, b) = (rest_a, rest_b);
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
            (a, b) = (&a[1..], &b[1..]);
            order
        };
        if !order.is_eq() {
            return order;
        }
    }
    a.len().cmp(&b.len()).then_with(|| left.cmp(right))
}

fn description(line: &MapLine) -> &str {
    if line.name.trim().eq_ignore_ascii_case(short(line).trim()) {
        ""
    } else {
        line.name.trim()
    }
}

// Search possible top left corners. All panels in a small enough region
// share a central rectangle. If it is blocked, discard the whole region.
fn inside(drawing: &Drawing, origins: Rect, dims: Point, gap: f64) -> Option<Rect> {
    let mut regions = vec![origins];
    // Limit work on adversarial dimensions and nearly solid drawings.
    for _ in 0..4096 {
        let region = regions.pop()?;
        let center = region.center();
        let panel = Rect::between(center, along(center, dims, 1.0));
        if drawing.clear(panel.grow(gap)) {
            return Some(panel);
        }
        let size = delta(region.max, region.min);
        if size[0] <= dims[0] && size[1] <= dims[1] {
            let common = Rect::between(region.max, along(region.min, dims, 1.0));
            if !drawing.clear(common.grow(gap)) {
                continue;
            }
        }
        let axis = usize::from(size[1] > size[0]);
        let mid = center[axis];
        if size[axis] <= gap / 16.0 || mid <= region.min[axis] || mid >= region.max[axis] {
            continue;
        }
        let (mut a, mut b) = (region, region);
        a.max[axis] = mid;
        b.min[axis] = mid;
        regions.extend([b, a]);
    }
    None
}

pub(super) fn legend_box(drawing: &Drawing, [w, h]: Point, gap: f64) -> Rect {
    let bounds = drawing.bounds();
    let [left, top] = bounds.min;
    let [right, bottom] = bounds.max;
    let corners = [
        ([right - w, top], [1.0, -1.0]),
        ([left, bottom - h], [-1.0, 1.0]),
        ([left, top], [-1.0, -1.0]),
        ([right - w, bottom - h], [1.0, 1.0]),
    ];
    if right - left >= w && bottom - top >= h {
        // Measure the extra clearance around each corner, including the
        // true outlines of diagonals. Break ties by the fixed corner order.
        let mut best = None;
        let mut clearance = -1.0;
        for (origin, _) in corners {
            let rect = Rect::between(origin, along(origin, [w, h], 1.0));
            if drawing.clear(rect.grow(gap)) {
                let (mut lo, mut hi) = (gap, (right - left).max(bottom - top));
                for _ in 0..14 {
                    let mid = (lo + hi) / 2.0;
                    if drawing.clear(rect.grow(mid)) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                if lo > clearance {
                    clearance = lo;
                    best = Some(rect);
                }
            }
        }
        let origins = Rect::between(bounds.min, [right - w, bottom - h]);
        if let Some(rect) = best.or_else(|| inside(drawing, origins, [w, h], gap)) {
            return rect;
        }
    }
    // Only expand the paper if no space was found inside it.
    let mut best = Rect::between([right + gap, top], [right + gap + w, top + h]);
    let mut area = f64::INFINITY;
    for step in 0..=16 {
        for ([x, y], [dx, dy]) in corners {
            let t = step as f64 / 16.0;
            for [u, v] in [[x + t * dx * (w + gap), y], [x, y + t * dy * (h + gap)]] {
                let rect = Rect::between([u, v], [u + w, v + h]);
                let canvas = bounds.union(rect);
                let [cw, ch] = delta(canvas.max, canvas.min);
                if cw * ch < area && drawing.clear(rect.grow(gap)) {
                    area = cw * ch;
                    best = rect;
                }
            }
        }
    }
    best
}

pub(super) fn paper_box(drawing: &Drawing, dims: Point, gap: f64, paper: Option<(f64, f64)>) -> [Rect; 2] {
    paper_box_with_slide(drawing, dims, gap, paper, false)
}

fn paper_box_with_slide(drawing: &Drawing, dims: Point, gap: f64, paper: Option<(f64, f64)>, slide: bool) -> [Rect; 2] {
    let ordinary = legend_box(drawing, dims, gap);
    let mut best = ordinary;
    let Some((target, margin)) = paper else { return [ordinary, best] };
    let network = drawing.bounds();
    let ratio = |legend| {
        let extent = network.union(legend).grow(margin);
        let [w, h] = delta(extent.max, extent.min);
        w / h
    };
    let mut error = (crate::math::ln(ratio(best)) - crate::math::ln(target)).abs();
    if (ratio(best) / target - 1.).abs() <= 0.03 {
        return [ordinary, best];
    }
    let [left, top] = network.min;
    let [right, bottom] = network.max;
    let [w, h] = dims;
    if slide || drawing.paper_color.is_some() {
        // Slide the panel part way past a corner. Parking its whole
        // width or height outside the network can waste a strip of paper.
        let width = right - left + 2. * margin;
        let height = bottom - top + 2. * margin;
        let dx = (target * height - width).clamp(0., w + 3. * gap);
        let dy = (width / target - height).clamp(0., h + 5. * gap);
        for [x, y] in [[left, top], [right - w, bottom - h], [left, bottom - h], [right - w, top]] {
            let sign = |near| if near { -1. } else { 1. };
            let origin = [x + sign(x == left) * dx, y + sign(y == top) * dy];
            let rect = Rect::between(origin, along(origin, dims, 1.));
            let next = (crate::math::ln(ratio(rect)) - crate::math::ln(target)).abs();
            if next + 1e-6 < error && drawing.clear(rect.grow(gap)) {
                best = rect;
                error = next;
            }
        }
    }
    for origin in [[right + gap, top], [left - gap - w, top], [left, bottom + gap], [left, top - gap - h]] {
        let rect = Rect::between(origin, along(origin, dims, 1.));
        let next = (crate::math::ln(ratio(rect)) - crate::math::ln(target)).abs();
        if next + 1e-6 < error && drawing.clear(rect.grow(gap)) {
            best = rect;
            error = next;
        }
    }
    [ordinary, best]
}

fn is_address(word: &str) -> bool {
    let address = word.trim_matches(['(', ')', '<', '>', '[', ']', ',', '.', ';']);
    if address.starts_with("https://") || address.starts_with("http://") {
        return true;
    }
    let host = address.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit_once('.').is_some_and(|(name, suffix)| {
        suffix.len() >= 2
            && suffix.bytes().all(|c| c.is_ascii_alphabetic())
            && name.split('.').all(|label| !label.is_empty() && label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
    })
}

fn attribution(source: &str, width: f64, size: f64) -> Vec<String> {
    let mut words = Vec::new();
    let mut pending = String::new();
    for word in source.split_whitespace() {
        if !pending.is_empty() {
            pending.push(' ');
        }
        pending.push_str(word);
        if word != "©" {
            // A copyright mark and its following word share a row.
            words.push((std::mem::take(&mut pending), is_address(word)));
        }
    }
    if !pending.is_empty() {
        if let Some((word, address)) = words.last_mut() {
            word.push(' ');
            word.push_str(&pending);
            *address = false;
        } else {
            words.push((pending, false));
        }
    }
    if words.is_empty() {
        return Vec::new();
    }
    let width = words
        .iter()
        .filter(|(_, address)| !address)
        .map(|(word, _)| text_width(word, size))
        .fold(width.max(26.0 * size), f64::max);

    let mut rows = Vec::new();
    let mut row = String::new();
    let mut used = 0.0;
    let space = text_width(" ", size);
    for (word, _) in words {
        let advance = text_width(&word, size);
        if !row.is_empty() {
            if used + space + advance > width {
                rows.push(std::mem::take(&mut row));
                used = 0.0;
            } else {
                row.push(' ');
                used += space;
            }
        }
        if advance <= width {
            row.push_str(&word);
            used += advance;
            continue;
        }
        // Only a web address wider than a whole row reaches this split.
        for ch in word.chars() {
            let advance = text_width(ch.encode_utf8(&mut [0; 4]), size);
            if !row.is_empty() && used + advance > width {
                rows.push(std::mem::take(&mut row));
                used = 0.0;
            }
            row.push(ch);
            used += advance;
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows
}

// Use the same advances for layout and SVG. A fallback font on another
// machine must not move a word into the next column.
fn text(out: &mut impl Write, content: &str, [x, y]: Point, size: f64, bold: bool) {
    let weight = if bold { r#" font-weight="700""# } else { "" };
    let _ = write!(
        out,
        r#"<text x="{}" y="{}" font-size="{}"{weight} textLength="{}" lengthAdjust="spacingAndGlyphs">{}</text>"#,
        Num(x),
        Num(y),
        Num(size),
        Num(text_width(content, size)),
        escape(content)
    );
}

fn sample(out: &mut impl Write, id: &str, paint: &LinePaint, [x, y]: Point, width: f64, length: f64) {
    let mut stroke = |color: &str, thickness: f64| {
        let _ = write!(
            out,
            r#"<path data-sample="{}" d="M{} {}h{}" stroke="{color}" stroke-width="{}""#,
            escape(id),
            Num(x),
            Num(y),
            Num(length),
            Num(thickness)
        );
        paint.dashes(out, width);
        let _ = out.write_str("/>");
    };
    if let Some(edge) = paint.edge {
        stroke(&edge.to_string(), width);
        stroke(&paint.color, width * 0.875);
    } else {
        stroke(&paint.color, width);
    }
}

// Get the scale from the network's extent before placing the furniture. A
// long legend cannot make its own type larger by making the sheet larger.
pub(super) fn type_size(foreground: Rect, station_size: f64) -> f64 {
    let [width, height] = delta(foreground.max, foreground.min);
    station_size.max(width / 136.).max(height / 185.)
}

// The route search needs a stable estimate of the furniture before the
// final sheet has a scale or terminus table. Measure its compact route key
// without treating the final header and endpoint text as routing obstacles.
pub(super) fn trial(drawing: &mut Drawing, map: &Map, size: f64, foreground: Rect, paper: Option<(f64, f64)>) -> Option<Rect> {
    if map.name.is_empty() && map.lines.is_empty() && map.attribution.trim().is_empty() {
        return None;
    }
    let modern = drawing.paper_color.is_some();
    let size = if modern {
        let [w, h] = delta(foreground.max, foreground.min);
        size * (w.max(h) / (size * 137.)).clamp(1., 1.95)
    } else {
        size
    };
    let title_size = if modern { 2.25 } else { 1.8 } * size;
    let credit_size = if modern { 0.88 } else { 0.8 } * size;
    let gap = 0.8 * size;
    let mut order: Vec<_> = map.lines.iter().collect();
    order.sort_by(|a, b| natural_order(short(a), short(b)));
    let count = if modern && order.iter().all(|line| description(line).is_empty() && short(line).chars().count() <= 4) {
        order.len().clamp(1, 5)
    } else {
        order.len().div_ceil(12).clamp(1, 3)
    };
    let rows = order.len().div_ceil(count);
    let mut width = (count - 1) as f64 * 1.25 * size;
    let mut start = 0;
    for column in 0..count {
        let end = start + order.len() / count + usize::from(column < order.len() % count);
        width += order[start..end]
            .iter()
            .map(|line| {
                let name = description(line);
                badge_size(line, size)[0] + if name.is_empty() { 0. } else { 0.5 * size + text_width(name, size) }
            })
            .fold(0., f64::max);
        start = end;
    }
    width = width.max(text_width(&map.name, title_size));
    let source = attribution(&map.attribution, width, credit_size);
    width = source.iter().map(|row| text_width(row, credit_size)).fold(width, f64::max);
    let title = if map.name.is_empty() { 0. } else { title_size };
    let body = if rows == 0 { 0. } else { (2. * rows as f64 - 0.45) * size };
    let top = title + if title > 0. && body > 0. { gap } else { 0. };
    let footer = if !source.is_empty() && top + body > 0. { gap } else { 0. };
    let height = top + body + footer + source.len() as f64 * 1.25 * credit_size;
    let [ordinary, area] = paper_box(drawing, [width, height], size, paper);
    drawing.occupied.push(area);
    Some(ordinary)
}

pub(super) fn header(drawing: &mut Drawing, map: &Map, size: f64, gap: f64) -> Option<Rect> {
    let title = if map.legend.local.trim().is_empty() { map.name.trim() } else { map.legend.local.trim() };
    let sub = [map.legend.english.trim(), map.legend.date.trim()]
        .into_iter()
        .filter(|value| !value.is_empty() && *value != title)
        .collect::<Vec<_>>()
        .join("  ·  ");
    if title.is_empty() && sub.is_empty() {
        return None;
    }

    let title_size = 2.45 * size;
    let subtitle_size = 0.98 * size;
    let after_title = if title.is_empty() { 0. } else { title_size * 1.14 };
    let width = text_width(title, title_size).max(text_width(&sub, subtitle_size));
    let height = after_title + if sub.is_empty() { 0. } else { subtitle_size * 1.22 };
    let [left, top] = drawing.bounds().min;
    let change = |y| Rect::between([left, y], [left + width, y + height]);
    let mut area = change(top);
    if !drawing.clear(area.grow(gap)) {
        // Hold the left edge of the sheet. If the corner is occupied, move
        // just far enough above the foreground to clear it.
        let (mut lo, mut hi) = (top - height - gap - 0.01, top);
        for _ in 0..12 {
            let mid = (lo + hi) / 2.;
            if drawing.clear(change(mid).grow(gap)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        area = change(lo);
    }
    drawing.occupied.push(area);
    if drawing.body.is_enabled() {
        let [x, y] = area.min;
        drawing.body.push_str(r#"<g id="map-header" xml:space="preserve">"#);
        if !title.is_empty() {
            text(&mut drawing.body, title, [x, y + 0.83 * title_size], title_size, true);
        }
        if !sub.is_empty() {
            text(&mut drawing.body, &sub, [x, y + after_title + 0.83 * subtitle_size], subtitle_size, false);
        }
        drawing.body.push_str("</g>");
    }
    Some(area)
}

struct KeyRow<'a> {
    line: usize,
    name: &'a str,
    termini: Vec<String>,
    badge: Point,
}

impl KeyRow<'_> {
    fn height(&self, size: f64, small: f64) -> f64 {
        (1.74 * size).max((self.termini.len() as f64 * 1.21 + 0.34) * small)
    }
}

struct Column<'a> {
    x: f64,
    rows: &'a [KeyRow<'a>],
    badge_width: f64,
    name_width: f64,
}

pub(super) fn legend(
    drawing: &mut Drawing,
    map: &Map,
    colors: &[LinePaint],
    station_size: f64,
    foreground: Rect,
    paper: Option<(f64, f64)>,
    position: LegendPosition,
) -> Option<Rect> {
    let lines: &[MapLine] = if position == LegendPosition::Hidden { &[] } else { &map.lines };
    if lines.is_empty() && map.attribution.trim().is_empty() {
        return None;
    }
    let modern = drawing.paper_color.is_some();
    let size = type_size(foreground, station_size);
    let small = 0.86 * size;
    let credit_size = station_size * if modern { 0.88 } else { 0.8 };
    let gap = 0.68 * size;
    // A comparison swatch is useful when at least one route is dashed.
    let sample_width = 0.22 * size;
    let sample_length = 13. * sample_width;
    let samples = !lines.is_empty() && colors.iter().any(|paint| paint.construction);
    let sample_space = if samples { sample_length + gap } else { 0. };

    let mut order = (0..lines.len()).collect::<Vec<_>>();
    order.sort_by(|&i, &j| natural_order(short(&lines[i]), short(&lines[j])));
    let rows = order
        .into_iter()
        .map(|i| {
            let line = &lines[i];
            let termini =
                map.legend.termini.get(&line.id).into_iter().flatten().map(|[from, to]| format!("{from} → {to}")).collect();
            KeyRow { line: i, name: description(line), termini, badge: badge_size(line, size) }
        })
        .collect::<Vec<_>>();
    let count = if rows.iter().all(|row| row.name.is_empty() && row.termini.is_empty()) {
        rows.len().div_ceil(12).clamp(1, 5)
    } else if matches!(position, LegendPosition::Left | LegendPosition::Right) {
        rows.len().div_ceil(20).clamp(1, 3)
    } else if matches!(position, LegendPosition::Top | LegendPosition::Bottom) {
        rows.len().div_ceil(6).clamp(1, 4)
    } else {
        rows.len().div_ceil(10).clamp(1, 3)
    };
    let count_rows = rows.len().div_ceil(count);
    let mut heights = vec![0_f64; count_rows];
    let mut columns = Vec::with_capacity(count);
    let mut width = 0.;
    let mut start = 0;
    for column in 0..count {
        let end = start + rows.len() / count + usize::from(column < rows.len() % count);
        let rows = &rows[start..end];
        start = end;
        if column > 0 {
            width += 1.65 * size;
        }
        let mut badge_width = 0_f64;
        let mut name_width = 0_f64;
        let mut termini_width = 0_f64;
        for (row, h) in rows.iter().zip(&mut heights) {
            *h = h.max(row.height(size, small));
            badge_width = badge_width.max(row.badge[0]);
            name_width = name_width.max(text_width(row.name, size));
            for terminus in &row.termini {
                termini_width = termini_width.max(text_width(terminus, small));
            }
        }
        let name_width = if name_width > 0. { gap + name_width } else { 0. };
        columns.push(Column { x: width, rows, badge_width, name_width });
        width += sample_space + badge_width + name_width;
        if termini_width > 0. {
            width += gap + termini_width;
        }
    }
    let source = attribution(&map.attribution, width, credit_size);
    width = source.iter().map(|row| text_width(row, credit_size)).fold(width, f64::max);
    let body: f64 = heights.iter().sum();
    let footer = if !source.is_empty() && body > 0. { body + gap } else { body };
    let height = footer + source.len() as f64 * 1.25 * credit_size;
    let dims = [width, height];
    let [cx, cy] = foreground.center();
    let [left, top] = foreground.min;
    let [right, bottom] = foreground.max;
    let [ordinary, area] = match position {
        LegendPosition::Auto | LegendPosition::Hidden => paper_box_with_slide(drawing, dims, size, paper, true),
        LegendPosition::Top => [Rect::centered([cx, top - size - height / 2.], dims); 2],
        LegendPosition::Right => [Rect::centered([right + size + width / 2., cy], dims); 2],
        LegendPosition::Bottom => [Rect::centered([cx, bottom + size + height / 2.], dims); 2],
        LegendPosition::Left => [Rect::centered([left - size - width / 2., cy], dims); 2],
    };
    drawing.occupied.push(area);
    if !drawing.body.is_enabled() {
        return Some(ordinary);
    }

    let [x, y] = area.min;
    drawing.body.push_str(r#"<g id="legend">"#);
    if let Some(bg) = drawing.paper_color {
        let _ = write!(
            drawing.body,
            r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{bg}"/>"#,
            Num(x),
            Num(y),
            Num(width),
            Num(height)
        );
    }
    for column in columns {
        let left = x + column.x;
        let mut top = y;
        for (row, height) in column.rows.iter().zip(&heights) {
            let line = &lines[row.line];
            let center = top + row.badge[1] / 2.;
            if samples {
                sample(&mut drawing.body, &line.id, &colors[row.line], [left, center], sample_width, sample_length);
            }
            let left = left + sample_space;
            badge(&mut drawing.body, line, &colors[row.line], [left + row.badge[0] / 2., center], size, modern);
            let name_x = left + column.badge_width + gap;
            let baseline = center + 0.35 * size;
            if !row.name.is_empty() {
                text(&mut drawing.body, row.name, [name_x, baseline], size, false);
            }
            let ends_x = name_x + column.name_width;
            for (i, end) in row.termini.iter().enumerate() {
                text(&mut drawing.body, end, [ends_x, baseline + i as f64 * 1.21 * small], small, false);
            }
            top += height;
        }
    }
    for (i, row) in source.iter().enumerate() {
        text(&mut drawing.body, row, [x, y + footer + (i as f64 * 1.25 + 0.85) * credit_size], credit_size, false);
    }
    drawing.body.push_str("</g>");
    Some(ordinary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_routes_print_supplied_words_without_inventing_termini_for_rings() {
        let mut network: crate::Network = serde_json::from_str(
            r##"{"name":"Bay & City","names":{"local":"港城","en":"Bay & City"},"data_date":"2026-09-18",
                "stations":[{"id":"a","name":"West","lon":0,"lat":0},
                            {"id":"b","name":"Central","lon":1,"lat":0},
                            {"id":"c","name":"East","lon":2,"lat":0}],
                "lines":[{"id":"L","name":"Main","short":"1","color":"#aa0000",
                          "paths":[["a","b","c"],["c","b","a"]]},
                         {"id":"R","name":"Ring","short":"R","color":"#0000aa",
                          "paths":[["a","b","c","a"]]}]}"##,
        )
        .unwrap();
        let mut map = Map {
            lines: network
                .lines
                .iter()
                .map(|line| MapLine {
                    id: line.id.clone(),
                    short: line.short.clone(),
                    name: line.name.clone(),
                    ..MapLine::default()
                })
                .collect(),
            ..Map::default()
        };
        map.set_legend_content(&network, &crate::Options::default());
        let svg = super::super::render(&map, &super::super::Theme::default());
        assert!(svg.contains(">港城</text>"));
        assert!(svg.contains(">Bay &amp; City  ·  2026-09-18</text>"));
        assert!(svg.contains(">Main</text>") && svg.contains(">Ring</text>"));
        assert_eq!(svg.matches(">West → East</text>").count(), 1);
        assert_eq!(svg.matches(" → ").count(), 1);

        network.name.clear();
        network.names.clear();
        network.data_date.clear();
        map.set_legend_content(&network, &crate::Options::default());
        let svg = super::super::render(&map, &super::super::Theme::default());
        assert!(!svg.contains(r#"id="map-header""#));
        assert!(svg.contains(">West → East</text>"));
    }

    #[test]
    fn only_addresses_can_break_inside_a_word() {
        for word in ["(rail-2.city.CN),", "[map.org?lang=中文]", "<data.uk#rail>;", "http://metro/a", "https://metro"] {
            assert!(is_address(word), "{word}");
        }
        for word in ["地图", "Edition.2026", "line.x", "route.c2", "rail..org", "rail_map.org"] {
            assert!(!is_address(word), "{word}");
        }
    }

    #[test]
    fn copyright_moves_with_the_next_word_at_the_space_boundary() {
        let size = 8.;
        let lead = format!("{} 制图", "线路".repeat(11));
        let credit = format!("{lead} © City");
        let width = text_width(&credit, size);
        assert_eq!(attribution(&credit, width, size), [credit.as_str()]);
        for limit in [width.next_down(), 0.] {
            assert_eq!(attribution(&credit, limit, size), [lead.as_str(), "© City"]);
        }

        let word = format!("{}.2026", "Cartography".repeat(6));
        assert_eq!(attribution(&format!("{word}   © "), 0., size), [format!("{word} ©")]);
        assert_eq!(attribution("  © \t ©  ", 0., size), ["© ©"]);
        assert_eq!(attribution(" © ", 0., size), ["©"]);
        assert!(attribution(" \n\t ", 0., size).is_empty());
    }

    #[test]
    fn address_wraps_at_the_last_glyph_that_fits() {
        let size = 8.;
        // The narrow host and full-width path have exactly additive advances.
        let prefix = format!("it.it/{}", "线".repeat(25));
        let url = format!("{prefix}站{}?from=东&to=西#map", "换乘".repeat(30));
        let width = text_width(&prefix, size);
        for (limit, first) in [
            (width.next_down(), prefix.strip_suffix('线').unwrap()),
            (width, prefix.as_str()),
            (width.next_up(), prefix.as_str()),
        ] {
            let rows = attribution(&url, limit, size);
            assert_eq!(rows[0], first);
            assert!(rows.len() >= 3);
            assert!(rows.iter().all(|row| !row.is_empty() && text_width(row, size) <= limit));
            assert_eq!(rows.concat(), url);
        }
        let full = text_width(&url, size);
        assert!(attribution(&url, full.next_down(), size).len() > 1);
        assert_eq!(attribution(&url, full, size), [url.as_str()]);
    }

    #[test]
    fn mixed_credits_fill_the_measured_legend_without_losing_text() {
        let url = format!("https://maps.example/{}?line=2&lang=中文#南站", "线路/data/".repeat(20));
        let source = format!("  地铁  Metro\t©   (rail-2.city.cn), \n ©  {url}  ");
        let size = 10.;
        let small = 0.8 * size;
        let rows = attribution(&source, 0., small);
        assert_eq!(rows[0], "地铁 Metro © (rail-2.city.cn),");
        assert!(rows.len() > 2 && rows[1].starts_with("© https://"));
        assert!(rows.iter().all(|row| !row.is_empty() && !row.ends_with('©') && text_width(row, small) <= 26. * small));
        // Only the break before the URL replaces a space. Its internal breaks add none.
        let normalized = source.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(format!("{} {}", rows[0], rows[1..].concat()), normalized);

        let map = Map { attribution: source, ..Map::default() };
        let mut drawing = Drawing::default();
        let bounds = Rect::between([0.; 2], [100.; 2]);
        let panel = legend(&mut drawing, &map, &[], size, bounds, None, LegendPosition::Bottom).unwrap();
        let [width, height] = delta(panel.max, panel.min);
        let widest = rows.iter().map(|row| text_width(row, small)).fold(0., f64::max);
        assert!((width - widest).abs() < 1e-9);
        assert_eq!(height, rows.len() as f64 * 1.25 * small);

        let svg = drawing.body.0.unwrap();
        let painted: Vec<_> =
            svg.split("<text ").skip(1).map(|s| s.split_once('>').unwrap().1.split('<').next().unwrap()).collect();
        assert_eq!(painted, rows.iter().map(|row| escape(row)).collect::<Vec<_>>());
    }

    #[test]
    fn credits_keep_words_and_fit_long_addresses() {
        let address = "data.wien.gv.at";
        let rows = attribution(&format!("Contributors and data © {address}"), 0.0, 1.0);
        assert_eq!(rows, [format!("Contributors and data © {address}")]);

        let lead = "W".repeat(23);
        let rows = attribution(&format!("{lead} © {address}"), 0.0, 1.0);
        assert_eq!(rows, [lead, format!("© {address}")]);

        let long_word = "Cartography".repeat(6);
        let rows = attribution(&format!("© {long_word}"), 30.0, 1.0);
        assert_eq!(rows, [format!("© {long_word}")]);

        let long_url = format!("https://{address}/{}", "dataset/".repeat(12));
        let rows = attribution(&long_url, 30.0, 1.0);
        assert!(rows.len() > 1);
        assert!(rows.iter().all(|row| text_width(row, 1.0) <= 30.0));
        assert_eq!(rows.concat(), long_url);
    }
}
