//! Final typesetting on the fixed railway. Work in ink rectangles so a
//! second row can use the space left by its shorter neighbour.
use super::*;
use crate::{
    quality,
    space::rows::{self, Row},
    svg, Candidate, Style,
};

pub(crate) fn ink(label: &Label, size: f64) -> Vec<Rect> {
    let em = label.size(size);
    let (s, c) = math::sin_cos(label.angle.to_radians());
    let axis = [c, s];
    let align = match label.anchor {
        Anchor::Start => 0.5,
        Anchor::Middle => 0.,
        Anchor::End => -0.5,
    };
    label
        .text
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let fs = label.row_size(i, em);
            let w = crate::text::text_width(t, fs);
            Rect {
                axis,
                center: offset(label.at, axis, w * align, i as f64 * LEADING * em - 0.3 * fs),
                half: [w * 0.5, fs * 0.5],
            }
        })
        .collect()
}

fn gap(a: Rect, b: Rect) -> f64 {
    let v = sub(a.center, b.center);
    [a.axis, normal(a.axis), b.axis, normal(b.axis)]
        .into_iter()
        .map(|u| dot(v, u).abs() - a.extent(u) - b.extent(u))
        .fold(f64::NEG_INFINITY, f64::max)
}

struct Site {
    label: Label,
    boxes: Vec<Rect>,
    printed: Vec<Rect>,
    rows: Vec<Row>,
    cost: f64,
    hits_walk: bool,
}

impl Site {
    fn conflicts(&self, b: &Self, space: f64) -> bool {
        let near = |a: &[Rect], b: &[Rect]| a.iter().any(|&p| b.iter().any(|&q| gap(p, q) < space));
        near(&self.boxes, &b.boxes) || near(&self.printed, &b.printed) || !rows::clear(&self.rows, &b.rows)
    }
}

type SafeName<'a> = Box<dyn Fn(usize, &Label) -> bool + 'a>;
struct Sheet<'a> {
    map: &'a Map,
    words: Vec<&'a str>,
    size: f64,
    u: f64,
    paint: svg::StationInk,
    extent: Point,
    safe: SafeName<'a>,
    // Let a cut through the middle of a Han name replace a slant.
    rough: std::cell::Cell<bool>,
}

