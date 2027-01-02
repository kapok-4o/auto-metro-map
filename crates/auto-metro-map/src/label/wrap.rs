//! Finish word breaks after the routing and spacing searches.
use super::*;
use crate::{quality, route, svg, Candidate};
use std::collections::BTreeMap;

fn needs_reflow(label: &Label, text: &str) -> bool {
    if label.bilingual || label.text.len() < 2 {
        return false;
    }
    if text.chars().any(cjk) {
        // An uninterrupted CJK heading stays intact unless the same
        // lexical rule can account for the breaks in the trial box.
        return match label.text.as_slice() {
            [a, b] => pair(text, true) != Some([a.as_str(), b.as_str()]),
            [a, b, c] => stack(text, true) != Some([a.as_str(), b.as_str(), c.as_str()]),
            _ => true,
        };
    }
    text.bytes().any(|b| b.is_ascii_alphabetic()) && !has_multiple_words(label.text.last().unwrap())
}

fn rows(name: &str) -> [Option<[&str; 3]>; 3] {
    [Some([name, "", ""]), pair(name, true).map(|[a, b]| [a, b, ""]), stack(name, true)]
}

fn set_rows(label: &mut Label, rows: &[&str], scale: f64) {
    label.text = rows.iter().filter(|row| !row.is_empty()).map(|row| (*row).to_owned()).collect();
    label.font_scale = (scale != 1.).then_some(scale);
}

pub(crate) fn finalize_wraps(net: &Network, graph: &Graph, options: &Options, candidate: &mut Candidate) {
    let map = &candidate.map;
    let stations: BTreeMap<_, _> = net.stations.iter().map(|s| (s.id.as_str(), s)).collect();
    let bad: Vec<_> = map
        .labels
        .iter()
        .enumerate()
        .filter_map(|(i, label)| {
            let station = stations.get(label.station.as_str())?;
            let text = name(station, &options.language).trim();
            needs_reflow(label, text).then_some((i, text))
        })
        .collect();
    if bad.is_empty() {
        return;
    }
    let Some(routed) = route::from_map(graph, map) else { return };
    let mut scene = Obstacles::new(graph, &routed, &[]);
    for stroke in &mut scene.tracks {
        stroke.radius *= map.pen_scale();
    }
    let size = options.text_size;
    scene.reserved.extend(map.continuations.iter().filter_map(|s| arrows::boxes(s, size)).flatten());
    scene.index(graph.nodes.len());
    let nodes: Vec<_> = graph.nodes.iter().enumerate().filter_map(|(i, node)| node.station.map(|_| i)).collect();
    let safe = quality::name_clearance(map, size);
    let mut boxes: Vec<_> = map.labels.iter().map(|label| name_box(label, size)).collect();
    let mut rewritten = map.labels.clone();
    for (i, text) in bad {
        let old = &map.labels[i];
        let Some(station) = map
            .stations
            .iter()
            .enumerate()
            .filter(|(_, station)| station.id == old.station)
            .min_by(|(_, a), (_, b)| boxes[i].distance2(a.at).total_cmp(&boxes[i].distance2(b.at)))
            .map(|(index, _)| index)
        else {
            continue;
        };
        let n = nodes[station];
        let at = routed.at[n];
        let variants = rows(text);
        let fits = |label: &Label| {
            let rect = name_box(label, size);
            boxes.iter().enumerate().all(|(j, other)| i == j || !rect.overlaps(*other))
                && scene.reserved.iter().all(|&r| !rect.overlaps(r))
                && safe(station, label)
        };
        let original = old.font_scale.unwrap_or(1.);
        let place = |scale, angles| {
            let em = size * scale;
            let typeset = variants.map(|rows| rows.map(|rows| Typeset::new(rows, em)));
            let positions = candidates(n, at, em, &scene, false, typeset, angles);
            let rank = |c: &Choice| {
                let switched = dot(sub(c.rect.center, at), sub(boxes[i].center, at)) < 0.;
                c.cost + 2. * f64::from(switched) + 3. * f64::from(c.angle() != old.angle)
            };
            let mut positions = positions.choices;
            positions.sort_by(|a, b| rank(a).total_cmp(&rank(b)));
            positions.into_iter().find_map(|choice| {
                let mut label = old.clone();
                label.at = choice.baseline(em);
                label.angle = choice.angle();
                label.anchor = choice.anchor;
                set_rows(&mut label, &variants[choice.rows - 1]?, scale);
                fits(&label).then_some(label)
            })
        };
        let same = variants
            .into_iter()
            .flatten()
            .map(|rows| {
                let mut label = old.clone();
                set_rows(&mut label, &rows, original);
                label
            })
            .find(|label| label.angle == 0. && fits(label));
        let next = same.or_else(|| place(original, Angles::Horizontal)).or_else(|| place(original, Angles::Any));
        if let Some(label) = next {
            boxes[i] = name_box(&label, size);
            rewritten[i] = label;
        }
    }
    let original = std::mem::replace(&mut candidate.map.labels, rewritten);
    let mut report = quality::measure_geometry(net, graph, &candidate.map, size);
    if report.hard_violations != 0 || report.labelled != candidate.report.labelled {
        candidate.map.labels = original;
        return;
    }
    let target = options.target_aspect_ratio;
    let page = svg::page_details(&candidate.map, size, target);
    report.label_fill = page.label_fill(target);
    if let Some(ratio) = target {
        let actual = svg::fitted_aspect(page.size, ratio);
        candidate.map.aspect = Some(crate::AspectFit::new(ratio, actual));
        candidate.map.paper_omissions = page.omissions(&candidate.map);
        report.paper = Some(quality::Centre::from_graph(net, graph).measure(&candidate.map, svg::page_size(page.size, target)));
    }
    candidate.report = report;
}

