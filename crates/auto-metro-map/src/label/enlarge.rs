//! Reuse the straight-run planner with a limited number of original-size names.
use super::*;

fn variants(text: &str, size: f64) -> [Option<Typeset>; 3] {
    let pair = wrap_pair(text).or_else(|| transit::hub_rows(text));
    [
        Some(Typeset::new([text, "", ""], size)),
        pair.map(|[a, b]| Typeset::new([a, b, ""], size)),
        wrap_three(text).map(|rows| Typeset::new(rows, size)),
    ]
}

// The first conflicts to open are those the typesetter cannot fix by
// changing sides. Look at one station at a time before assigning neighbours.
pub(crate) fn pinned(net: &Network, graph: &Graph, route: &Routed, options: &Options, hits: &[usize]) -> Vec<bool> {
    let mut scene = Obstacles::new(graph, route, &[]);
    scene.index(graph.nodes.len());
    hits.iter()
        .enumerate()
        .map(|(i, &count)| {
            if count == 0 {
                return false;
            }
            let stop = &net.stations[graph.nodes[i].station.unwrap()];
            let size = options.text_size;
            let layouts = variants(name(stop, &options.language).trim(), size);
            collect_candidates::<true>(i, route.at[i], size, &scene, false, layouts, Angles::Any).choices.is_empty()
        })
        .collect()
}

