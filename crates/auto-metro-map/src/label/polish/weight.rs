//! Match the pen to the type. Printed diagrams draw a line about half as
//! thick as its station names are tall, so that the routes carry the page
//! and every stop stays visible when the whole sheet is seen at once.
use super::*;

/// Stroke width over type size.
const WEIGHT: f64 = 0.5;
/// Stroke width in cells at a pen scale of one.
const STROKE: f64 = 0.128;
/// Type sizes tried for a name that the heavier tracks would push out.
pub(super) const SMALLER: [f64; 5] = [1., 0.94, 0.88, 0.82, 0.75];

/// Report whether the sheet changed. It has to keep working for the caller.
pub(crate) fn bolden(
    net: &Network,
    graph: &Graph,
    options: &Options,
    best: &mut Candidate,
    works: &dyn Fn(&Candidate) -> bool,
) -> bool {
    let map = &best.map;
    if options.style != Style::Classic
        || options.bilingual
        || options.target_aspect_ratio.is_some()
        // A caller who fixes the type sizes also keeps the usual pen.
        || !options.label_scales.is_empty()
        || map.labels.is_empty()
        || !map.station_groups.is_empty()
        || !map.continuations.is_empty()
        || map.labels.len() != map.stations.len()
        || map.labels.iter().zip(&map.stations).any(|(l, s)| l.station != s.id)
    {
        return false;
    }
    let size = options.text_size;
    let mut ems: Vec<_> = map.labels.iter().map(|l| l.size(size)).collect();
    ems.sort_by(f64::total_cmp);
    let em = ems[ems.len() / 2];
    let full = WEIGHT * em / STROKE;
    let page = |m: &Map| svg::page_details(m, size, None).size;
    let [width, height] = page(map);
    let covered = hidden(map);
    // Other passes work for 13 pixels at a page width of 2600. Keep that.
    let pixels = |em: f64, width: f64| em * svg::DEFAULT_SCALE * 2600. / width;
    // One pen serves the whole sheet, so step down together. A tight centre
    // gives up a little weight, a little type, or some paper for wider
    // intervals. Try them in the order of what the page keeps: type size
    // times the root of the weight.
    let value = |share: f64| share.sqrt();
    let kept = value(best.map.pen_scale() / full);
    let mut steps = Vec::new();
    for share in [1., 0.9, 0.8, 0.7] {
        for smaller in [1., 0.94, 0.88, 0.82] {
            for open in [false, true] {
                let worth = smaller * value(share) * if open { 0.92 } else { 1. };
                if worth > 1.03 * kept {
                    steps.push((worth, share, smaller, open));
                }
            }
        }
    }
    steps.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, share, smaller, open) in steps.into_iter().take(18) {
        let pen = full * share * smaller;
        if pen < best.map.pen_scale() * 1.05 {
            continue;
        }
        let mut heavy = thicken(&best.map, pen, size);
        if open {
            let Some(wider) = crate::space::compact::enlarge::for_pen(graph, &heavy, size) else { continue };
            heavy = wider;
        }
        let scale = em * smaller / size;
        let mut r = heavier(net, graph, options, best, heavy.clone(), scale);
        // A single name without a slot can have its own corner widened.
        for strength in [0.4, 0.8] {
            let Err(names) = &r else { break };
            if names.len() != 1 {
                break;
            }
            let Some(wider) = crate::space::compact::room_for_names(graph, &heavy, names, strength) else { break };
            r = heavier(net, graph, options, best, wider, scale);
        }
        if let Ok((next, report)) = r {
            let [w, h] = page(&next);
            let shrink = (width * height / (w * h)).sqrt();
            let readable = pixels(em * smaller, w) >= 13. || pixels(em, width) < 13.;
            if readable && smaller * shrink * value(share) > 1.03 * kept && hidden(&next) <= covered {
                let next = Candidate { map: next, report, lost: vec![], crowded: vec![] };
                if works(&next) {
                    *best = next;
                    return true;
                }
            }
        }
    }
    false
}

// Names with a mark or another word on the way to their own station.
fn hidden(map: &Map) -> usize {
    let mut drawn = map.clone();
    drawn.style = Style::Schematic;
    let stats = svg::name_stats(&drawn);
    let clear = |name: &serde_json::Value| name["between"].as_array().is_none_or(|v| v.is_empty());
    stats["reach"].as_array().map_or(0, |names| names.iter().filter(|name| !clear(name)).count())
}

