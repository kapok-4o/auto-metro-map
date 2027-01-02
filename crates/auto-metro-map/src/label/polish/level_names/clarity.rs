//! Re-read the finished sheet. A name may belong to its marker by a
//! hair even after the side and clearance passes have succeeded.
use super::*;

struct Preference {
    axis: Option<Point>,
    important: bool,
    transfer: bool,
    neighbours: Vec<usize>,
}

fn preferences(map: &Map, graph: &Graph) -> Vec<Preference> {
    let mut route =
        Routed { at: map.stations.iter().map(|s| s.at).collect(), paths: map.tracks.iter().map(|t| t.points.clone()).collect() };
    route.at.resize(graph.nodes.len(), [0., 0.]);
    let mut degree = vec![0; graph.nodes.len()];
    for e in &graph.edges {
        for i in e.ends {
            degree[i] += 1;
        }
    }
    let mut prefs: Vec<_> = interchanges(graph, map.stations.len())
        .into_iter()
        .enumerate()
        .map(|(i, transfer)| Preference { transfer, axis: None, neighbours: vec![], important: transfer || degree[i] == 1 })
        .collect();
    let mut runs = straight_runs(graph, &route);
    runs.sort_by_key(|r| r.nodes.len());
    for run in runs.into_iter().filter(|r| r.nodes.len() > 1) {
        for &[a, b] in run.nodes.array_windows() {
            prefs[a].neighbours.push(b);
            prefs[b].neighbours.push(a);
        }
        for i in run.nodes {
            prefs[i].axis = Some(run.axis);
        }
    }
    prefs
}

struct Search<'a> {
    sheet: &'a Sheet<'a>,
    sites: &'a [Site],
    prefs: &'a [Preference],
    audit: &'a Attribution,
    preserve_flips: bool,
}

fn side(axis: Point, at: Point, label: &Label, size: f64) -> bool {
    let em = label.size(size);
    let dx = match label.anchor {
        Anchor::Start => 0.25,
        Anchor::End => -0.25,
        Anchor::Middle => 0.,
    };
    let dy = 0.5 * LEADING * (label.text.len() - 1) as f64 - 0.3;
    let sample = offset(label.at, if label.angle == 0. { EAST } else { UPHILL }, dx * em, dy * em);
    dot(normal(axis), sub(sample, at)) > 0.
}