pub(crate) fn refit_larger(
    net: &Network,
    graph: &Graph,
    route: &Routed,
    options: &Options,
    map: &mut Map,
    (priority, hits): (&[usize], &[usize]),
    (factor, upright): (f64, bool),
) -> bool {
    let mut scene = Obstacles::new(graph, route, &[]);
    scene.index(graph.nodes.len());
    let count = graph.nodes.len();
    let transfer = interchanges(graph, count);
    let mut lists: Vec<_> = (0..count).map(|_| Positions::default()).collect();
    let mut picked = vec![None; count];
    let mut sizes = vec![options.text_size; count];
    let mut budget = priority.len() / 20;
    let bounds = [0, 1].map(|k| {
        let coords = route.at.iter().map(|p| p[k]);
        [coords.clone().fold(f64::INFINITY, f64::min), coords.fold(f64::NEG_INFINITY, f64::max)]
    });
    let stop = |i: usize| &net.stations[graph.nodes[i].station.unwrap()];
    let title = |i| name(stop(i), &options.language).trim();
    let mut breaks = vec![None; count];
    let mut order = priority.to_vec();
    order.sort_by_key(|&i| !transfer[i]);
    // Carry valid positions forward in priority order. If a hub has to
    // move it can use a spot occupied by a lower priority label. Only that
    // label then needs to move. The page edge is also an obstacle.
    let mut changed = vec![false; count];
    for i in order {
        let l = &map.labels[i];
        let size = l.size(options.text_size);
        let layout = Typeset::drawn(l, size);
        let rect = layout.rect(l, size);
        let at = route.at[i];
        let c = Choice { rect, anchor: l.anchor, rows: layout.rows, cost: 0. };
        let gap = layout.gap2(c, at, size);
        let extent =
            [EAST, [0., 1.]].into_iter().map(|axis| dot(sub(rect.center, at), axis).abs() + rect.extent(axis)).fold(0., f64::max);
        let near = scene.nearby(i, at, extent, extent + 2. * gap.sqrt());
        let overflow = |r: Rect| {
            let mut extra = 0.;
            for (k, axis) in [EAST, [0., 1.]].into_iter().enumerate() {
                let [lo, hi] = bounds[k];
                let center = r.center[k];
                extra += (r.extent(axis) - (center - lo).min(hi - center) - 0.5).max(0.);
            }
            extra
        };
        // A translated diagonal may still fit even though the new
        // intervals now have room for the same name horizontally.
        if !(upright && l.angle != 0. && title(i).chars().any(cjk))
            && overflow(rect) < 0.01
            && (l.font_scale.is_none() || l.font_scale == Some(1. / factor) && budget > 0)
            && near.check(i, at, c, gap, Stage::Distance) == Stage::Labels
            && !near.tracks.iter().any(|s| Blocked::new(rect, s).contains(0., 0.))
            && picked.iter().flatten().all(|p: &Choice| !p.rect.overlaps(rect))
        {
            picked[i] = Some(c);
            sizes[i] = size;
            budget -= usize::from(l.font_scale.is_some());
            continue;
        }
        changed[i] = true;
        let text = title(i);
        let short = upright && text.chars().take(4).count() <= 3 && text.chars().all(cjk);
        let old = rect;
        let rank = |c: &Choice| {
            let switched = dot(sub(c.rect.center, at), sub(old.center, at)) < 0.;
            let extra = overflow(c.rect);
            c.cost
                + 6. * f64::from(c.angle() != 0.)
                + 2. * f64::from(switched)
                + if priority.len() < 20 { 8. * f64::from(c.rect.axis != old.axis || switched) } else { 2. * extra }
        };
        for original in [false, true] {
            if original && (budget == 0 || transfer[i] || factor <= 1. || hits[i] == 0) {
                break;
            }
            let size = if original { options.text_size / factor } else { options.text_size };
            let layouts = variants(text, size);
            for rescue in [false, true] {
                let mut list = candidates(
                    i,
                    at,
                    size,
                    &scene,
                    rescue,
                    if rescue { layouts } else { [layouts[0], layouts[1], None] },
                    if short { Angles::Horizontal } else { Angles::Any },
                );
                for c in &mut list.choices {
                    c.cost = rank(c);
                }
                list.choices.sort_by(|a, b| a.cost.total_cmp(&b.cost));
                let reach = text_width(text, size) + 4. * size + 3.;
                let neighbours: Vec<_> = picked.iter().flatten().filter(|p| p.rect.distance2(at) <= reach * reach).collect();
                let fits = |c: &Choice| neighbours.iter().all(|p| !c.rect.overlaps(p.rect));
                let mut choice = list.choices.iter().find(|c| fits(c)).copied();
                if choice.is_none() && rescue {
                    let steps = if (20..=100).contains(&priority.len()) { 20 } else { 40 };
                    choice = layouts
                        .into_iter()
                        .flatten()
                        .find_map(|t| search_side((i, at), &scene, t, size, steps, Angles::Any, fits));
                    if choice.is_none() {
                        choice = layouts
                            .into_iter()
                            .flatten()
                            .find_map(|t| search_side((i, at), &scene, t, size, steps, Angles::Vertical, fits));
                    }
                    if choice.is_none() && text.is_ascii() {
                        let cuts: Vec<_> = text.match_indices([' ', '/', '-']).take(9).map(|(k, _)| k + 1).collect();
                        'rows: for (j, &first) in cuts.iter().enumerate() {
                            for second in std::iter::once(text.len()).chain(cuts[j + 1..].iter().copied()) {
                                let rows = [text[..first].trim(), text[first..second].trim(), text[second..].trim()];
                                if rows[0].is_empty() || rows[1].is_empty() {
                                    continue;
                                }
                                let layout = Typeset::new(rows, size);
                                if let Some(c) = search_side((i, at), &scene, layout, size, 20, Angles::Any, fits) {
                                    choice = Some(c);
                                    list.choices.clear();
                                    breaks[i] = Some(rows);
                                    break 'rows;
                                }
                            }
                        }
                    }
                    if choice.is_none() {
                        choice = move_neighbour(&list.choices, &lists, &mut picked);
                    }
                }
                if let Some(c) = choice {
                    picked[i] = Some(c);
                    sizes[i] = size;
                    budget -= usize::from(original);
                    lists[i] = list;
                    break;
                }
            }
            if picked[i].is_some() {
                break;
            }
        }
        if picked[i].is_none() {
            return false;
        }
    }
    let mut runs = straight_runs(graph, route);
    runs.retain(|r| r.nodes.len() >= 2);
    runs.sort_by_key(|r| Reverse(r.nodes.len()));
    // Reopen the neighbouring positions only on runs broken by a change.
    // A shared stop may anchor a longer run, so keep the usual run order.
    for run in &runs {
        if (priority.len() < 20 || (51..=200).contains(&priority.len())) && !run.nodes.iter().any(|&n| changed[n]) {
            continue;
        }
        for (pos, &[a, b]) in run.nodes.array_windows().enumerate() {
            let (Some(x), Some(y)) = (picked[a], picked[b]) else { continue };
            if side(run.axis, route.at[a], x) == side(run.axis, route.at[b], y) {
                continue;
            }
            for &i in &run.nodes[pos.saturating_sub(1)..(pos + 3).min(run.nodes.len())] {
                if changed[i] || picked[i].is_none() {
                    continue;
                }
                let layouts = variants(title(i), sizes[i]);
                lists[i] = candidates(i, route.at[i], sizes[i], &scene, false, [layouts[0], layouts[1], None], Angles::Any);
                changed[i] = true;
            }
        }
    }
    exchange::improve(graph, route, &lists, &mut picked);
    align_sides(&runs, &route.at, &lists, &mut picked, &transfer, &graph.links);
    for i in 0..map.labels.len() {
        if !changed[i] {
            continue;
        }
        let l = &mut map.labels[i];
        let c = picked[i].unwrap();
        let old = name_box(l, options.text_size);
        if c.rect.center == old.center && c.rect.axis == old.axis && l.size(options.text_size) == sizes[i] {
            continue;
        }
        *l = c.label(stop(i), title(i), sizes[i]);
        if let Some(rows) = breaks[i] {
            l.text = rows.into_iter().filter(|s| !s.is_empty()).map(str::to_owned).collect();
        }
        l.font_scale = (sizes[i] != options.text_size).then_some(1. / factor);
    }
    true
}
