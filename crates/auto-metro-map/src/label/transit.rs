//! Retype the selected drawing. The route and paper searches have already
//! finished, so a label cannot change a bearing or choose a different tail.
use super::*;
use crate::{quality, route, svg, text, AspectFit, Candidate, LayoutError, Style};
use std::collections::BTreeMap;

fn translation(stop: &Station) -> Option<&str> {
    stop.names.get("en").map(|s| s.trim()).filter(|en| stop.name.chars().any(cjk) && !en.is_empty() && *en != stop.name.trim())
}

// Keep a short CJK interchange upright even with no word separator.
// Prefer a known suffix. Do not break a Latin word or strand one glyph.
pub(super) fn hub_rows(main: &str) -> Option<[&str; 2]> {
    let len = main.chars().count();
    if len < 4 || !main.chars().all(|c| matches!(c, '\u{4e00}'..='\u{9fff}')) {
        return None;
    }
    let (a, b) = main.split_at(main.char_indices().nth(len.div_ceil(2))?.0);
    Some([a, b])
}

pub(crate) fn restyle(net: &Network, graph: &Graph, options: &Options, result: &mut Candidate) -> Result<(), LayoutError> {
    let map = &mut result.map;
    map.ink_scale = None;
    map.style = options.style;
    let size = options.text_size;
    // A two-line name needs the same extra room on both axes. Apply
    // a single similarity to the finished route, with no new bends.
    let bilingual = options.bilingual && net.stations.iter().any(|s| translation(s).is_some());
    if bilingual && map.continuations.is_empty() && map.station_groups.is_empty() {
        let stretch = |p: &mut Point| *p = p.map(|v| v * 1.75);
        map.stations.iter_mut().for_each(|s| stretch(&mut s.at));
        map.tracks.iter_mut().flat_map(|t| &mut t.points).for_each(stretch);
        map.labels.iter_mut().for_each(|l| stretch(&mut l.at));
    }
    let Some(route) = route::from_map(graph, map) else { return Err(crate::Error::NoLayout.into()) };
    let mut scene = Obstacles::new(graph, &route, &[]);
    let modern = map.style == Style::Transit;
    let mut painted = Vec::new();
    if modern {
        for (a, b, radius) in svg::strokes(map, size) {
            painted.push(Stroke { a, b, normal: unit(sub(b, a)).map(normal).unwrap_or(EAST), radius, ends: [None; 2] });
        }
        for stroke in &mut scene.tracks {
            stroke.radius *= text::pitch(size) / (2. * HALF_LINE);
        }
    }
    scene.reserved.extend(map.continuations.iter().filter_map(|s| arrows::boxes(s, size)).flatten());
    let nodes: BTreeMap<_, _> =
        graph.nodes.iter().enumerate().rev().filter_map(|(n, node)| Some((net.stations[node.station?].id.as_str(), n))).collect();
    let mut boxes: Vec<_> = map.labels.iter().map(|l| name_box(l, size)).collect();
    let hubs = interchanges(graph, graph.nodes.len());
    let mut order: Vec<_> = map.labels.iter().enumerate().map(|(i, l)| (i, nodes[l.station.as_str()])).collect();
    for (i, n) in &mut order {
        if let Some(group) = graph.station_groups.iter().find(|g| g.first() == Some(n)) {
            let distance = |v: usize| boxes[*i].distance2(route.at[v]);
            for &v in &group[1..] {
                if distance(v) < distance(*n) {
                    *n = v;
                }
            }
        }
    }
    order.sort_by_cached_key(|&(_, n)| {
        let length = if options.bilingual {
            let stop = &net.stations[graph.nodes[n].station.unwrap()];
            translation(stop).map_or(0, |s| s.chars().count())
        } else {
            0
        };
        Reverse((length, hubs[n], graph.nodes[n].lines.len()))
    });
    let left = scene.markers.iter().map(|(_, p)| p[0]).fold(f64::INFINITY, f64::min);
    let right = scene.markers.iter().map(|(_, p)| p[0]).fold(f64::NEG_INFINITY, f64::max);
    // A neighbour may release the only horizontal slot on its own
    // turn. Give tilted hubs one last try against the finished names.
    let mut retry = Vec::new();
    let mut place_name = |(i, n): (usize, usize), retrying: bool| {
        let old = &mut map.labels[i];
        let stop = &net.stations[graph.nodes[n].station.unwrap()];
        let translation = options.bilingual.then(|| translation(stop)).flatten();
        let factor = if !modern || !options.label_scales.is_empty() {
            old.font_scale.unwrap_or(1.)
        } else if hubs[n] {
            text::HUB
        } else {
            text::STOP
        };
        let at = route.at[n];
        let main = if translation.is_some() { stop.name.trim() } else { name(stop, &options.language).trim() };
        let em = size * factor.max(1.);
        let radius = text_width(main, em).max(translation.map_or(0., |en| text_width(en, em))) + 4. * em + 3.;
        let lanes: Vec<_> = painted
            .iter()
            .filter(|s| {
                (0..2).all(|k| s.a[k].min(s.b[k]) <= at[k] + radius + s.radius && s.a[k].max(s.b[k]) >= at[k] - radius - s.radius)
            })
            .collect();
        let neighbours: Vec<_> = boxes
            .iter()
            .enumerate()
            .filter_map(|(j, &b)| {
                let d = sub(b.center, at);
                (i != j && d[0].abs().max(d[1].abs()) <= radius + b.half[0] + b.half[1]).then_some(b)
            })
            .collect();
        let fits = |c: &Choice| {
            neighbours.iter().chain(&scene.reserved).all(|b| !b.overlaps(c.rect))
                && lanes.iter().all(|s| !Blocked::new(c.rect, s).contains(0., 0.))
        };
        let set = |scale, en: Option<&str>, angles| {
            let em = size * scale;
            let main = if en.is_some() { stop.name.trim() } else { name(stop, &options.language).trim() };
            let layout = en.map_or_else(|| Typeset::new([main, "", ""], em), |b| Typeset::pair(main, b, em));
            let prefer_single = main.chars().count() <= 10 || split_name(main).is_none();
            let rescue = en.is_none() && scale < 1.;
            let pair = if en.is_some() {
                None
            } else {
                wrap_pair(main).or_else(|| (angles == Angles::Horizontal).then(|| hub_rows(main)).flatten())
            };
            let variants = [
                Some(layout),
                pair.map(|[a, b]| Typeset::new([a, b, ""], em)),
                (rescue && angles == Angles::Any).then(|| wrap_three(main)).flatten().map(|rows| Typeset::new(rows, em)),
            ];
            let list = candidates(n, at, em, &scene, rescue, variants, angles);
            // At the outermost columns, leave space to extend a service
            // into the margin. Prefer a name above or below the end.
            let outward = if at[0] == left {
                -1.
            } else if at[0] == right {
                1.
            } else {
                0.
            };
            let long = main.chars().count() > 14;
            let prefer_single = prefer_single && (outward == 0. || !main.chars().any(char::is_whitespace));
            let score = |c: &Choice| {
                let d = sub(c.rect.center, at);
                let shift = dot(d, sub(boxes[i].center, at)) < 0.;
                let overhang = if outward == 0. { 0. } else { (outward * d[0] + c.rect.extent(EAST) - layout.half[0]).max(0.) };
                c.cost
                    + 4. * overhang
                    + 2. * f64::from(c.angle() != old.angle)
                    + 1.2 * f64::from(shift)
                    + 7. * f64::from(prefer_single && c.rows > 1)
                    + 4. * f64::from(en.is_none() && long && c.rows < old.text.len())
            };
            let mut chosen = None;
            // Only the best fitting position is needed. Break ties by the
            // same base cost as the sorted list used in the route search.
            let mut best = (f64::INFINITY, f64::INFINITY);
            for c in list.choices {
                if c.cost > best.0 {
                    continue;
                }
                let value = (score(&c), c.cost);
                if value < best && fits(&c) {
                    chosen = Some(c);
                    best = value;
                }
            }
            let single = || search_side((n, at), &scene, layout, em, if scale > 1. { 20 } else { 40 }, angles, fits);
            if angles == Angles::Horizontal && prefer_single && en.is_none() && chosen.is_some_and(|c| c.rows > 1) {
                // Keep short names intact if a small slide clears a single row.
                chosen = single().filter(|c| c.rect.distance2(at) <= 0.25).or(chosen);
            }
            let choice = chosen.or_else(single).or_else(|| {
                variants[1..]
                    .iter()
                    .flatten()
                    .find_map(|&t| search_side((n, at), &scene, t, em, if rescue { 40 } else { 20 }, angles, fits))
            })?;
            let mut next = choice.label(stop, main, em);
            if let Some(en) = en {
                next.text = vec![main.to_owned(), en.to_owned()];
                next.bilingual = true;
            } else if choice.rows == 2 {
                next.text = pair?.map(str::to_owned).to_vec();
            }
            next.font_scale = (scale != 1.).then_some(scale);
            Some((next, choice.rect))
        };
        // A tilt is a last resort for an interchange. Exhaust both row
        // counts and all permitted sizes before opening the diagonal search.
        let place = |en, angles| {
            set(factor, en, angles)
                .or_else(|| (factor > text::STOP).then(|| set(text::STOP, en, angles)).flatten())
                .or_else(|| (modern && options.label_scales.is_empty()).then(|| set(text::COMPACT, en, angles)).flatten())
        };
        let choose = |en| {
            if modern && hubs[n] {
                if let Some(label) = place(en, Angles::Horizontal) {
                    return Some(label);
                }
            }
            place(en, Angles::Any)
        };
        let replacement = if retrying {
            place(translation, Angles::Horizontal)
        } else {
            choose(translation).or_else(|| translation.and_then(|_| choose(None)))
        };
        if let Some((label, rect)) = replacement {
            boxes[i] = rect;
            *old = label;
        } else if !retrying && options.label_scales.is_empty() && modern {
            // The old name may have been placed in a narrow wedge by
            // the compact solver. Keep its centre and try fine offsets
            // within the space released by a smaller body.
            let scale = text::COMPACT;
            let em = size * scale;
            let layout = Typeset::drawn(old, em);
            let rect = Rect { half: layout.half, ..boxes[i] };
            let mut choice = Choice { rect, anchor: old.anchor, rows: layout.rows, cost: 0. };
            let origin = rect.center;
            let owns = |c: Choice| {
                let gap = layout.gap2(c, at, em);
                scene.markers.iter().all(|&(id, p)| id == n || c.rect.distance2(p) >= gap || layout.gap2(c, p, em) >= gap)
            };
            let mut fallback = None;
            'shift: for j in 0..=16 {
                for [x, y] in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.], [1., 1.], [-1., -1.], [1., -1.], [-1., 1.]] {
                    let p = offset(origin, rect.axis, x * j as f64 * 0.005, y * j as f64 * 0.005);
                    choice.rect.center = p;
                    if !owns(choice) {
                        continue;
                    }
                    if fits(&choice) {
                        fallback = Some(choice);
                        break 'shift;
                    }
                    // The renderer can detour a walk around this row.
                    if fallback.is_none()
                        && neighbours.iter().chain(&scene.reserved).all(|b| !b.overlaps(choice.rect))
                        && scene.tracks.iter().all(|s| !Blocked::new(choice.rect, s).contains(0., 0.))
                    {
                        fallback = Some(choice);
                    }
                }
            }
            if let Some(choice) = fallback {
                boxes[i] = choice.rect;
                old.font_scale = Some(scale);
                old.at = choice.baseline(em);
            }
        }
        modern && hubs[n] && old.angle != 0.
    };
    for item in order {
        if place_name(item, false) {
            retry.push(item);
        }
    }
    for item in retry {
        place_name(item, true);
    }
    // The title follows the first row, independent of the editor locale.
    // Wait until the route and compact sheet have been chosen.
    if modern {
        let language = if bilingual || options.language.is_empty() { "local" } else { &options.language };
        if let Some(title) = net.names.get(language).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            map.name = title.to_owned();
        }
    }
    let target = options.target_aspect_ratio;
    let page = svg::page_details(map, size, target);
    let mut report = quality::measure_geometry(net, graph, map, size);
    if report.hard_violations != 0 {
        return Err(LayoutError::Invalid(Box::new(report)));
    }
    report.label_fill = page.label_fill(target);
    if let Some(ratio) = target {
        map.aspect = Some(AspectFit::new(ratio, svg::fitted_aspect(page.size, ratio)));
        map.paper_omissions = page.omissions(map);
        report.paper = Some(quality::Centre::from_graph(net, graph).measure(map, svg::page_size(page.size, target)));
    }
    result.report = report;
    Ok(())
}