impl Search<'_> {
    fn place(&self, i: usize, slant: bool, reserved: Option<(usize, &Site)>, blocked: &mut Vec<(usize, Site)>) -> Option<Site> {
        let sheet = self.sheet;
        let current = &self.sites[i];
        let p = sheet.map.stations[i].at;
        let near = sheet.local(i, self.sites);
        let reading = self.audit.measure(i, &current.printed);
        let pref = &self.prefs[i];
        let mut same = 0;
        let mut opposite = 0;
        if let Some(a) = pref.axis {
            for &j in &pref.neighbours {
                if self.prefs[j].transfer {
                    continue;
                }
                if side(a, sheet.map.stations[j].at, &self.sites[j].label, sheet.size) == side(a, p, &current.label, sheet.size) {
                    same += 1;
                } else {
                    opposite += 1;
                }
            }
        }
        let alternating = pref.axis == Some(EAST) && same == 0 && opposite > 0;
        let restore = opposite > same && !alternating;
        // Only an important stop or severe ambiguity can break a
        // settled side. Restoring the common side is always allowed.
        let can_switch = pref.important || restore || reading.ratio() > 0.85;
        let prefer_same = !restore;
        let mut l = current.label.clone();
        let em = l.size(sheet.size);
        let word = sheet.words[i];
        let axis = if slant { UPHILL } else { EAST };
        l.angle = if slant { -45. } else { 0. };
        let mut layouts = vec![vec![word.to_owned()]];
        let splits = breaks(word);
        // Keep a uniform grid of repeated signs on its shared setting.
        if !splits.is_empty() && sheet.words.iter().any(|&other| other != word) {
            layouts.extend(splits.into_iter().take(3).map(|rows| rows.map(str::to_owned).to_vec()));
        }
        let space = 0.5001 * sheet.u;
        let conflict = |a: &Site, b: &Site| a.conflicts(b, space);
        let mut fallback = None;
        let mut close = None;
        for text in layouts {
            l.text = text;
            let w = l.text.iter().map(|t| text_width(t, em)).fold(0., f64::max) * 0.5;
            let h = (1. + LEADING * (l.text.len() - 1) as f64) * 0.5 * em;
            let mut offer = |dx, dy, anchor| {
                l.anchor = anchor;
                l.at = offset(p, axis, dx, dy + 0.8 * em - h);
                let changes = pref.axis.is_some_and(|a| side(a, p, &l, sheet.size) != side(a, p, &current.label, sheet.size));
                if changes && !can_switch || (changes == prefer_same && fallback.is_some()) {
                    return None;
                }
                let trial = sheet.trial(i, &l, true)?;
                if self.preserve_flips
                    && !pref.transfer
                    && pref.axis.is_some_and(|a| {
                        let project = |s: &Site| dot(normal(a), sub(s.boxes[0].center, p));
                        project(&trial) * project(current) < 0. || trial.label.angle != 0. && current.label.angle == 0.
                    })
                {
                    return None;
                }
                if self.audit.measure(i, &trial.printed).ambiguous() || reserved.is_some_and(|(_, other)| conflict(&trial, other))
                {
                    return None;
                }
                let mut hits =
                    near.iter().copied().filter(|&j| reserved.is_none_or(|(k, _)| k != j) && conflict(&trial, &self.sites[j]));
                if let Some(j) = hits.next() {
                    if reserved.is_none() && blocked.len() < 4 && !blocked.iter().any(|(k, _)| *k == j) && hits.next().is_none() {
                        blocked.push((j, trial));
                    }
                    return None;
                }
                if changes == prefer_same {
                    fallback = Some(trial);
                    return None;
                }
                if near.iter().any(|&j| reserved.is_none_or(|(k, _)| k != j) && trial.stacked(&self.sites[j])) {
                    if close.is_none() {
                        close = Some(trial);
                    }
                    return None;
                }
                Some(trial)
            };
            for gap in [1.565, 1.87, 2.24, 2.69, 3.25] {
                let g = gap * sheet.u;
                for sign in [-1., 1.] {
                    let anchor = if sign > 0. { Anchor::Start } else { Anchor::End };
                    if let Some(s) = offer(sign * g, 0., anchor).or_else(|| offer(0., sign * (h + g), Anchor::Middle)) {
                        return Some(s);
                    }
                    // Put the inner corner next to a diagonal, sliding
                    // toward the owner as the other end gets longer.
                    for t in [0., 0.5, -0.25, 0.83, -0.55, 1., -0.78, 0.22] {
                        for v in [-1., 1.] {
                            let x = t * g;
                            let y = g * (1. - t.max(0_f64) * t.max(0_f64)).sqrt();
                            if let Some(s) = offer(sign * x, v * (h + y), anchor) {
                                return Some(s);
                            }
                        }
                    }
                    for t in [0.25, -0.25, 0.5, -0.5, 0.75, -0.75] {
                        if let Some(s) = offer(t * w, sign * (h + g), Anchor::Middle).or_else(|| offer(sign * g, t * h, anchor)) {
                            return Some(s);
                        }
                    }
                }
            }
        }
        close.or(fallback)
    }

    fn repair(&self, i: usize, tilt: bool) -> Option<(Site, Option<(usize, Site)>)> {
        for slant in [false, true] {
            if slant && !tilt {
                break;
            }
            let mut blocked = Vec::new();
            if let Some(site) = self.place(i, slant, None, &mut blocked) {
                return Some((site, None));
            }
            // Never recurse into another exchange. Both names must be
            // clear in their final positions before installing either.
            for (j, trial) in blocked {
                if let Some(other) = self.place(j, false, Some((i, &trial)), &mut Vec::new()) {
                    return Some((trial, Some((j, other))));
                }
            }
        }
        None
    }
}

pub(crate) fn clarify(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options) {
    let map = &best.map;
    if options.style != Style::Classic
        || options.bilingual
        || options.target_aspect_ratio.is_some()
        || !map.continuations.is_empty()
        || !map.station_groups.is_empty()
        || map.labels.len() != map.stations.len()
        || map.labels.iter().zip(&map.stations).any(|(l, s)| l.station != s.id || l.text.is_empty())
    {
        return;
    }
    // Try the whole sheet first. If a new edge pushes the legend
    // out, keep the outer names fixed on the second attempt.
    if !attempt(net, graph, best, options, false) {
        attempt(net, graph, best, options, true);
    }
}