// Carry each name outward with the rim of its own marker. Most rows then
// keep their setting and only the tight ones are placed again.
fn thicken(map: &Map, pen: f64, size: f64) -> Map {
    let mut next = map.clone();
    next.ink_scale = Some(pen);
    let grown = MARKER * (pen - map.pen_scale());
    for (label, station) in next.labels.iter_mut().zip(&map.stations) {
        let away = ink(label, size)
            .iter()
            .map(|r| nearest(r, station.at))
            .min_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b)))
            .and_then(unit);
        if let Some(away) = away {
            label.at = offset(label.at, away, grown, 0.);
        }
    }
    next
}

/// Set the same names beside heavier tracks. On failure return the names
/// that no longer fit, or nothing if the tracks themselves are too close.
fn heavier(
    net: &Network,
    graph: &Graph,
    options: &Options,
    best: &Candidate,
    map: Map,
    scale: f64,
) -> Result<(Map, quality::Report), Vec<usize>> {
    let size = options.text_size;
    let n = map.labels.len();
    let mut next = best.clone();
    next.map = map;
    let page_width = svg::page_details(&next.map, size, None).size[0];
    let mut trial = next.map.clone();
    let sheet = Sheet::for_retry(net, graph, &mut trial, options, n >= 200);
    // No name may fall below 13 pixels at a width of 2600.
    let least = 13. * page_width / (2600. * svg::DEFAULT_SCALE * size * scale);
    let sizes: Vec<_> = SMALLER.into_iter().filter(|&f| f == 1. || f >= least).collect();
    // Let a name that loses its slot go first and its neighbours move
    // round it. One crowded interchange must not thin the whole sheet.
    let mut first: Vec<usize> = Vec::new();
    let mut placed = sheet.place(scale, false, &first, &sizes);
    for _ in 0..4 {
        let Err(i) = placed else { break };
        if first.first() == Some(&i) {
            break;
        }
        let at = next.map.stations[i].at;
        let away = |j: &usize| {
            let v = sub(next.map.stations[*j].at, at);
            dot(v, v)
        };
        let mut near: Vec<_> = (0..n).filter(|&j| j != i).collect();
        near.sort_by(|a, b| away(a).total_cmp(&away(b)));
        near.truncate(8);
        first.retain(|j| *j != i && !near.contains(j));
        first.splice(0..0, std::iter::once(i).chain(near));
        placed = sheet.place(scale, false, &first, &sizes);
    }
    drop(sheet);
    next.map.labels = placed.map_err(|i| vec![i])?;
    next.report = quality::measure_geometry(net, graph, &next.map, size);
    rows::measure(&next.map.labels, size, &mut next.report);
    if next.report.hard_violations != 0 {
        return Err(Vec::new());
    }
    level_names::finish(net, graph, &mut next, options, None);
    if next.map.slanted() > best.map.slanted() + n / 100 {
        return Err((0..n).filter(|&i| next.map.labels[i].angle != 0. && best.map.labels[i].angle == 0.).collect());
    }
    let mean = |m: &Map| m.labels.iter().map(|l| l.size(size)).sum::<f64>() / n as f64;
    let Candidate { map: next, mut report, .. } = next;
    if report.hard_violations != 0
        || report.labelled != report.stations
        || report.crowded_name_pairs != 0
        || report.score + 1. < best.report.score
        || mean(&next) < size * scale * 0.985
    {
        return Err(Vec::new());
    }
    let page = svg::page_details(&next, size, None);
    if !next.protected_walks.iter().all(|pair| page.walks.contains(pair)) {
        return Err(Vec::new());
    }
    report.label_fill = page.label_fill(None);
    Ok((next, report))
}

// The shortest way from a point to a box, as a vector.
fn nearest(r: &Rect, at: Point) -> Point {
    let v = sub(r.center, at);
    let along = dot(v, r.axis);
    let across = dot(v, normal(r.axis));
    let short = |d: f64, half: f64| d.signum() * (d.abs() - half).max(0.);
    offset([0., 0.], r.axis, short(along, r.half[0]), short(across, r.half[1]))
}
