use super::{
    along, badge, badge_size, delta, escape, short, Color, Drawing, LegendPosition, LinePaint, Map, MapLine, Num, Point, Rect,
};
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
    if drawing.paper_color.is_some() {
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

pub(super) fn legend(
    drawing: &mut Drawing,
    map: &Map,
    colors: &[LinePaint],
    size: f64,
    foreground: Rect,
    paper: Option<(f64, f64)>,
    position: LegendPosition,
) -> Option<Rect> {
    let lines: &[MapLine] = if position == LegendPosition::Hidden { &[] } else { &map.lines };
    if map.name.is_empty() && lines.is_empty() && map.attribution.trim().is_empty() {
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
    let small = if modern { 0.88 } else { 0.8 } * size;
    let gap = 0.8 * size;
    let name_gap = 0.5 * size;
    // Reserve a column for comparing solid and dashed routes only when
    // a listed line is under construction. Fit three dashes and two gaps.
    let sample_width = 0.22 * size;
    let sample_length = 13. * sample_width;
    let samples = !lines.is_empty() && colors.iter().any(|paint| paint.construction);
    let sample_space = if samples { sample_length + name_gap } else { 0. };
    let mut order: Vec<_> = (0..lines.len()).collect();
    order.sort_by(|&i, &j| natural_order(short(&lines[i]), short(&lines[j])));
    let count = if modern && lines.iter().all(|line| description(line).is_empty() && short(line).chars().count() <= 4) {
        order.len().clamp(1, 5)
    } else {
        order.len().div_ceil(12).clamp(1, 3)
    };
    let rows = order.len().div_ceil(count);
    let mut columns = Vec::new();
    let mut width = 0.0;
    let mut start = 0;
    for col in 0..count {
        let end = start + order.len() / count + usize::from(col < order.len() % count);
        let column = &order[start..end];
        start = end;
        if col > 0 {
            width += 1.25 * size;
        }
        columns.push((column, width));
        width += sample_space;
        // The widest badge and longest description rarely share a row.
        width += column
            .iter()
            .map(|&i| {
                let line = &lines[i];
                let name = description(line);
                badge_size(line, size)[0] + if name.is_empty() { 0.0 } else { name_gap + text_width(name, size) }
            })
            .fold(0.0, f64::max);
    }
    width = width.max(text_width(&map.name, title_size));
    let source = attribution(&map.attribution, width, small);
    // Wrap on the wider measure and reserve the space the resulting text uses.
    width = source.iter().map(|row| text_width(row, small)).fold(width, f64::max);
    let title_height = if map.name.is_empty() { 0.0 } else { title_size };
    let top = title_height + if title_height > 0.0 && rows > 0 { gap } else { 0.0 };
    let body = if rows == 0 { 0.0 } else { (2.0 * rows as f64 - 0.45) * size };
    let footer = top + body + if !source.is_empty() && top + body > 0.0 { gap } else { 0.0 };
    let height = footer + source.len() as f64 * 1.25 * small;
    // A fixed side takes precedence over paper fitting, even when the panel
    // is larger than the network along the other axis.
    let dims = [width, height];
    let [cx, cy] = foreground.center();
    let [left, top_edge] = foreground.min;
    let [right, bottom] = foreground.max;
    let [ordinary, area] = match position {
        LegendPosition::Auto | LegendPosition::Hidden => paper_box(drawing, dims, size, paper),
        LegendPosition::Top => [Rect::centered([cx, top_edge - size - height / 2.], dims); 2],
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
        if !map.name.is_empty() && (position != LegendPosition::Hidden || !source.is_empty()) {
            let _ = write!(
                drawing.body,
                r#"<path d="M{} {}h{}" stroke="{}" stroke-width="{}"/>"#,
                Num(x),
                Num(y + title_height + gap * 0.45),
                Num(width),
                Color([28, 28, 30]).on(bg),
                Num(size * 0.1)
            );
        }
    }
    if !map.name.is_empty() {
        text(&mut drawing.body, &map.name, [x, y + title_size * 0.85], title_size, true);
    }
    for (column, offset) in columns {
        let left = x + offset;
        for (row, &i) in column.iter().enumerate() {
            let line = &lines[i];
            let [w, h] = badge_size(line, size);
            let center = y + top + 2.0 * size * row as f64 + h / 2.0;
            if samples {
                sample(&mut drawing.body, &line.id, &colors[i], [left, center], sample_width, sample_length);
            }
            let left = left + sample_space;
            badge(&mut drawing.body, line, &colors[i], [left + w / 2.0, center], size, modern);
            let name = description(line);
            if !name.is_empty() {
                text(&mut drawing.body, name, [left + w + name_gap, center + 0.35 * size], size, false);
            }
        }
    }
    for (i, row) in source.iter().enumerate() {
        text(&mut drawing.body, row, [x, y + footer + (i as f64 * 1.25 + 0.85) * small], small, false);
    }
    drawing.body.push_str("</g>");
    Some(ordinary)
}

#[cfg(test)]
mod tests {
    use super::*;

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