// Size a complete sheet. Keep measured positions when possible, then place
// only the names whose new boxes need a different side or line break.
pub(crate) fn uniform(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate) {
    size_sheet(net, graph, options, best, 1.);
}

pub(crate) fn size_sheet(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate, growth: f64) {
    use crate::space::rows::{clear, Row};
    let map = &best.map;
    let size = options.text_size;
    if map.labels.is_empty()
        || !options.label_scales.is_empty()
        || !graph.station_groups.is_empty()
        || map.labels.len() != map.stations.len()
        || options.bilingual
        || !map.continuations.is_empty()
        || map.labels.iter().zip(&map.stations).any(|(l, s)| l.station != s.id)
    {
        return;
    }
    let old_scale = map.labels[0].font_scale.unwrap_or(1.);
    let names: Vec<_> = map
        .labels
        .iter()
        .enumerate()
        .map(|(i, _)| name(&net.stations[graph.nodes[i].station.unwrap()], &options.language).trim())
        .collect();
    let orphan =
        |i: usize| best.report.hard_violations == 0 && !names[i].chars().any(cjk) && needs_reflow(&map.labels[i], names[i]);
    let repair = best.report.hard_violations > 0 || best.report.crowded_name_pairs > 0 || (0..names.len()).any(orphan);
    let page = svg::page_details(map, size, options.target_aspect_ratio);
    let goal = (page.size[0] * 14.55 / (2600. * size * svg::DEFAULT_SCALE)).min(old_scale * 1.75);
    let goal = if options.target_aspect_ratio.is_some() {
        old_scale
    } else if best.report.label_fill < 0.04 && !map.folded_arms.is_empty() {
        goal.max(old_scale * (0.042 / best.report.label_fill).sqrt().min(1.5))
    } else {
        goal
    };
    // On a compact network, avoid displacing settled rows for a
    // fractional increase when the type already clears the reading floor.
    let readable = old_scale * size * svg::DEFAULT_SCALE * 2600. >= page.size[0] * 13.;
    let goal = if readable && map.folded_arms.is_empty() && map.stations.len() < 200 { goal.min(old_scale * 1.02) } else { goal };
    let goal = goal.max(old_scale * growth);
    if !repair && goal <= old_scale {
        return;
    }
    let Some(routed) = route::from_map(graph, map) else { return };
    let mut scene = Obstacles::new(graph, &routed, &[]);
    for s in &mut scene.tracks {
        s.radius *= map.pen_scale();
    }
    scene.index(graph.nodes.len());
    for gap in &mut scene.gaps {
        *gap = gap.max(MARKER * map.pen_scale());
    }
    let safe = quality::name_clearance(map, size);
    let mut order: Vec<_> = (0..names.len()).collect();
    order.sort_by_key(|&i| Reverse((orphan(i), graph.nodes[i].lines.len(), names[i].chars().count())));
    let mut trials = vec![];
    let goal = if best.report.hard_violations > 0 { old_scale } else { goal };
    if goal > old_scale {
        trials.push(goal);
        if goal > old_scale * 1.33 {
            trials.push(old_scale * 1.33);
        }
        if goal > old_scale * 1.23 {
            trials.push(old_scale * 1.23);
        }
        if goal > old_scale * 1.22 && best.report.label_fill < 0.03 {
            trials.push(old_scale * 1.22);
        }
        if goal > old_scale * 1.16 {
            trials.push((goal + old_scale) * 0.5);
        }
        if goal > old_scale * 1.26 {
            trials.push(old_scale * 1.10);
        }
    }
    let wide = options.style == crate::Style::Classic
        && map.stations.len() >= 200
        && !readable
        && goal > old_scale
        && names.iter().filter(|t| !t.chars().any(cjk)).count() > names.len() / 2;
    if wide {
        trials.extend([1.2, 1.14, 1.07].into_iter().map(|k| old_scale * k).filter(|&k| k < goal));
        trials.sort_by(|a, b| b.total_cmp(a));
    }
    if growth > 1. && !wide {
        trials.extend([1.15, 1.11, 1.06].into_iter().filter(|&k| k < growth).map(|k| old_scale * k));
        trials.sort_by(|a, b| b.total_cmp(a));
        trials.dedup();
    }
    if best.report.hard_violations > 0 {
        trials.push(old_scale);
    } else if repair {
        trials.extend([1., 0.94].map(|k| old_scale * k));
        if wide {
            trials.push(old_scale * 0.90);
        }
        trials.extend([0.86, 0.76, 0.65].map(|k| old_scale * k));
    }
    // Give stations that blocked a larger trial first choice of a
    // baseline. The rest keep their transfer and length ordering.
    let mut priority = Vec::new();
    'scale: for scale in trials {
        if wide && scale >= old_scale && !priority.is_empty() {
            order.sort_by_key(|i| priority.iter().position(|v| v == i).unwrap_or(usize::MAX));
        }
        let em = size * scale;
        let mut labels = map.labels.clone();
        let mut fixed = Vec::<(Rect, Vec<Row>)>::new();
        for &i in &order {
            let old = &map.labels[i];
            let at = routed.at[i];
            let old_box = name_box(old, size);
            let reach = text_width(names[i], em) + 4. * em + 3.;
            let nearby: Vec<_> = fixed.iter().filter(|(r, _)| r.distance2(at) <= reach * reach).collect();
            let fits = |l: &Label| {
                let rect = name_box(l, size);
                let row = Row::of(l, size);
                nearby.iter().all(|(r, b)| !rect.overlaps(*r) && clear(&row, b)) && safe(i, l)
            };
            let mut l = old.clone();
            l.font_scale = (scale != 1.).then_some(scale);
            let larger = name_box(&l, size);
            let shift = sub(old_box.center, larger.center);
            let centered = [l.at[0] + shift[0], l.at[1] + shift[1]];
            let mut kept = false;
            if !orphan(i) {
                for p in [old.at, centered, offset(at, sub(old.at, at), scale / old_scale, 0.)] {
                    l.at = p;
                    if fits(&l) {
                        kept = true;
                        break;
                    }
                }
            }
            if !kept {
                let mut variants = rows(names[i]);
                if variants[1].is_none() && names[i].chars().all(cjk) {
                    variants[1] = transit::hub_rows(names[i]).map(|[a, b]| [a, b, ""]);
                }
                let layouts = variants.map(|v| v.map(|v| Typeset::new(v, em)));
                let make = |c: Choice| {
                    let mut label = old.clone();
                    label.at = c.baseline(em);
                    label.angle = c.angle();
                    label.anchor = c.anchor;
                    set_rows(&mut label, &variants[c.rows - 1].unwrap(), scale);
                    label
                };
                let mut choices = candidates(i, at, em, &scene, false, layouts, Angles::Any).choices;
                let cost = |c: &Choice| {
                    c.cost
                        + 8. * f64::from(c.angle() != 0.)
                        + 2. * f64::from(dot(sub(c.rect.center, at), sub(old_box.center, at)) < 0.)
                };
                choices.sort_by(|a, b| cost(a).total_cmp(&cost(b)));
                let mut found = choices.into_iter().map(make).find(&fits);
                if found.is_none() {
                    for angles in [Angles::Any, Angles::Vertical] {
                        found = layouts.into_iter().flatten().find_map(|layout| {
                            search_side((i, at), &scene, layout, em, 20, angles, |c| fits(&make(*c))).map(make)
                        });
                        if found.is_some() {
                            break;
                        }
                    }
                }
                let Some(next) = found else {
                    if wide && !priority.contains(&i) {
                        priority.insert(0, i);
                    }
                    continue 'scale;
                };
                l = next;
            }
            fixed.push((name_box(&l, size), Row::of(&l, size)));
            labels[i] = l;
        }
        let mut next = map.clone();
        next.labels = labels;
        let mut report = quality::measure_geometry(net, graph, &next, size);
        if report.hard_violations > 0 || report.labelled != best.report.labelled {
            continue;
        }
        crate::space::rows::measure(&next.labels, size, &mut report);
        let target = options.target_aspect_ratio;
        let new_page = svg::page_details(&next, size, target);
        if report.crowded_name_pairs != 0 || !next.protected_walks.iter().all(|w| new_page.walks.contains(w)) {
            continue;
        }
        report.label_fill = new_page.label_fill(target);
        best.map = next;
        best.report = report;
        break;
    }
}