impl Sheet<'_> {
    // Require an unambiguous owner both in the editable map and after
    // merging lanes, sliding markers and clearing the marker outline.
    fn owns(&self, i: usize, site: &Site) -> bool {
        let clear = |rows: &[Rect], centers: &dyn Fn(usize) -> Point| {
            let d = rows.iter().map(|r| r.distance2(centers(i))).fold(f64::INFINITY, f64::min).sqrt();
            let limit = math::square(d + 0.03 * self.u);
            (0..self.map.stations.len()).all(|j| i == j || rows.iter().all(|r| r.distance2(centers(j)) > limit))
        };
        clear(&site.boxes, &|j| self.map.stations[j].at) && clear(&site.printed, &|j| self.paint.center(j))
    }

    fn site(&self, i: usize, mut label: Label) -> Site {
        let boxes = ink(&label, self.size);
        let rows = Row::of(&label, self.size);
        let at = label.at;
        self.paint.adjust(i, &mut label);
        let printed = if label.at == at { boxes.clone() } else { ink(&label, self.size) };
        label.at = at;
        let d = |v: &[Rect], p| v.iter().map(|r| r.distance2(p)).fold(f64::INFINITY, f64::min).sqrt() / self.u;
        let dist = d(&printed, self.paint.center(i)).max(d(&boxes, self.map.stations[i].at));
        let hits = !self.paint.walks.is_empty()
            && printed.iter().any(|b| {
                // Reject distant segments before computing their normals.
                let reach = b.half[0] + b.half[1] + 2. * self.u;
                self.paint.walks.iter().any(|&([a, c], r)| {
                    (0..2).all(|k| a[k].min(c[k]) <= b.center[k] + reach && a[k].max(c[k]) >= b.center[k] - reach)
                        && b.intersects_track([a, c], r + 0.12 * self.u)
                })
            });
        // Keep the cost ranges disjoint: ordinary movement, slope,
        // extra row, excessive reach, obstructed walk, forbidden setting.
        let mut cost = if label.angle == 0. { 0. } else { 20. };
        if label.text.len() > 1 {
            cost += 32.;
        }
        if dist > 2.5 {
            cost += 150. + dist;
        }
        if printed.iter().any(|r| r.center[0] - r.extent(EAST) < self.extent[0] || r.center[0] + r.extent(EAST) > self.extent[1])
        {
            cost += 65.;
        }
        if hits {
            cost += 5000.;
        }
        if label.text.len() > 2 || !matches!(label.angle, 0. | -45.) {
            cost += 10000.;
        }
        Site { label, boxes, printed, rows, cost, hits_walk: hits }
    }

    // Try both sides at the same distance before moving further from
    // the stop. Offsets along a side keep a row close to its owner.
    fn choices(&self, i: usize, scale: f64, limit: f64, extra: bool, free: impl Fn(&Site) -> bool) -> Option<Site> {
        let flat = limit == 20.;
        let old = &self.map.labels[i];
        let at = self.map.stations[i].at;
        let origin = sub(name_box(old, self.size).center, at);
        let word = self.words[i];
        let em = self.size * scale;
        let mut winner = None;
        let mut best = if flat && extra { 50. } else { limit };
        // Cut through the middle of a Han name only after a whole row, a
        // slant and every proper break, but before a long row at the edge
        // that widens the page.
        let rough = if han::only(word) && pair(word, true).is_none() { transit::hub_rows(word) } else { None };
        let mut layouts: Vec<_> = std::iter::once([word, ""])
            .chain(pair(word, true))
            .chain(extra.then(|| pair(word, false)).flatten().filter(|&p| Some(p) != pair(word, true)))
            .collect();
        if extra && limit > 4000. {
            for (k, c) in word.char_indices() {
                if c == '/' || c == '-' || c.is_whitespace() {
                    let cut = k + c.len_utf8();
                    let rows = [word[..cut].trim_end(), word[cut..].trim_start()];
                    if rows.iter().all(|t| t.chars().count() >= 2) && !layouts.contains(&rows) {
                        layouts.push(rows);
                    }
                }
            }
        }
        layouts.extend(rough);
        let reach = text_width(word, em) + em * 2. + self.u * 8.;
        let strokes: Vec<_> = self
            .map
            .tracks
            .iter()
            .flat_map(|t| t.points.array_windows().map(move |&e| (e, t.lines.len())))
            .filter(|([a, b], _)| (0..2).all(|k| a[k].min(b[k]) < at[k] + reach && a[k].max(b[k]) > at[k] - reach))
            .collect();
        let near: Vec<_> = self
            .map
            .stations
            .iter()
            .enumerate()
            .filter(|(n, s)| i != *n && sub(s.at, at).iter().all(|d| d.abs() < reach))
            .map(|(_, s)| s.at)
            .collect();
        for (variant, lines) in layouts.into_iter().enumerate() {
            let two = !lines[1].is_empty();
            let extra_cost = if !two || rough != Some(lines) {
                0.
            } else if self.rough.get() {
                10.
            } else {
                20.
            };
            if two && best <= 32. + extra_cost {
                continue;
            }

            let h = em * if two { 0.5 + LEADING / 2. } else { 0.5 };
            let mut l = Label {
                station: old.station.clone(),
                text: lines.into_iter().filter(|s| !s.is_empty()).map(str::to_owned).collect(),
                font_scale: (scale != 1.).then_some(scale),
                ..Label::default()
            };
            let widths = lines.map(|s| crate::text::text_width(s, em) / 2.);
            let w = widths[0].max(widths[1]);
            for angle in [0_f64, -45.] {
                if angle != 0. && (best <= 20. || flat) {
                    continue;
                }
                l.angle = angle;
                let (s, c) = math::sin_cos(angle.to_radians());
                let axis = [c, s];
                let base = if angle == 0. { 0. } else { 20. } + if two { 32. } else { 0. } + extra_cost;
                if base >= best {
                    continue;
                }
                let blocked = widths.map(|half| {
                    let probe = Rect { center: at, axis, half: [half, em / 2.] };
                    strokes
                        .iter()
                        .filter_map(|&([a, b], count)| {
                            let stroke = Stroke {
                                a,
                                b,
                                radius: count as f64 * HALF_LINE * self.map.pen_scale() - PAD + 1e-6,
                                normal: normal(unit(sub(b, a))?),
                                ends: [None; 2],
                            };
                            Some(Blocked::new(probe, &stroke))
                        })
                        .collect::<Vec<_>>()
                });
                let mut offer = |x: f64, y: f64, anchor: Anchor| {
                    let align = match anchor {
                        Anchor::Middle => 0.,
                        Anchor::Start => -1.,
                        Anchor::End => 1.,
                    };
                    let row_dx = |k: usize| align * (w - widths[k]);
                    let lead = h - em / 2.;
                    if blocked[0].iter().any(|b| b.contains(x + row_dx(0), y - lead))
                        || (two && blocked[1].iter().any(|b| b.contains(x + row_dx(1), y + lead)))
                    {
                        return;
                    }
                    let rect = Rect { center: offset(at, axis, x, y), axis, half: [w, h] };
                    let d = rect.distance2(at);
                    let delta = sub(rect.center, at);
                    let bias = f64::from(dot(delta, origin) < 0.) + 0.1 * dot(delta, delta).sqrt();
                    if base + bias >= best || !two && d > 6.25 * self.u * self.u && best < 150. {
                        return;
                    }
                    let clearance = MARKER * self.map.pen_scale();
                    if !two && (d < clearance * clearance || near.iter().any(|&p| rect.distance2(p) < d + 1e-9)) {
                        return;
                    }

                    let dx = match anchor {
                        Anchor::Middle => 0.,
                        Anchor::Start => -w,
                        Anchor::End => w,
                    };
                    l.anchor = anchor;
                    l.at = offset(rect.center, axis, dx, 0.8 * em - h);
                    if two {
                        let rows = [0, 1].map(|k| Rect {
                            center: offset(rect.center, axis, row_dx(k), if k == 0 { -lead } else { lead }),
                            axis,
                            half: [widths[k], em / 2.],
                        });
                        let d = rows.iter().map(|r| r.distance2(at)).fold(f64::INFINITY, f64::min);
                        if d < clearance * clearance || near.iter().any(|&p| rows.iter().any(|r| r.distance2(p) < d + 1e-9)) {
                            return;
                        }
                    }
                    let mut site = self.site(i, l.clone());
                    site.cost += bias;
                    if site.cost < best && site.cost < 10000. && free(&site) && self.owns(i, &site) && (self.safe)(i, &l) {
                        best = site.cost;
                        winner = Some(site);
                    }
                };
                for r in [1.75, 2.43, 1.58, 2.12, 2.49, 2.85, 3.6, 4.8, 6.5] {
                    if !extra && r == 1.58 || r > 2.5 && limit < 150. {
                        break;
                    }
                    let g = r * self.u;
                    for sign in [-1., 1.] {
                        let anchor = if sign > 0. { Anchor::Start } else { Anchor::End };
                        for t in [0., -0.5, 0.5, -1., 1., -0.75, 0.75, -0.25, 0.25] {
                            offer(t * w, sign * (h + g), Anchor::Middle);
                            offer(sign * (w + g), t * h, anchor);
                        }
                        for v in [-1., 1.] {
                            for [a, b] in [[0.71, 0.71], [0.42, 0.91], [0.91, 0.42]] {
                                offer(sign * (w + a * g), v * (h + b * g), anchor);
                            }
                        }
                    }
                }
                if extra && limit > 4000. && variant < 5 {
                    for sx in [-1., 1.] {
                        for sy in [-1., 1.] {
                            let end = if sx > 0. { Anchor::Start } else { Anchor::End };
                            for ix in -10..=25 {
                                for iy in -10..=25 {
                                    let x = w + ix as f64 * self.u * 0.32;
                                    let y = h + iy as f64 * self.u * 0.32;
                                    offer(sx * x, sy * y, end);
                                    if two {
                                        offer(sx * x, sy * y, Anchor::Middle);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        winner
    }

    fn cut_short(&self, i: usize, label: &Label) -> bool {
        let word = self.words[i];
        match label.text.as_slice() {
            [a, b] => han::only(word) && pair(word, true) != Some([a.as_str(), b.as_str()]),
            _ => false,
        }
    }

    fn arrange(&self, scale: f64, grow: bool) -> Option<Vec<Label>> {
        self.layout(scale, grow, &[]).ok()
    }

    fn layout(&self, scale: f64, grow: bool, priority: &[usize]) -> Result<Vec<Label>, usize> {
        self.place(scale, grow, priority, &[])
    }

    fn place(&self, scale: f64, grow: bool, priority: &[usize], smaller_type: &[f64]) -> Result<Vec<Label>, usize> {
        let local = !smaller_type.is_empty();
        // A heavier pen may cost an interchange a little of its type, not
        // as much as an ordinary stop.
        let keep_hubs = !grow;
        let space = self.u * 0.51;
        let mut smaller = 0;
        let n = self.map.labels.len();
        let mut sites: Vec<_> = self
            .map
            .labels
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let mut name = l.clone();
                name.font_scale = (scale != 1.).then_some(scale);
                self.site(i, name)
            })
            .collect();
        let mut order: Vec<_> = (0..n).collect();
        order.sort_by_key(|&i| Reverse((sites[i].cost as u32, self.map.stations[i].lines.len(), self.words[i].len())));
        if !priority.is_empty() {
            order.sort_by_key(|i| priority.iter().position(|v| v == i).unwrap_or(n));
        }
        // Names listed first give way to one another on a settled sheet.
        let mut fixed = vec![!grow; n];
        for &i in priority {
            fixed[i] = false;
        }
        for &i in &order {
            let reach = text_width(self.words[i], self.size * scale) + self.size * scale * 3. + 10. * self.u;
            let near: Vec<_> = sites
                .iter()
                .enumerate()
                .filter(|(j, b)| {
                    *j != i && fixed[*j] && b.boxes.iter().any(|r| r.distance2(self.map.stations[i].at) < reach * reach)
                })
                .map(|(j, _)| j)
                .collect();
            let free = |site: &Site| near.iter().all(|&j| !site.conflicts(&sites[j], space));
            let keep = sites[i].cost < 10000.
                && free(&sites[i])
                && self.owns(i, &sites[i])
                && (!(grow || local) || (self.safe)(i, &sites[i].label));
            // Do not split a clear single line just to shorten its reach.
            let limit = if !keep {
                1e6
            } else if sites[i].label.text.len() == 1 && sites[i].cost < 4000. {
                sites[i].cost.min(32.)
            } else if self.cut_short(i, &sites[i].label) {
                // The trial sheet broke this word anywhere to measure a
                // compact box. A slant or a proper break replaces it.
                sites[i].cost + 20.
            } else {
                sites[i].cost
            };
            if limit == 0. {
                fixed[i] = true;
                continue;
            }
            let mut next = self.choices(i, scale, limit, false, free);
            if next.as_ref().map_or(limit, |s| s.cost) > 100. {
                if let Some(better) = self.choices(i, scale, next.as_ref().map_or(limit, |s| s.cost), true, free) {
                    next = Some(better);
                }
            }
            if next.as_ref().map_or(limit, |v| v.cost) > 4000. && sites[i].label.text.len() <= 2 {
                // At a junction the usable slot may be a narrow wedge across
                // the middle of the name rather than a free corner.
                let mut alt = sites[i].label.clone();
                for degrees in [0., -45.] {
                    let (s, c) = math::sin_cos(f64::to_radians(degrees));
                    alt.angle = degrees;
                    alt.anchor = Anchor::Middle;
                    let w = alt.text.iter().map(|t| crate::text::text_width(t, alt.size(self.size))).fold(0., f64::max) / 2.;
                    let pin = self.map.stations[i].at;
                    // The grid translates a fixed label. Reuse its row
                    // sizes, axes and baseline offsets at every position.
                    let mut rows = ink(&alt, self.size);
                    let em = alt.size(self.size);
                    let offsets: Vec<_> = (0..rows.len()).map(|k| k as f64 * LEADING * em - 0.3 * alt.row_size(k, em)).collect();
                    'grid: for sign in [-1., 1.] {
                        for x in -32..=36 {
                            for y in -36..=36 {
                                alt.at = offset(pin, [c, s], sign * (w + x as f64 * self.u * 0.25), y as f64 * self.u * 0.25);
                                for (r, &dy) in rows.iter_mut().zip(&offsets) {
                                    r.center = offset(alt.at, r.axis, 0., dy);
                                }
                                let d = rows.iter().map(|r| r.distance2(pin)).fold(f64::INFINITY, f64::min);
                                if d < math::square(MARKER * self.map.pen_scale())
                                    || d > 4.
                                    || near.iter().any(|&j| rows.iter().any(|r| r.distance2(self.map.stations[j].at) < d - 1e-8))
                                {
                                    continue;
                                }
                                if !(self.safe)(i, &alt) {
                                    continue;
                                }
                                let site = self.site(i, alt.clone());
                                if site.cost < 4000. && free(&site) && self.owns(i, &site) {
                                    next = Some(site);
                                    break 'grid;
                                }
                            }
                        }
                    }
                    if next.is_some() {
                        break;
                    }
                }
            }
            let mut blocked = false;
            if let Some(next) = next.filter(|s| s.cost < 5000. || limit > 9000.) {
                sites[i] = next;
            } else if limit > 4000. || ((20. ..32.).contains(&limit) && n < 200) {
                // Try moving the obstructing neighbour to the other side.
                let mut blockers = BTreeSet::new();
                let mut moved = false;
                let walk = (4000. ..=9000.).contains(&limit);
                let limit = if walk { 4999. } else { limit };
                for _ in 0..if limit > 4000. { 3 } else { 1 } {
                    let Some(site) = self.choices(i, scale, limit, limit > 4000., |s| {
                        let mut hits = near.iter().filter(|&&j| s.conflicts(&sites[j], space));
                        hits.next().is_none_or(|j| !blockers.contains(j)) && hits.next().is_none()
                    }) else {
                        break;
                    };
                    let Some(j) = near.iter().copied().find(|&j| site.conflicts(&sites[j], space)) else { break };
                    blockers.insert(j);
                    let fits = |s: &Site| {
                        !site.conflicts(s, space)
                            && sites.iter().enumerate().all(|(k, b)| !fixed[k] || k == i || k == j || !s.conflicts(b, space))
                    };
                    if let Some(other) = self
                        .choices(
                            j,
                            scale,
                            if walk {
                                limit
                            } else if limit > 9000. {
                                9000.
                            } else {
                                20.
                            },
                            false,
                            fits,
                        )
                        .or_else(|| (limit > 9000.).then(|| self.choices(j, scale, 9000., true, fits)).flatten())
                    {
                        sites[j] = other;
                        sites[i] = site;
                        moved = true;
                        break;
                    }
                }
                blocked = !keep && !moved;
            }
            if blocked && !local {
                return Err(i);
            }
            // A single conflict with a painted walk used to reject the
            // whole size. Exhaust positions and line breaks for this name
            // before trying smaller type, with a budget of one in forty.
            if local && (blocked || sites[i].hits_walk) {
                let free = |site: &Site| !site.hits_walk && near.iter().all(|&j| !site.conflicts(&sites[j], space));
                let mut placed = None;
                for &fraction in smaller_type {
                    if fraction < 1.
                        && (smaller >= (n / 40).max(1) || keep_hubs && fraction < 0.81 && self.map.stations[i].lines.len() > 1)
                    {
                        break;
                    }
                    if let Some(site) = self.choices(i, scale * fraction, 4001., true, free) {
                        smaller += usize::from(fraction < 1.);
                        placed = Some(site);
                        break;
                    }
                }
                let site = placed.ok_or(i)?;
                sites[i] = site;
            }
            fixed[i] = true;
        }
        // The full row is known now. Give remaining slants one more
        // horizontal trial, in reverse order, before accepting a dense run.
        // Long names on a crowded sheet often save a second row by
        // following a rising baseline. Prefer that to a needless wrap.
        let budget = if n >= 300 && self.words.iter().filter(|s| s.contains(' ')).count() * 2 > n { n * 3 / 20 } else { n / 10 };
        let mut tilted = sites.iter().filter(|s| s.label.angle != 0.).count();
        for &i in order.iter().rev() {
            if tilted <= budget {
                break;
            }
            if sites[i].label.angle == 0. {
                continue;
            }
            let fits = |s: &Site| sites.iter().enumerate().all(|(k, b)| k == i || !s.conflicts(b, space));
            if let Some(site) = self.choices(i, scale, 20., true, fits) {
                sites[i] = site;
                tilted -= 1;
            } else {
                let mut blockers = BTreeSet::new();
                for _ in 0..2 {
                    let Some(site) = self.choices(i, scale, 20., true, |s| {
                        let mut hits = sites.iter().enumerate().filter(|(j, b)| *j != i && s.conflicts(b, space));
                        hits.next().is_some_and(|(j, _)| !blockers.contains(&j)) && hits.next().is_none()
                    }) else {
                        break;
                    };
                    let Some(j) = (0..n).find(|&j| j != i && site.conflicts(&sites[j], space)) else { break };
                    blockers.insert(j);
                    if let Some(other) = self.choices(j, scale, 20., true, |s| {
                        !site.conflicts(s, space)
                            && sites.iter().enumerate().all(|(k, b)| k == i || k == j || !s.conflicts(b, space))
                    }) {
                        tilted -= 1 + usize::from(sites[j].label.angle != 0.);
                        sites[j] = other;
                        sites[i] = site;
                        break;
                    }
                }
            }
        }
        // The spacing probe uses its own priority list and is still
        // allowed to move tracks. Only the final pass needs the painted
        // rims and elbows before retrying at a smaller uniform size.
        let check_walks = local || priority.is_empty() && sites.iter().any(|s| s.hits_walk);
        let labels = sites.into_iter().map(|s| s.label).collect();
        if check_walks {
            let mut trial = self.map.clone();
            trial.labels = labels;
            let theme = svg::Theme { text_size: self.size, ..Default::default() };
            if let Some(w) = svg::trial_walks(&trial, &theme).iter().find(|w| w.names != 0) {
                return Err(w.ends[0]);
            }
            return Ok(trial.labels);
        }
        Ok(labels)
    }
}

// A single boxed-in interchange can dictate the size of a whole sheet.
// Probe without neighbouring labels to distinguish an interval problem
// from a collision that changing sides or exchanging labels can solve.
pub(crate) fn open_slots(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate) {
    let map = &mut best.map;
    let n = map.stations.len();
    if n < 200
        || !options.fold_tails
        || options.target_aspect_ratio.is_some()
        || !options.label_scales.is_empty()
        || options.bilingual
        || !map.continuations.is_empty()
        || !map.station_groups.is_empty()
        || map.labels.len() != n
        || map.labels.iter().zip(&map.stations).any(|(l, s)| l.station != s.id)
    {
        return;
    }
    let size = options.text_size;
    let words: Vec<_> = (0..n).map(|i| name(&net.stations[graph.nodes[i].station.unwrap()], &options.language).trim()).collect();
    let wide = words.iter().filter(|w| w.chars().any(cjk)).count() > n / 2;
    let (lo, hi) = map.stations.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), s| (l.min(s.at[0]), h.max(s.at[0])));
    let extent = [lo - 1.5, hi + 1.5];
    let scale = ((hi - lo) * 1.05 + if n as f64 > 4.5 * (hi - lo) { 8. } else { 4.8 })
        * if wide {
            13.
        } else if n as f64 > 4.5 * (hi - lo) {
            12.48
        } else {
            11.55
        }
        / (2600. * size);
    let scale = if wide && !map.folded_arms.is_empty() { scale.min(map.pen_scale() * 1.21) } else { scale };
    if scale < 1. {
        return;
    }
    let paint = svg::StationInk::new(map, size);
    let sheet = Sheet {
        extent,
        map,
        words: words.clone(),
        size,
        u: 0.128 * map.pen_scale(),
        paint,
        safe: Box::new(quality::name_clearance(map, size)),
        rough: Default::default(),
    };
    let mut crowded = Vec::new();
    for (i, old) in map.labels.iter().enumerate() {
        let mut name = old.clone();
        name.font_scale = Some(scale);
        let site = sheet.site(i, name);
        if site.cost < 10000. && sheet.owns(i, &site) && (sheet.safe)(i, &site.label) {
            continue;
        }
        if sheet.choices(i, scale, 10000., false, |_| true).is_none() && sheet.choices(i, scale, 10000., true, |_| true).is_none()
        {
            crowded.push(i);
        }
    }
    drop(sheet);
    if crowded.is_empty() {
        return;
    }
    let mut priority = crowded.clone();
    let mut secondary = None;
    for strength in
        [0.25, 0.35, 0.45, 0.55, 0.65, 0.69, 0.72, 0.76, 0.8, 0.95, 1.15, 1.4, 1.6, 1.9, 2.2, 0.6, 0.8, 1., 1.2, 1.5, 1.8]
    {
        if strength == 0.6 {
            let Some(j) = secondary else {
                break;
            };
            crowded.push(j);
        }
        let Some(mut next) = crate::space::compact::room_for_names(graph, map, &crowded, strength) else {
            return;
        };
        next.ink_scale = None;
        let paint = svg::StationInk::new(&mut next, size);
        let sheet = Sheet {
            extent,
            map: &next,
            words: words.clone(),
            size,
            u: 0.128 * next.pen_scale(),
            paint,
            safe: Box::new(quality::name_clearance(&next, size)),
            rough: Default::default(),
        };
        let mut trial = sheet.layout(scale, true, &priority);
        for _ in 0..3 {
            let Err(i) = trial else {
                break;
            };
            if priority.first() == Some(&i) {
                break;
            }
            priority.retain(|&j| j != i);
            priority.insert(0, i);
            trial = sheet.layout(scale, true, &priority);
        }
        let labels = match trial {
            Ok(labels) => labels,
            Err(i) => {
                if !crowded.contains(&i) {
                    secondary = Some(i);
                }
                continue;
            }
        };
        drop(sheet);
        next.labels = labels;
        let mut report = quality::measure_geometry(net, graph, &next, size);
        rows::measure(&next.labels, size, &mut report);
        if report.hard_violations != 0
            || report.crowded_name_pairs != 0
            || report.ring_error != best.report.ring_error
            || report.score + 1. < best.report.score
        {
            continue;
        }
        report.label_fill = svg::page_details(&next, size, None).label_fill(None);
        *map = next;
        best.report = report;
        break;
    }
}

pub(crate) fn polish(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate) {
    let map = &mut best.map;
    if options.style != Style::Classic
        || options.bilingual
        || options.target_aspect_ratio.is_some()
        || map.labels.is_empty()
        || !map.station_groups.is_empty()
        || !map.continuations.is_empty()
        || map.labels.len() != map.stations.len()
        || map.labels.iter().zip(&map.stations).any(|(l, s)| l.station != s.id)
    {
        return;
    }
    let size = options.text_size;
    let paint = svg::StationInk::new(map, size);
    let words = map
        .labels
        .iter()
        .enumerate()
        .map(|(i, _)| name(&net.stations[graph.nodes[i].station.unwrap()], &options.language).trim())
        .collect();
    let (lo, hi) = map.stations.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| (lo.min(s.at[0]), hi.max(s.at[0])));
    let extent = if map.stations.len() >= 200 { [lo - 1.5, hi + 1.5] } else { [f64::NEG_INFINITY, f64::INFINITY] };
    let sheet = Sheet {
        extent,
        map,
        words,
        size,
        u: 0.128 * map.pen_scale(),
        paint,
        safe: Box::new(quality::name_clearance(map, size)),
        rough: Default::default(),
    };
    let scale = map.labels[0].font_scale.unwrap_or(1.);
    let goal = if map.stations.len() >= 200 && options.label_scales.is_empty() {
        // Allow for margins and longer names at the ends of dense sheets.
        let overhang = if map.stations.len() as f64 > 4.5 * (hi - lo) { 8. } else { 4.8 };
        ((hi - lo) * 1.05 + overhang) * 12.65 / (2600. * size)
    } else {
        scale
    };
    let goal = if !map.folded_arms.is_empty() && map.stations.len() >= 200 && options.label_scales.is_empty() {
        goal.max(1.20 * map.pen_scale()).max(if scale > 1.4 { scale * 1.06 } else { scale })
    } else {
        goal
    };
    let raised = (goal > scale)
        .then(|| [goal, goal * 0.95, goal * 0.925].into_iter().filter(|&s| s > scale).find_map(|s| sheet.arrange(s, true)))
        .flatten();
    let increased = raised.is_some();
    let Some(mut labels) = raised.or_else(|| sheet.arrange(scale, false)).or_else(|| {
        if !options.label_scales.is_empty() {
            return None;
        }
        [1., 0.95, 0.9, 0.82, 0.75, 0.65, 0.55, 0.45].into_iter().find_map(|k| sheet.arrange(scale * k, true))
    }) else {
        return;
    };
    let tilt = |l: &[Label]| l.iter().filter(|l| l.angle != 0.).count();
    if !increased && tilt(&labels) > labels.len() / 10 && options.label_scales.is_empty() {
        // Too many slants make the whole sheet smaller below. Breaking a
        // few names without a word boundary costs the reader less.
        let current = labels[0].font_scale.unwrap_or(1.);
        sheet.rough.set(true);
        if let Some(trial) = sheet.arrange(current, current != scale).filter(|trial| tilt(trial) < tilt(&labels)) {
            labels = trial;
        }
        sheet.rough.set(false);
    }
    if !increased && tilt(&labels) > labels.len() / 10 && options.label_scales.is_empty() {
        let w = svg::page_details(map, size, None).size[0];
        let floor = (w * 12. / (2600. * size * svg::DEFAULT_SCALE)).max(scale * 0.65).min(scale * 0.95);
        for s in [floor, floor * 0.86, floor * 0.73] {
            if tilt(&labels) <= labels.len() / 10 {
                break;
            }
            if let Some(trial) = sheet.arrange(s, true) {
                if tilt(&trial) < tilt(&labels) {
                    labels = trial;
                }
            }
        }
    }
    let mut retry = None;
    if tilt(&labels) != 0 {
        let mut sites: Vec<_> = labels.iter().enumerate().map(|(i, l)| sheet.site(i, l.clone())).collect();
        sheet.level(&mut sites, &interchanges(graph, map.stations.len()));
        if sites.iter().filter(|s| s.label.angle != 0.).count() < tilt(&labels) {
            retry = Some(sites.into_iter().map(|s| s.label).collect());
        }
    }
    drop(sheet);
    // Check the same original sheet for all three changes. A name at
    // the edge may also displace a badge or change the legend width.
    let width_limit = retry.map(|next| {
        std::mem::swap(&mut map.labels, &mut labels);
        let limit = 1.03 * level_names::schematic_width(map, size);
        let before = std::mem::replace(&mut map.labels, next);
        if level_names::schematic_width(map, size) > limit {
            map.labels = before;
        }
        std::mem::swap(&mut map.labels, &mut labels);
        limit
    });
    let old = std::mem::replace(&mut map.labels, labels);
    let mut report = quality::measure_geometry(net, graph, map, size);
    rows::measure(&map.labels, size, &mut report);
    if report.hard_violations != 0 || report.crowded_name_pairs != 0 {
        map.labels = old;
        return;
    }
    report.label_fill = svg::page_details(map, size, None).label_fill(None);
    best.report = report;
    level_names::finish(net, graph, best, options, width_limit);
}

// Imported geometry has no alternative routing pass. Reuse the full
// typesetter on both the settled track and a trial with longer bend arms.
pub(crate) fn fit_import(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate) -> bool {
    let map = &best.map;
    let n = map.stations.len();
    if n == 0
        || (n < 200 && best.report.short_bends == 0)
        || map.labels.len() != n
        || map.labels.iter().zip(&map.stations).any(|(l, s)| l.station != s.id)
    {
        return false;
    }
    let size = options.text_size;
    let old = map.labels[0].font_scale.unwrap_or(1.);
    let moved = (best.report.short_bends > 0).then(|| crate::space::compact::ease_bends(graph, map)).flatten();
    let mut winner = None;
    let mut value = 0.;
    for mut trial in moved.into_iter().chain(std::iter::once(map.clone())) {
        let [w, h] = svg::page_details(&trial, size, None).size;
        let goal = if n >= 200 {
            // Start at 0.8 percent of the geometric mean of
            // the page dimensions, including the legend.
            (0.008 * (w * h).sqrt() / (size * svg::DEFAULT_SCALE)).clamp(old, old * 1.75)
        } else {
            old
        };
        let sheet = Sheet::for_retry(net, graph, &mut trial, options, n >= 200);
        let mut previous = f64::INFINITY;
        for factor in [1., 0.975, 0.95, 0.88, 0.81, 0.74, 0.67, 0.60, 0.55] {
            let scale = (goal * factor).max(old);
            if scale >= previous {
                break;
            }
            previous = scale;
            let Ok(labels) = sheet.place(scale, true, &[], &[1., 0.94, 0.88, 0.82, 0.75]) else { continue };
            let mut next = sheet.map.clone();
            next.labels = labels;
            let mut report = quality::measure_geometry(net, graph, &next, size);
            rows::measure(&next.labels, size, &mut report);
            if report.hard_violations != 0
                || report.labelled != report.stations
                || report.crowded_name_pairs != 0
                || report.bends != best.report.bends
                || report.short_bends > best.report.short_bends
                || report.score + 1. < best.report.score
            {
                continue;
            }
            let page = svg::page_details(&next, size, None);
            if !map.protected_walks.iter().all(|pair| page.walks.contains(pair)) {
                continue;
            }
            report.label_fill = page.label_fill(None);
            let mean = next.labels.iter().map(|l| l.size(size)).sum::<f64>() / n as f64;
            let reading = mean / (page.size[0] * page.size[1]).sqrt();
            // Charge each short corner one station's share of the
            // reading size. Smaller exceptions contribute their true size.
            let merit = reading / (1. + report.short_bends as f64 / n as f64);
            if merit > value {
                value = merit;
                winner = Some((next, report));
            }
            break;
        }
    }
    let Some((map, report)) = winner else { return false };
    best.map = map;
    best.report = report;
    level_names::finish(net, graph, best, options, None);
    true
}

mod level_names;
mod weight;
pub(crate) use level_names::clarify;
pub(crate) use weight::bolden;