fn attempt(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options, interior: bool) -> bool {
    let map = &mut best.map;
    let size = options.text_size;
    let mut trial = map.clone();
    trial.style = Style::Schematic;
    let original = svg::StationInk::finished(&trial, size);
    let mut sheet = Sheet::for_retry(net, graph, &mut trial, options, false);
    let mut sites = sheet.sites();
    let mut left = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    for r in sites.iter().flat_map(|s| &s.printed) {
        left = left.min(r.center[0] - r.extent(EAST));
        right = right.max(r.center[0] + r.extent(EAST));
    }
    let margin = (right - left) * if interior { -0.025 } else { 0.003 };
    for s in &map.stations {
        left = left.min(s.at[0]);
        right = right.max(s.at[0]);
    }
    sheet.extent = [left - margin, right + margin];
    let audit = Attribution::new(map, (0..sites.len()).map(|i| sheet.paint.center(i)).collect());
    let prefs = preferences(map, graph);
    let before = Attribution::new(map, (0..sites.len()).map(|i| original.center(i)).collect());
    let ambiguous: Vec<_> = map
        .labels
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let mut adjusted = l.clone();
            original.adjust(i, &mut adjusted);
            before.measure(i, &ink(&adjusted, size)).ambiguous()
        })
        .collect();
    // The painter can already centre a horizontal name on its side
    // of the line. Leave such a name alone if even the editable rows
    // have enough room to identify the owner by distance.
    let mut order: Vec<_> = (0..sites.len())
        .filter(|&i| {
            let placement = audit.measure(i, &sites[i].printed);
            placement.ambiguous() && (ambiguous[i] || placement.ratio() > 0.62)
        })
        .collect();
    // On a diagonal, start at the end with room for the first
    // baseline to slide, then use the space it leaves behind.
    order.sort_by(|&i, &j| {
        let key = |i: usize| {
            let y = sheet.map.stations[i].at[1];
            let r = sites[i].boxes[0];
            let axis = prefs[i].axis.unwrap_or(EAST);
            if axis[1] * (r.center[0] - sheet.map.stations[i].at[0]) > 0. {
                y
            } else {
                -y
            }
        };
        prefs[j].important.cmp(&prefs[i].important).then_with(|| key(i).total_cmp(&key(j)))
    });
    let mut retry = Vec::new();
    let mut changed = false;
    // Spend a saved slant only after trying all level exchanges.
    // Existing tilted names can also slide on their original axis.
    let mut freed = 0;
    for pass in 0..2 {
        for &i in &order {
            if !audit.measure(i, &sites[i].printed).ambiguous() {
                continue;
            }
            let search = Search { preserve_flips: interior, sheet: &sheet, sites: &sites, prefs: &prefs, audit: &audit };
            let old = usize::from(sites[i].label.angle != 0.);
            if let Some((new, other)) = search.repair(i, pass == 1 && (old > 0 || freed > 0)) {
                freed += old;
                freed -= usize::from(new.label.angle != 0.);
                sites[i] = new;
                if let Some((j, s)) = other {
                    freed += usize::from(sites[j].label.angle != 0.);
                    sites[j] = s;
                }
                changed = true;
            } else {
                retry.push(i);
            }
        }
        retry.reverse();
        std::mem::swap(&mut order, &mut retry);
        retry.clear();
    }
    if !changed {
        return true;
    }
    drop(sheet);
    trial.labels = sites.into_iter().map(|s| s.label).collect();
    // Even a label whose anchor stayed fixed can be realigned by the
    // painter when a neighbour vacates its old spot. Restore the local
    // settings around that sign, then validate the resulting sheet.
    let printed = svg::StationInk::finished(&trial, size);
    let final_audit = Attribution::new(map, (0..trial.labels.len()).map(|i| printed.center(i)).collect());
    let mut restore = Vec::new();
    for (i, label) in trial.labels.iter().enumerate() {
        if ambiguous[i] {
            continue;
        }
        let mut l = label.clone();
        printed.adjust(i, &mut l);
        let rows = ink(&l, size);
        if !final_audit.measure(i, &rows).ambiguous() {
            continue;
        }
        restore.push(i);
        // A different printed position with the same stored coordinates
        // means an adjacent label changed the room for alignment.
        if label.at == map.labels[i].at && label.angle == map.labels[i].angle && label.text == map.labels[i].text {
            let em = label.size(size);
            for (j, other) in trial.labels.iter().enumerate() {
                let old = &map.labels[j];
                if other.at == old.at && other.angle == old.angle && other.text == old.text {
                    continue;
                }
                if ink(old, size).iter().chain(&ink(other, size)).any(|&a| rows.iter().any(|&b| gap(a, b) < em)) {
                    restore.push(j);
                }
            }
        }
    }
    for i in restore {
        trial.labels[i].clone_from(&map.labels[i]);
    }
    trial.style = map.style;
    let mut report = quality::measure_geometry(net, graph, &trial, size);
    rows::measure(&trial.labels, size, &mut report);
    if report.hard_violations != 0
        || report.crowded_name_pairs != 0
        || report.labelled != report.stations
        || report.score + 1e-8 < best.report.score
        || sides::printed_width(&mut trial, size) * 0.99 > sides::printed_width(map, size)
    {
        return false;
    }
    let page = svg::page_details(&trial, size, None);
    // A name near the edge can push the classic legend outside the
    // folded sheet even when the schematic width stays unchanged.
    if !map.folded_arms.is_empty() && page.size[0] > 1.03 * svg::page_details(map, size, None).size[0] {
        return false;
    }
    if !map.protected_walks.iter().all(|p| page.walks.contains(p)) {
        return false;
    }
    report.label_fill = page.label_fill(None);
    best.map = trial;
    best.report = report;
    true
}

#[test]
fn attribution_only_wraps_at_a_word_boundary() {
    for word in ["兰开斯特门", "威斯敏斯特", "圣约翰伍德", "天安门东", "体育中心南"] {
        assert!(breaks(word).is_empty(), "{word}");
    }
    assert_eq!(breaks("广州白云站"), [["广州", "白云站"]]);
    assert_eq!(breaks("花都汽车城"), [["花都", "汽车城"]]);
}
