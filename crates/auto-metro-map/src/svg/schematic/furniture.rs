use super::*;

pub(super) fn measure(text: &str, fs: f64, bold: f64) -> f64 {
    text.chars()
        .map(|c| {
            if crate::text::cjk(c) {
                return 1.;
            }
            let width = match c {
                ' ' | 'i' | 'l' | 'I' | '.' | ',' | ':' | ';' | '!' | '\'' | '’' | '|' => 0.3,
                't' | 'f' | 'r' | '-' | '(' | ')' | '/' | '·' => 0.4,
                'M' | 'W' | '@' | '%' => 0.92,
                'm' | 'w' => 0.84,
                '0'..='9' => 0.62,
                _ if c.is_uppercase() => 0.7,
                _ => 0.57,
            };
            width * bold
        })
        .sum::<f64>()
        * fs
}

pub(in crate::svg) fn badge_size(line: &MapLine, fs: f64) -> Point {
    let h = fs * 2.7 / 1.84;
    [(measure(short(line), fs, 1.12) + fs * 1.4 / 1.84).max(h), h]
}

pub(in crate::svg) fn badge(out: &mut Markup, line: &MapLine, paint: &LinePaint, [x, y]: Point, fs: f64) {
    if !out.is_enabled() {
        return;
    }
    let [w, h] = badge_size(line, fs);
    let _ = write!(
        out,
        r#"<rect data-badge="{}" x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{}""#,
        escape(&line.id),
        Num(x - w / 2.),
        Num(y - h / 2.),
        Num(w),
        Num(h),
        Num(h / 2.),
        paint.color
    );
    if let Some(edge) = paint.edge {
        let _ = write!(out, r#" stroke="{edge}" stroke-width="{}" paint-order="stroke fill""#, Num(0.28 * fs / 1.84));
    }
    let _ = write!(
        out,
        r#"/><text x="{}" y="{}" text-anchor="middle" font-size="{}" font-weight="700" fill="{}">{}</text>"#,
        Num(x),
        Num(y + 0.355 * fs),
        Num(fs),
        paint.lettering,
        escape(short(line))
    );
}

fn key(out: &mut Markup, [x, y]: Point, index: usize, u: f64, p: Palette) {
    let w = 5.6 * u;
    let sample = p.sample;
    if index != 2 {
        let span = if index == 3 { w - u } else { w };
        markers::stroke(out, &[[x, y], [x + span, y]], u, sample, None);
    }
    let middle = [x + w / 2., y];
    match index {
        0 => markers::circle(out, middle, 0.33 * u, p.face),
        1 => {
            markers::circle(out, middle, 1.1 * u, p.ring());
            markers::circle(out, middle, 0.8 * u, p.face);
        }
        2 => {
            let pair = [[x + 1.1 * u, y], [x + w - 1.1 * u, y]];
            for (color, r, width) in [(p.ring(), 1.1, 1.), (p.face, 0.8, 0.44)] {
                markers::stroke(out, &pair, width * u, color, None);
                for at in pair {
                    markers::circle(out, at, r * u, color);
                }
            }
        }
        _ => markers::end(out, [x + w - u, y], u, p.face, &sample.to_string()),
    }
}

fn heading(out: &mut Markup, map: &Map, script: Script, p: Palette, [x, y]: Point, v: f64) -> Rect {
    let mut frame = Rect::between([x, y], [x, y]);
    let fs = 3.6 * v;
    let title = map.name.trim();
    let mut sub = Vec::new();
    if !title.is_empty() {
        let cjk = title.chars().next().is_some_and(crate::text::cjk);
        let left = x - if cjk { 0.05 } else { 0.07 } * fs;
        let base = y - 3.36 * v;
        let spacing = if cjk { 0.06 } else { -0.02 } * fs;
        let _ = write!(
            out,
            r#"<g id="title"><text x="{}" y="{}" font-size="{}" font-weight="700" letter-spacing="{}">{}</text>"#,
            Num(left),
            Num(base),
            Num(fs),
            Num(spacing),
            escape(title)
        );
        frame.min[1] = base - fs * if cjk { 0.88 } else { 0.74 };
        frame.max[0] = left + measure(title, fs, 1.12) + spacing * title.chars().count() as f64;
        sub.push(script.words()[0].to_owned());
        let english = map.legend.english.trim();
        if !english.is_empty() && !english.eq_ignore_ascii_case(title) {
            sub.push(english.to_uppercase());
        }
    } else {
        out.push_str(r#"<g id="title">"#);
    }
    if !map.legend.date.trim().is_empty() {
        sub.push(map.legend.date.trim().to_owned());
    }
    if !sub.is_empty() {
        let text = sub.join("　");
        let size = 0.74 * v;
        let _ = write!(
            out,
            r#"<text x="{}" y="{}" font-size="{}" font-weight="500" fill="{}" letter-spacing="{}">{}</text>"#,
            Num(x),
            Num(y - 2. * v),
            Num(size),
            p.sub,
            Num(0.16 * size),
            escape(&text)
        );
        frame.min[1] = frame.min[1].min(y - 2. * v - size);
        frame.max[0] = frame.max[0].max(x + measure(&text, size, 1.) + 0.16 * size * text.chars().count() as f64);
    }
    out.push_str("</g>");
    frame
}

struct Item<'a> {
    index: usize,
    width: f64,
    name: &'a str,
    text: f64,
}

fn column(items: &[Item], gap: f64) -> (f64, f64) {
    let slot = items.iter().filter(|i| !i.name.is_empty()).map(|i| i.width).fold(0., f64::max);
    let width = items.iter().map(|i| i.width.max(slot + gap + i.text)).fold(0., f64::max);
    (slot, width)
}

pub(super) fn paint(
    drawing: &mut Drawing,
    map: &Map,
    colors: &[LinePaint],
    ink: Ink,
    p: Palette,
    frame: Rect,
    position: LegendPosition,
) -> Rect {
    let out = &mut drawing.body;
    let Rect { min: [left, top], max: [right, bottom] } = frame;
    let v = ((right - left) / 100.).max(0.01);
    let script = Script::of(map);
    // A long translated title must fit the same frame as the tracks.
    let header = heading(&mut Markup(None), map, script, p, [left, top], v);
    let title_scale = ((right - left) / (header.max[0] - left).max(v)).min(1.);
    let mut page = frame.union(heading(out, map, script, p, [left, top], v * title_scale));
    let mut credit = bottom;
    let size = (0.64 * v).max(1.1 * ink.size);
    if position != LegendPosition::Hidden && !map.lines.is_empty() {
        let words = &script.words()[1..];
        let fs = size * 0.906;
        let row = size * 2.22;
        let gap = 0.36 * v;
        let gutter = 1.5 * v;
        let ku = 1.5 * ink.width / 1.25;
        let symbols = 5.6 * ku + gap + words.iter().map(|s| measure(s, size, 1.)).fold(0., f64::max);
        let mut items: Vec<_> = map
            .lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let name = if short(line).trim() == line.name.trim() { "" } else { line.name.trim() };
                Item { index, width: badge_size(line, fs)[0], name, text: measure(name, size, 1.) }
            })
            .collect();
        items.sort_by(|a, b| legend::natural_order(short(&map.lines[a.index]), short(&map.lines[b.index])));
        let mut rows = words.len();
        let width = loop {
            let used = items.chunks(rows).map(|col| column(col, gap).1 + gutter).sum::<f64>() + gutter + symbols;
            if used <= right - left || rows >= items.len() {
                break used.max(right - left);
            }
            rows += 1;
        };
        // Even one column can exceed a narrow network. Scale the key
        // about its own corner, leaving the route geometry untouched.
        let fit = ((right - left) / width).min(1.);
        let first = 1.3 * v + fs * 2.7 / 1.84 / 2.;
        let height = first + (rows - 1) as f64 * row + size.max(1.1 * ku);
        let (x, y) = match position {
            LegendPosition::Top => (left, page.min[1] - 1.8 * v - height),
            LegendPosition::Right => (right + 1.8 * v, top),
            LegendPosition::Left => (left - 1.8 * v - width, top),
            _ => (left, bottom + 1.8 * v),
        };
        if fit < 1. {
            let _ = write!(out, r#"<g transform="translate({x} {y}) scale({fit}) translate({} {})">"#, -x, -y);
        }
        let _ = write!(
            out,
            r#"<g id="legend" font-size="{}"><path d="M{} {}H{}" stroke="{}" stroke-width="{}"/>"#,
            Num(size),
            Num(x),
            Num(y),
            Num(x + width),
            p.rule,
            Num(0.03 * v)
        );
        let baseline = |i| y + first + i as f64 * row;
        let mut col_x = x;
        for col in items.chunks(rows) {
            let (slot, w) = column(col, gap);
            for (i, item) in col.iter().enumerate() {
                let line = &map.lines[item.index];
                let paint = &colors[item.index];
                let at = baseline(i);
                badge(out, line, paint, [col_x + item.width / 2., at], fs);
                if !item.name.is_empty() {
                    let _ = write!(
                        out,
                        r#"<text x="{}" y="{}">{}</text>"#,
                        Num(col_x + slot + gap),
                        Num(at + 0.355 * size),
                        escape(item.name)
                    );
                }
                if paint.construction {
                    let _ = write!(
                        out,
                        r#"<path d="M{} {}h{}" stroke="{}" stroke-width="{}" stroke-dasharray="{} {}"/>"#,
                        Num(col_x),
                        Num(at + 0.89 * size),
                        Num(item.width),
                        paint.color,
                        Num(0.12 * size),
                        Num(0.36 * size),
                        Num(0.24 * size)
                    );
                }
            }
            col_x += w + gutter;
        }
        let key_x = x + width - symbols;
        for (i, text) in words.iter().enumerate() {
            let at = y + first + i as f64 * row;
            key(out, [key_x, at], i, ku, p);
            let _ = write!(out, r#"<text x="{}" y="{}">{text}</text>"#, Num(key_x + 5.6 * ku + gap), Num(at + 0.355 * size));
        }
        out.push_str("</g>");
        if fit < 1. {
            out.push_str("</g>");
        }
        page = page.union(Rect::between([x, y], [x + width * fit, y + height * fit]));
        credit = bottom.max(y + (baseline(rows - 1) - y) * fit);
    }
    let source = map.attribution.trim();
    if !source.is_empty() {
        let fs = (0.44 * v).min((right - left) / measure(source, 1., 1.).max(1.));
        let y = credit + 1.5 * v + fs;
        let _ = write!(
            out,
            r#"<text id="credit" x="{}" y="{}" font-size="{}" fill="{}">{}</text>"#,
            Num(left),
            Num(y),
            Num(fs),
            p.sub,
            escape(source)
        );
        page.max[1] = page.max[1].max(y);
        page.max[0] = page.max[0].max(left + measure(source, fs, 1.));
    }
    page.grow(2.2 * v)
}
