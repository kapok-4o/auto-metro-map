//! Add a service without moving an existing station or redrawing an old track.
//!
//! Search with exact clicks before trying nearby blank sites. Plan the whole
//! route before typesetting the new names, so a draft label cannot force
//! a line around a district. Existing text is part of the obstacle map.

use crate::{
    model::{Anchor, Error, Label, Map, MapLine, MapStation, Mode, Options, Point, Track},
    text::LEADING,
};
use std::{collections::BTreeMap, f64::consts::FRAC_1_SQRT_2};

mod layout;
mod names;
use layout::Checkpoint;
mod preview;
mod search;

/// A line to add to a finished map.
#[derive(Clone, Debug)]
pub struct NewLine {
    pub id: String,
    pub name: String,
    pub short: String,
    pub color: String,
    pub stops: Vec<Stop>,
}

/// A stop in a line being added.
#[derive(Clone, Debug)]
pub enum Stop {
    Existing(String),
    New { id: String, name: String },
}

/// The first obstruction on a shortest route through the requested sites.
/// This is a witness, not a proof that every possible route was blocked.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Blockage {
    /// Zero-based index of the first stop of the affected interval.
    pub from: usize,
    pub to: usize,
    /// Station or label id, track index, or a junction constraint.
    pub obstacle: String,
}

/// The original names keep their indices in `map.labels`.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Addition {
    pub map: Map,
    /// Retained for saved clients. Previews leave all original names in place.
    pub moved_labels: Vec<String>,
    /// Retained for saved clients. A transfer no longer changes the type size.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending_label_tiers: Vec<String>,
    /// Highest relaxation used. Each level includes the previous ones.
    /// 0: two bends, 1.35 times the shortest octilinear distance.
    /// 1: up to four bends and 1.8 times the distance. Leave at least
    /// 0.02 cells of white space around the marker. A click on blank
    /// paper can snap to a reachable site within one grid cell.
    /// 2 and 3: leave 0.015 and 0.01 cells near the original clicks.
    /// 4: move drafts by up to a cell, including clicks on obstacles.
    /// 5: minimize conflicts even if an obstacle cannot be avoided.
    pub level: u8,
    pub blockages: Vec<Blockage>,
}

/// Add a service to a finished map.
pub fn add_line(map: &Map, line: &NewLine, options: &Options) -> Result<Map, Error> {
    Ok(add_line_with_report(map, line, options)?.map)
}

/// Preserve the existing artwork and report the tightest successful level.
/// Use [`preview_line`] to identify an interval that cannot be drawn.
pub fn add_line_with_report(map: &Map, line: &NewLine, options: &Options) -> Result<Addition, Error> {
    preview_line(map, line, options).map_err(|e| match e {
        PreviewError::Input(error) => error,
        PreviewError::InvisibleHop { .. } => Error::NoLayout,
    })
}

#[derive(Debug)]
pub enum PreviewError {
    Input(Error),
    /// Zero-based index of the stop before the missing or collapsed track.
    InvisibleHop {
        from: usize,
    },
}

/// The last level can relax clearance, but every hop must still be visible.
pub fn preview_line(map: &Map, line: &NewLine, options: &Options) -> Result<Addition, PreviewError> {
    // Heavy tracks can close the last gap through a busy centre. Nothing
    // on the finished map may move, so draw the whole sheet with a lighter
    // pen before letting the new line run over a name. Ordinary sheets,
    // where the pen and the type share one scale, keep theirs.
    let pen = map.pen_scale();
    let type_scale = map.labels.first().and_then(|l| l.font_scale).unwrap_or(1.);
    if pen > 1.05 * type_scale {
        let light = (0.72 * pen).max(0.85 * type_scale);
        if let Ok((result, true)) = place_line(map, line, options, 0..=3) {
            return Ok(result);
        }
        let lighter = Map { ink_scale: Some(light), ..map.clone() };
        if let Ok((result, true)) = place_line(&lighter, line, options, 0..=5) {
            return Ok(result);
        }
    }
    place_line(map, line, options, 0..=5).map(|(result, _)| result)
}

/// Also report whether the new artwork keeps clear of the old.
fn place_line(
    map: &Map,
    line: &NewLine,
    options: &Options,
    levels: std::ops::RangeInclusive<u8>,
) -> Result<(Addition, bool), PreviewError> {
    if !map.station_groups.is_empty() {
        return Err(PreviewError::Input(Error::SplitStationEdit));
    }
    options.check_label_scales().map_err(PreviewError::Input)?;
    let (mut plan, mut result) = Plan::prepare(map, line, options).map_err(PreviewError::Input)?;
    for level in levels {
        if level == 4 && plan.drafts.is_empty() {
            continue;
        }
        plan.scene.level = level;
        // Reversing helps when the pieces fit individually but the
        // incoming heading or placement order prevents joining them.
        if plan.attempt(&mut result) || (level == 1 && plan.retry && plan.reverse(&mut result, options)) {
            if level == 5 && !plan.drafts.is_empty() && !plan.clear_preview(&result) {
                plan.reverse(&mut result, options);
            }
            plan.check_hops(&result)?;
            plan.finish_names(&mut result);
            if let Some(fit) = result.aspect {
                let page = crate::svg::page_details(&result, options.text_size, Some(fit.target));
                let actual = crate::svg::fitted_aspect(page.size, fit.target);
                result.aspect = Some(crate::AspectFit::new(fit.target, actual));
                result.paper_omissions = page.omissions(&result);
            }
            if result.label_coverage.is_some() || result.labels.len() < result.stations.len() {
                let present = result.labels.iter().filter(|l| l.text.iter().any(|s| !s.trim().is_empty())).count();
                result.label_coverage = (present < result.stations.len())
                    .then_some(crate::model::LabelCoverage { labelled: present, stations: result.stations.len() });
            }
            let clean = level < 5 || plan.clear_preview(&result);
            let addition = Addition {
                map: result,
                moved_labels: Vec::new(),
                pending_label_tiers: Vec::new(),
                level,
                blockages: plan.blockages,
            };
            return Ok((addition, clean));
        }
    }
    Err(PreviewError::Input(Error::NoLayout))
}

// Fixed stops index the itinerary and station table. Drafts index the
// placeholder label and station table, including clicks that may move.
struct Plan<'a> {
    map: &'a Map,
    stops: &'a [Stop],
    fixed: Vec<(usize, usize)>,
    drafts: Vec<(usize, usize)>,
    scene: Scene,
    sections: Vec<Section>,
    offset: usize,
    blockages: Vec<Blockage>,
    retry: bool,
}

impl<'a> Plan<'a> {
    fn prepare(map: &'a Map, line: &'a NewLine, options: &Options) -> Result<(Self, Map), Error> {
        if line.stops.len() < 2 {
            return Err(Error::Empty);
        }
        if map.lines.iter().any(|old| old.id == line.id) {
            return Err(Error::DuplicateId(line.id.clone()));
        }
        let mut indices = BTreeMap::new();
        for (i, s) in map.stations.iter().enumerate() {
            if indices.insert(&s.id, i).is_some() {
                return Err(Error::DuplicateId(s.id.clone()));
            }
        }
        let mut fixed = Vec::new();
        let mut pinned = BTreeMap::new();
        let mut new = std::collections::BTreeSet::new();
        let mut result = map.clone();
        let service = map.lines.len();
        for (i, stop) in line.stops.iter().enumerate() {
            match stop {
                Stop::Existing(id) => {
                    let &index =
                        indices.get(id).ok_or_else(|| Error::UnknownStation { line: line.id.clone(), station: id.clone() })?;
                    if matches!(line.stops[..i].last(), Some(Stop::Existing(prev)) if prev == id) {
                        return Err(Error::NoLayout);
                    }
                    let station = &mut result.stations[index];
                    if station.lines.is_empty() {
                        pinned.insert(id, index);
                    }
                    if !station.lines.contains(&service) {
                        station.lines.push(service);
                    }
                    fixed.push((i, index));
                }
                Stop::New { id, .. } => {
                    if indices.contains_key(id) || !new.insert(id) {
                        return Err(Error::DuplicateId(id.clone()));
                    }
                }
            }
        }
        result.lines.push(MapLine {
            id: line.id.clone(),
            name: line.name.clone(),
            short: if line.short.is_empty() { line.id.clone() } else { line.short.clone() },
            color: line.color.clone(),
            mode: Mode::Metro,
            added: true,
        });
        let terminus = |stop: &'a Stop| match stop {
            Stop::New { id, name } => Some((id.as_str(), name.trim())),
            // An isolated drawing cannot recover the source spelling of a
            // station name that the typesetter wrapped.
            Stop::Existing(id) => map
                .labels
                .iter()
                .find(|label| label.station == *id && (label.bilingual || label.text.len() == 1))
                .and_then(|label| label.text.first().map(|name| (id.as_str(), name.trim()))),
        };
        if let [from, .., to] = line.stops.as_slice() {
            if let (Some((a, first)), Some((b, last))) = (terminus(from), terminus(to)) {
                if a != b && !first.is_empty() && !last.is_empty() {
                    result.legend.termini.insert(line.id.clone(), vec![[first.to_owned(), last.to_owned()]]);
                }
            }
        }
        let drafts = Self::placeholders(map, &pinned, options.text_size);
        let mut scene = Scene::new(map, &indices, options.text_size)?;
        let scale = map.labels.first().map_or_else(|| options.label_scale(), |l| l.font_scale.unwrap_or(1.));
        scene.new_font_scale = (scale != 1.).then_some(scale);
        for &(i, _) in &drafts {
            result.labels[i].font_scale = scene.new_font_scale;
        }
        for &(i, _) in drafts.iter().rev() {
            scene.signs.remove(i);
        }

        let sections = Self::sections(map, &scene, &fixed, line.stops.len() - 1);
        let offset = usize::from(fixed.first().is_some_and(|&(i, _)| i > 0));
        let plan = Self { map, stops: &line.stops, fixed, drafts, scene, sections, offset, blockages: Vec::new(), retry: false };
        Ok((plan, result))
    }

    fn placeholders(map: &Map, pinned: &BTreeMap<&String, usize>, size: f64) -> Vec<(usize, usize)> {
        // The editor pins clicks on a private copy of the map. Only the
        // one-row placeholders it appends to unserved stops are draft text.
        let mut drafts = Vec::new();
        let offset = size.max(0.35);
        for (i, label) in map.labels.iter().enumerate() {
            if let Some(&j) = pinned.get(&label.station) {
                let at = map.stations[j].at;
                if label.angle == 0.
                    && label.anchor == Anchor::Start
                    && label.text.len() == 1
                    && distance(label.at, add(at, [offset, -offset * 0.6])) < EPS
                {
                    drafts.push((i, j));
                }
            }
        }
        drafts
    }

    fn sections(map: &Map, scene: &Scene, fixed: &[(usize, usize)], last: usize) -> Vec<Section> {
        let gap = spacing(map).max(1.1).max(scene.size * 2.);

        let center = scene.center();
        let mut sections = Vec::new();
        let extend = |i: usize, j: usize, a: Point, away: Point, reverse: bool| {
            let span = gap * (j - i) as f64;
            let mut paths = scene.extensions(a, away, span, reverse);
            if paths.is_empty() {
                let mut best = DIR[0];
                for u in DIR {
                    if dot(away, u) > dot(away, best) {
                        best = u;
                    }
                }
                let b = add(a, scale(best, span));
                paths.push(Course::new(if reverse { vec![b, a] } else { vec![a, b] }));
            }
            Section { start: i, end: j, paths }
        };
        if let Some(&(first, head)) = fixed.first() {
            let a = scene.markers[head];
            if first > 0 {
                let away = fixed.get(1).map_or(center, |&(_, j)| scene.markers[j]);
                sections.push(extend(0, first, a, sub(a, away), true));
            }
            for &[(i, _), (j, _)] in fixed.array_windows() {
                sections.push(Section { start: i, end: j, paths: Vec::new() });
            }
            if let Some(&(i, tail)) = fixed.last().filter(|(i, _)| *i < last) {
                let b = scene.markers[tail];
                let away = fixed.iter().rev().nth(1).map_or(center, |&(_, j)| scene.markers[j]);
                let mut direction = sub(b, away);
                if fixed.len() == 1 && first > 0 {
                    direction = if length(direction) < EPS { [-1., 0.] } else { scale(direction, -1.) };
                }
                sections.push(extend(i, last, b, direction, false));
            }
        } else {
            let bottom = scene
                .markers
                .iter()
                .map(|p| p[1])
                .chain(scene.tracks.iter().map(|t| t.area.max[1]))
                .chain(scene.signs.iter().map(|l| l.area.max[1]))
                .reduce(f64::max)
                .unwrap_or(-2. * gap);
            let a = [center[0] - gap * last as f64 / 2., bottom + 2. * gap];
            sections.push(Section { start: 0, end: last, paths: vec![Course::new(vec![a, add(a, [gap * last as f64, 0.])])] });
        }

        sections
    }

    // A forward search can run out of exits at a busy stop. Approaching
    // the same clicks from the other end exposes different free lanes.
    // Keep the edit in original order and enforce its departure constraint.
    fn reverse(&mut self, result: &mut Map, options: &Options) -> bool {
        let level = self.scene.level;
        if self.drafts.is_empty() || self.fixed.len() != self.stops.len() {
            return false;
        }
        let Some(line) = result.lines.last() else {
            return false;
        };
        let request = NewLine {
            id: line.id.clone(),
            name: line.name.clone(),
            short: line.short.clone(),
            color: line.color.clone(),
            stops: self.stops.iter().rev().cloned().collect(),
        };
        let Ok((mut back, mut trial)) = Plan::prepare(self.map, &request, options) else {
            return false;
        };
        back.scene.level = level;

        if !back.attempt(&mut trial) {
            return false;
        }
        let added = &mut trial.tracks[self.map.tracks.len()..];
        added.reverse();
        for track in added.iter_mut() {
            track.points.reverse();
            let p = &track.points;
            if level < 5 && dot(sub(p[1], p[0]), sub(p[p.len() - 1], p[0])) <= EPS {
                return false;
            }
        }
        if level == 5 && !back.clear_preview(&trial) {
            return false;
        }
        self.scene.markers = back.scene.markers;
        result.labels = trial.labels;
        result.stations = trial.stations;
        result.tracks = trial.tracks;
        true
    }

    fn clear_preview(&self, map: &Map) -> bool {
        let mut paper = self.scene.clone();
        for track in &map.tracks[self.map.tracks.len()..] {
            if !self.scene.accepts(&track.points) {
                return false;
            }
            paper.tracks.extend(track.points.array_windows().map(|&[a, b]| Stroke::new(a, b, paper.ink)));
        }
        for &(i, j) in &self.drafts {
            let label = &map.labels[i];
            if label.text[0].trim().is_empty() {
                continue;
            }
            let sign = Sign::new(paper.markers[j], label, paper.size);
            if paper.tracks.iter().any(|&t| sign.hits(t))
                || paper.signs.iter().any(|&s| sign.overlaps(s))
                || paper.markers.iter().any(|&m| m != sign.owner && sign.hides(m, paper.marker))
            {
                return false;
            }
            paper.signs.push(sign);
        }
        true
    }
    fn attempt(&mut self, result: &mut Map) -> bool {
        let level = self.scene.level;
        if level == 4 {
            self.shift_terminals();
        }
        let (mut ready, can_snap) = self.routes();
        // A single click affects only its incoming and outgoing hops.
        // When several separated gaps survive, go on to the coordinated
        // shift instead of probing each end of the line independently.
        let can_snap = can_snap
            && self
                .sections
                .iter()
                .position(|s| s.paths.is_empty())
                .is_none_or(|i| self.sections.iter().skip(i + 2).all(|s| !s.paths.is_empty()));
        let mut original = None;
        if can_snap && (!ready || self.retry || self.sections.windows(2).any(|p| !p[0].joins(&p[1]))) {
            original = Some(self.sections.clone());
            self.snap();
            ready = self.sections.iter().all(|s| !s.paths.is_empty());
        }
        let positions: Vec<_> = self.drafts.iter().map(|&(i, j)| (i, self.scene.markers[j])).collect();
        let mut joined = ready && self.try_connect(result, &positions);
        if !joined && level == 5 && self.drafts.is_empty() {
            self.short_exits();
            joined = self.try_connect(result, &positions);
        }
        let joined = joined || (can_snap && (self.retry_snap(result) || self.retry_pair(result)));
        if !joined && level < 5 {
            if ready {
                self.retry = true;
                if level <= 2 {
                    self.blockages = vec![self.diagnose(&positions)];
                }
            }
            // A failed snap must not shift the search for the next level.
            if let Some(sections) = original {
                self.sections = sections;
                for &(_, j) in &self.drafts {
                    self.scene.markers[j] = self.map.stations[j].at;
                }
            }
            return false;
        }
        for &(_, j) in &self.drafts {
            result.stations[j].at = self.scene.markers[j];
        }
        if !joined {
            self.preview(result, &positions);
        }
        if level == 5
            && self.fixed.len() == self.stops.len()
            && !self.drafts.is_empty()
            && !self.scene.repair(self.map, result, &self.fixed, &self.drafts, false)
        {
            self.scene.repair(self.map, result, &self.fixed, &self.drafts, true);
        }
        true
    }

    fn try_connect(&mut self, result: &mut Map, positions: &[(usize, Point)]) -> bool {
        let checkpoint = Checkpoint::new(&self.scene, result);
        let joined = self.scene.connect(result, self.stops, &mut self.sections.clone(), positions).is_some();
        // Only the artwork persists. Diagnostics and repairs need the
        // original obstacles even when the search succeeded.
        checkpoint.restore_scene(&mut self.scene);
        if !joined {
            checkpoint.restore_map(result);
        }
        joined
    }

    fn shift_terminals(&mut self) {
        let Self { scene, fixed, drafts, sections, offset, map, stops, .. } = self;
        let offset = *offset;
        let last = stops.len() - 1;
        scene.shift(fixed, drafts, &mut sections[offset..], map);
        // A moved terminal also changes the origin of its extension.
        if offset == 1 {
            let p = scene.markers[fixed[0].1];
            sections[0].translate(p, true);
        }
        if let Some(&(i, j)) = fixed.last().filter(|(i, _)| *i < last) {
            if let Some(tail) = sections.last_mut().filter(|s| s.start == i) {
                tail.translate(scene.markers[j], false);
            }
        }
    }

    fn routes(&mut self) -> (bool, bool) {
        let Self { scene, fixed, drafts, sections, offset, map, blockages, retry, stops, .. } = self;
        let mut ready = true;
        let level = scene.level;
        let prior = blockages.len();
        for &(_, j) in drafts.iter() {
            let at = scene.markers[j];
            if !scene.site_free(j, at) {
                ready = false;
                if level <= 2 {
                    let stop = fixed.iter().find(|&&(_, k)| k == j).map_or(0, |&(i, _)| i);
                    blockages.push(Blockage { from: stop, to: stop, obstacle: scene.witness(map, at, at) });
                }
            }
        }
        // Never treat a click on top of existing ink as a small adjustment.
        let can_snap = level == 1 && ready && !drafts.is_empty() && fixed.len() == stops.len();
        for (section, &[(i, x), (j, y)]) in sections[*offset..].iter_mut().zip(fixed.array_windows()) {
            let (a, b) = (scene.markers[x], scene.markers[y]);
            if section.paths.is_empty() || (*retry && (level == 1 || level == 5 || (level == 2 && drafts.is_empty()))) {
                let more = scene.routes(a, b, j - i);
                section.paths.extend(more);
                if section.paths.len() > 48 {
                    section.paths.sort_by(|a, b| a.score.total_cmp(&b.score));
                    section.paths.dedup_by(|a, b| a.path == b.path);
                    section.paths.truncate(48);
                }
            }
            if section.paths.is_empty() {
                ready = false;
                if level <= 2 {
                    blockages.push(Blockage { from: i, to: j, obstacle: scene.witness(map, a, b) });
                }
            }
        }
        if level <= 2 && blockages.len() > prior {
            blockages.drain(..prior);
        }

        (ready, can_snap)
    }

    fn snap(&mut self) {
        let Self { scene, fixed, drafts, sections, map, .. } = self;
        scene.shift(fixed, drafts, sections, map);
        for (section, &[(_, x), (_, y)]) in sections.iter_mut().zip(fixed.array_windows()) {
            if section.paths.is_empty() && (scene.markers[x] != map.stations[x].at || scene.markers[y] != map.stations[y].at) {
                section.paths = scene.routes(scene.markers[x], scene.markers[y], 1);
            }
        }
        scene.slide(fixed, drafts, sections, map);
    }

    // Exhaust the single-click alternatives before searching pairs.
    fn retry_pair(&mut self, result: &mut Map) -> bool {
        if self.sections.iter().any(|s| s.paths.is_empty()) {
            self.scene.bridge(&self.fixed, &self.drafts, &mut self.sections, self.map);
            if self.sections.iter().all(|s| !s.paths.is_empty()) {
                let positions: Vec<_> = self.drafts.iter().map(|&(i, j)| (i, self.scene.markers[j])).collect();
                if self.try_connect(result, &positions) {
                    return true;
                }
            }
        }
        self.retry_adjacent(result)
    }

    // Reconnect from the two outside stops. Deriving the click sites from
    // reachable approaches avoids trying an entire disk of dead ends.
    fn retry_adjacent(&mut self, result: &mut Map) -> bool {
        let Some(k) = self
            .sections
            .iter()
            .position(|s| s.paths.is_empty())
            .or_else(|| self.sections.windows(2).position(|s| !s[0].joins(&s[1])))
            .or_else(|| self.sections.iter().enumerate().min_by_key(|(_, s)| s.paths.len()).map(|(i, _)| i))
        else {
            return false;
        };
        let lo = k.saturating_sub(1);
        let hi = (k + 2).min(self.sections.len());
        if self.sections.iter().enumerate().any(|(i, s)| !(lo..hi).contains(&i) && s.paths.is_empty()) {
            return false;
        }
        let [x, y] = [self.fixed[k].1, self.fixed[k + 1].1];
        let [p, q] = [x, y].map(|i| self.map.stations[i].at);
        let [a, b] = [x, y].map(|i| self.scene.markers[i]);
        let mut local = self.scene.nearby(Area::new(p, q, 4. + distance(p, q)));
        local.markers.retain(|&m| m != a && m != b);
        let sites = |i: Option<usize>, j, origin, at, reverse: bool| {
            let mut choices = vec![(at, Vec::new())];
            if !self.drafts.iter().any(|&(_, n)| j == n) || self.fixed.iter().filter(|&&(_, n)| n == j).count() != 1 {
                return choices;
            }
            if let Some(h) = i {
                let from = self.scene.markers[self.fixed[if reverse { h + 1 } else { h }].1];
                let mut ways = local.approaches(from, origin, reverse);
                ways.sort_by(|a, b| a.score.total_cmp(&b.score));
                for way in ways {
                    let point = if reverse { way.path[0] } else { *way.path.last().unwrap() };
                    if choices.iter().all(|&(p, _)| distance(p, point) > 0.08) {
                        choices.push((point, vec![way]));
                    }
                }
            } else {
                for r in [0.5, 0.96] {
                    for u in DIR {
                        let point = add(origin, scale(u, r));
                        if local.site_free(usize::MAX, point) {
                            choices.push((point, vec![]));
                        }
                    }
                }
            }
            choices
        };
        let heads = sites(k.checked_sub(1), x, p, a, false);
        let tails = sites((k + 1 < hi).then_some(k + 1), y, q, b, true);
        let mut pairs = Vec::new();
        for (l, (u, _)) in heads.iter().enumerate() {
            for (r, (v, _)) in tails.iter().enumerate() {
                if l + r > 0 && distance(*u, *v) > 0.46_f64.max(2. * local.marker + EPS) {
                    let cost = distance(p, *u) + distance(q, *v) + if local.quick(*u, *v) { 0. } else { 2. };
                    pairs.push((cost, l, r));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let saved = self.sections[lo..hi].to_vec();
        for (_, l, r) in pairs.into_iter().take(20) {
            let (u, head) = &heads[l];
            let (v, tail) = &tails[r];
            let paths = local.enumerate(*u, *v, 1, RELAXED, false);
            if paths.is_empty() {
                continue;
            }
            self.sections[lo..hi].clone_from_slice(&saved);
            self.sections[k].paths = paths;
            if !head.is_empty() {
                self.sections[lo].paths.clone_from(head);
            }
            if !tail.is_empty() {
                self.sections[hi - 1].paths.clone_from(tail);
            }
            self.scene.markers[x] = *u;
            self.scene.markers[y] = *v;
            let positions: Vec<_> = self.drafts.iter().map(|&(i, j)| (i, self.scene.markers[j])).collect();
            if self.try_connect(result, &positions) {
                return true;
            }
        }
        self.scene.markers[x] = a;
        self.scene.markers[y] = b;
        self.sections[lo..hi].clone_from_slice(&saved);
        false
    }

    // A locally cheap snap can leave the next stop without a way out.
    // Reconnect just the incident hops at alternative blank sites. Keep
    // the original level-one length, bend and clearance limits throughout.
    fn retry_snap(&mut self, result: &mut Map) -> bool {
        let mut budget = 24;
        let mut trials = 6;
        for k in 0..self.fixed.len() {
            let j = self.fixed[k].1;
            if !self.drafts.iter().any(|&(_, i)| i == j) || self.fixed.iter().filter(|&&(_, i)| i == j).count() != 1 {
                continue;
            }
            let lo = k.saturating_sub(1);
            let hi = (k + 1).min(self.sections.len());
            if self.sections.iter().enumerate().any(|(i, s)| !(lo..hi).contains(&i) && s.paths.is_empty()) {
                continue;
            }
            let center = self.map.stations[j].at;
            let previous = self.scene.markers[j];
            let original = self.sections[lo..hi].to_vec();
            let span = [lo, hi].into_iter().map(|i| distance(center, self.scene.markers[self.fixed[i].1])).fold(0., f64::max);
            let mut local = self.scene.nearby(Area::new(center, center, 3. + span));
            local.markers.retain(|&p| p != previous);
            for radius in [0.5, 0.95, 0.25, 0.75, 0.625, 0.875] {
                for dir in DIR {
                    let at = add(center, scale(dir, radius));
                    if budget == 0 || !local.site_free(usize::MAX, at) {
                        continue;
                    }
                    budget -= 1;
                    self.scene.markers[j] = at;
                    // Test both incident hops cheaply before exploring
                    // extra bends. A single move should leave at least
                    // one ordinary approach to the click.
                    for h in lo..hi {
                        let a = self.scene.markers[self.fixed[h].1];
                        let b = self.scene.markers[self.fixed[h + 1].1];
                        self.sections[h].paths = local.enumerate(a, b, 1, RELAXED, false);
                    }
                    if hi - lo == 2 && self.sections[lo..hi].iter().all(|s| s.paths.is_empty()) {
                        continue;
                    }
                    for h in lo..hi {
                        let paths = &mut self.sections[h].paths;
                        if paths.is_empty() {
                            let a = self.scene.markers[self.fixed[h].1];
                            let b = self.scene.markers[self.fixed[h + 1].1];
                            local.extra_bends(a, b, paths, false);
                        }
                    }
                    if self.sections[lo..hi].iter().all(|s| !s.paths.is_empty())
                        && self.sections.windows(2).all(|p| p[0].joins(&p[1]))
                    {
                        let positions: Vec<_> = self.drafts.iter().map(|&(i, n)| (i, self.scene.markers[n])).collect();
                        if trials == 0 {
                            budget = 0;
                            break;
                        }
                        trials -= 1;
                        if self.try_connect(result, &positions) {
                            return true;
                        }
                    }
                }
            }
            self.sections[lo..hi].clone_from_slice(&original);
            self.scene.markers[j] = previous;
            if budget == 0 {
                break;
            }
        }
        false
    }

    // An interchange needs distinct exits. Try short steps where a full
    // grid step would leave too few directions.
    fn short_exits(&mut self) {
        let Self { scene, fixed, sections, offset, stops, .. } = self;
        let offset = *offset;
        let last = stops.len() - 1;
        for k in 1..fixed.len().saturating_sub(1) {
            let [(i, x), (middle, y), (j, z)] = [fixed[k - 1], fixed[k], fixed[k + 1]];
            let (a, b, c) = (scene.markers[x], scene.markers[y], scene.markers[z]);
            let local = scene.nearby(Area::new(b, b, 1.5));
            let ports = DIR.iter().filter(|&&u| local.clear(Stroke::new(b, add(b, scale(u, 0.27)), local.ink), b, b)).count();
            // Even three free rays can all lie on the same side of a
            // fixed name. Check the incoming and outgoing pair together.
            if ports > 2 && sections[offset + k - 1].joins(&sections[offset + k]) {
                continue;
            }
            let mut back = scene.short_exits(b, a, middle - i);
            for path in &mut back {
                path.path.reverse()
            }
            sections[offset + k - 1].paths.extend(back);
            sections[offset + k].paths.extend(scene.short_exits(b, c, j - middle));
        }
        // The first and last station can have a narrow exit too.
        for (section, &[(i, x), (j, y)]) in sections[offset..].iter_mut().zip(fixed.array_windows()) {
            let (a, b) = (scene.markers[x], scene.markers[y]);
            if i == 0 {
                section.paths.extend(scene.short_exits(a, b, j - i));
            }
            if j == last {
                let mut back = scene.short_exits(b, a, j - i);
                for c in &mut back {
                    c.path.reverse();
                }
                section.paths.extend(back);
            }
        }
    }

    fn preview(&mut self, result: &mut Map, positions: &[(usize, Point)]) {
        if self.drafts.is_empty() {
            let Self { scene, fixed, sections, offset, .. } = self;
            for (section, &[(i, x), (j, y)]) in sections[*offset..].iter_mut().zip(fixed.array_windows()) {
                let mut other = Vec::new();
                scene.search(scene.markers[y], scene.markers[x], j - i, &mut other, None);
                for mut c in other {
                    c.path.reverse();
                    section.paths.push(c);
                }
            }

            if self.try_connect(result, positions) {
                return;
            }
        }
        self.scene.clone().finish_preview(result, self.stops, &self.sections, positions);
    }

    fn diagnose(&self, positions: &[(usize, Point)]) -> Blockage {
        let Self { scene, sections, fixed, map, stops, .. } = self;
        let last = stops.len() - 1;
        let bend = sections.windows(2).find(|pair| !pair[0].joins(&pair[1]));
        if let Some(pair) = bend {
            let at = pair[0].end;
            Blockage { from: at, to: at, obstacle: "no compatible arrival and departure".into() }
        } else if let Some(&(idx, at)) = positions.iter().find(|&&(idx, p)| {
            !map.labels[idx].text[0].trim().is_empty() && scene.place(p, &mut map.labels[idx].clone()).is_none()
        }) {
            let at = fixed.iter().find(|&&(_, i)| scene.markers[i] == at).map_or(0, |&(i, _)| i);
            Blockage { from: at, to: at, obstacle: format!("no label space for {}", map.labels[idx].station) }
        } else {
            Blockage { from: 0, to: last, obstacle: "courses conflict at a junction or a new name".into() }
        }
    }

    fn check_hops(&mut self, result: &Map) -> Result<(), PreviewError> {
        let Self { map, scene, blockages, .. } = self;
        // Name a specific obstacle for each over-budget hop, even if a
        // later retry resolved a different obstruction on the same line.
        let added = &result.tracks[map.tracks.len()..];
        if added.len() != self.stops.len() - 1 {
            return Err(PreviewError::InvisibleHop { from: added.len().min(self.stops.len() - 2) });
        }
        for (i, t) in added.iter().enumerate() {
            let mut len = 0.;
            for &[p, q] in t.points.array_windows() {
                let d = distance(p, q);
                if !d.is_finite() || d <= EPS {
                    return Err(PreviewError::InvisibleHop { from: i });
                }
                len += d;
            }
            if !crate::svg::visible_hop(&t.points) {
                return Err(PreviewError::InvisibleHop { from: i });
            }
            let (a, b) = (t.points[0], t.points[t.points.len() - 1]);
            if len > LIMIT * octile(sub(b, a)) + EPS && !blockages.iter().any(|v| v.from == i && v.to == i + 1) {
                blockages.push(Blockage { from: i, to: i + 1, obstacle: scene.witness(map, a, b) });
            }
        }
        Ok(())
    }
}

const EPS: f64 = 1e-7;
const MARKER: f64 = 0.2;
// Leave daylight beside the circle in addition to the line's ink.
const CLEARANCE: f64 = 0.5 + EPS;
const LIMIT: f64 = 1.35;
const RELAXED: f64 = 1.8;
const INK: f64 = 0.08;
const DIAG: f64 = FRAC_1_SQRT_2;
const DIR: [Point; 8] = [[1., 0.], [DIAG, DIAG], [0., 1.], [-DIAG, DIAG], [-1., 0.], [-DIAG, -DIAG], [0., -1.], [DIAG, -DIAG]];

fn add([x, y]: Point, [u, v]: Point) -> Point {
    [x + u, y + v]
}
fn sub([x, y]: Point, [u, v]: Point) -> Point {
    [x - u, y - v]
}
fn scale([x, y]: Point, k: f64) -> Point {
    [x * k, y * k]
}
fn dot([x, y]: Point, [u, v]: Point) -> f64 {
    x * u + y * v
}
fn normal([x, y]: Point) -> Point {
    [-y, x]
}
fn det(u: Point, v: Point) -> f64 {
    dot(normal(u), v)
}
fn length(v: Point) -> f64 {
    dot(v, v).sqrt()
}
fn distance(a: Point, b: Point) -> f64 {
    length(sub(a, b))
}
fn valid(p: Point) -> bool {
    p.into_iter().all(f64::is_finite)
}

#[derive(Clone, Copy)]
struct Area {
    min: Point,
    max: Point,
}
impl Area {
    fn new([x, y]: Point, [u, v]: Point, r: f64) -> Self {
        Self { min: [x.min(u) - r, y.min(v) - r], max: [x.max(u) + r, y.max(v) + r] }
    }
    #[inline]
    fn intersects(self, b: Self) -> bool {
        (self.min[0] <= b.max[0]) & (self.max[0] >= b.min[0]) & (self.min[1] <= b.max[1]) & (self.max[1] >= b.min[1])
    }
    #[inline]
    fn contains(self, [x, y]: Point) -> bool {
        (x >= self.min[0]) & (x <= self.max[0]) & (y >= self.min[1]) & (y <= self.max[1])
    }
}

#[derive(Clone, Copy)]
struct Stroke {
    a: Point,
    b: Point,
    axis: Point,
    len: f64,
    radius: f64,
    area: Area,
}
impl Stroke {
    fn new(a: Point, b: Point, radius: f64) -> Self {
        let v = sub(b, a);
        let len = length(v);
        Self { a, b, axis: scale(v, 1. / len.max(EPS)), len, radius, area: Area::new(a, b, radius) }
    }
    fn gap(self, p: Point) -> f64 {
        let t = dot(sub(p, self.a), self.axis).clamp(0., self.len.max(0.));
        distance(add(self.a, scale(self.axis, t)), p)
    }
    fn ends_at(self, p: Point) -> bool {
        distance(p, self.a) < 1e-8 || distance(p, self.b) < 1e-8
    }
    fn bad_spacing(self, other: Self) -> bool {
        let u = sub(other.a, self.a);
        let x = dot(u, self.axis);
        let y = dot(sub(other.b, self.a), self.axis);
        let gap = det(self.axis, u).abs();
        let lanes = self.radius + other.radius;
        x.min(y).max(0.) + EPS < x.max(y).min(self.len) && (gap < lanes + EPS || (gap > lanes + 0.06 && gap < 1. - EPS))
    }
    // Distances along the two centre lines, measured from their first endpoints.
    fn crossing(self, other: Self) -> Option<[f64; 2]> {
        let d = det(self.axis, other.axis);
        if d.abs() < EPS {
            return None;
        }
        let v = sub(other.a, self.a);
        let t = det(v, other.axis) / d;
        let s = det(v, self.axis) / d;
        (t >= -EPS && t <= self.len + EPS && s >= -EPS && s <= other.len + EPS).then_some([t, s])
    }
}

#[derive(Clone, Copy)]
struct Sign {
    owner: Point,
    center: Point,
    axis: Point,
    half: Point,
    area: Area,
    bounds: Area,
    sight: Stroke,
}
impl Sign {
    fn new(owner: Point, label: &Label, size: f64) -> Self {
        let size = label.size(size);
        let width = label
            .text
            .iter()
            .enumerate()
            .map(|(i, row)| crate::text::text_width(row, label.row_size(i, size)))
            .fold(0., f64::max);
        let extra = label.text.len().saturating_sub(1) as f64 * LEADING * size;
        let (sin, cos) = crate::math::sin_cos(label.angle.to_radians());
        let axis = [cos, sin];
        let dx = match label.anchor {
            Anchor::Middle => 0.,
            Anchor::Start => width / 2.,
            Anchor::End => -width / 2.,
        };
        let center = add(label.at, add(scale(axis, dx), scale(normal(axis), extra / 2. - 0.3 * size)));
        Self::at(owner, center, axis, [width / 2., (extra + size) / 2.])
    }
    fn at(owner: Point, center: Point, axis: Point, half: Point) -> Self {
        let y = normal(axis);
        let v = sub(owner, center);
        let near = |u, w: f64| scale(u, dot(v, u).clamp(-w, w));
        let closest = add(center, add(near(axis, half[0]), near(y, half[1])));
        let sight = Stroke::new(owner, closest, 0.);
        let extent = add(scale(axis.map(f64::abs), half[0]), scale(y.map(f64::abs), half[1]));
        let bounds = Area::new(sub(center, extent), add(center, extent), 0.01);
        let area = Area::new(bounds.min, bounds.max, sight.len.max(MARKER) + 0.01);
        Self { owner, center, axis, half, area, bounds, sight }
    }
    fn extent(self, u: Point) -> f64 {
        self.half[0] * dot(self.axis, u).abs() + self.half[1] * det(self.axis, u).abs()
    }
    fn overlaps(self, b: Self) -> bool {
        self.bounds.intersects(b.bounds)
            && [self.axis, normal(self.axis), b.axis, normal(b.axis)]
                .into_iter()
                .all(|u| dot(sub(b.center, self.center), u).abs() < self.extent(u) + b.extent(u) + 0.01)
    }
    fn hides(self, p: Point, marker: f64) -> bool {
        let margin = (marker - MARKER).max(0.);
        if !self.area.contains(p) && (margin == 0. || !Area::new(self.area.min, self.area.max, margin).contains(p)) {
            return false;
        }
        self.ink_gap_squared(p) < crate::math::square(self.sight.len.max(marker) + 0.01)
    }
    fn ink_gap_squared(self, p: Point) -> f64 {
        let v = sub(p, self.center);
        let dx = (dot(v, self.axis).abs() - self.half[0]).max(0.);
        let dy = (det(self.axis, v).abs() - self.half[1]).max(0.);
        dx * dx + dy * dy
    }
    #[inline]
    fn ink_hits(&self, s: Stroke, padding: f64) -> bool {
        let v = sub(self.center, s.a);
        [self.axis, normal(self.axis), normal(s.axis)].into_iter().all(|u| {
            let end = dot(s.axis, u) * s.len;
            let x = dot(v, u);
            x.max(x - end) >= -self.extent(u) - s.radius - padding && x.min(x - end) <= self.extent(u) + s.radius + padding
        })
    }
    #[inline]
    fn hits(&self, s: Stroke) -> bool {
        self.area.intersects(s.area)
            && ((self.bounds.intersects(s.area) && self.ink_hits(s, 0.005))
                || (s.a != self.owner && s.b != self.owner && self.sight.crossing(s).is_some_and(|[d, _]| d > MARKER)))
    }
}

#[derive(Clone)]
struct Section {
    start: usize,
    end: usize,
    paths: Vec<Course>,
}

impl Section {
    fn joins(&self, next: &Self) -> bool {
        self.paths.iter().any(|p| next.paths.iter().any(|q| turn(p.last(), q.first()).is_finite()))
    }
    fn translate(&mut self, at: Point, head: bool) {
        for course in &mut self.paths {
            let last = course.path.len() - 1;
            let k = if head { last } else { 0 };
            let shift = sub(at, course.path[k]);
            if shift == [0.; 2] {
                continue;
            }
            for p in &mut course.path {
                *p = add(*p, shift);
            }
            course.path[k] = at;
        }
    }
}

#[derive(Clone)]
struct Course {
    path: Vec<Point>,
    score: f64,
}

fn octile([x, y]: Point) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    x.max(y) + (std::f64::consts::SQRT_2 - 1.) * x.min(y)
}

impl Course {
    fn new(path: Vec<Point>) -> Self {
        let mut score = path.array_windows().map(|&[a, b]| distance(a, b)).sum::<f64>();
        for &[a, b, c] in path.array_windows() {
            score += turn(sub(b, a), sub(c, b));
            // Avoid elbows hidden inside a station circle when there is
            // space for both legs to reach beyond it.
            score += (MARKER + INK - distance(a, b).min(distance(b, c))).max(0.) * 3.;
        }
        Self { path, score }
    }
    fn first(&self) -> Point {
        sub(self.path[1], self.path[0])
    }
    fn last(&self) -> Point {
        let n = self.path.len();
        sub(self.path[n - 1], self.path[n - 2])
    }
}

fn turn(u: Point, v: Point) -> f64 {
    let cos = dot(u, v) / (length(u) * length(v)).max(EPS);
    if cos > 1. - EPS {
        0.
    } else if cos > 0.5 {
        1.25
    } else if cos >= -EPS {
        2.1
    } else {
        f64::INFINITY
    }
}

// A two-bend path has just one free parameter: distance to the
// first corner. Both remaining lengths are affine functions of it.
// Clip the interval before sampling, even for nearly aligned stops.
#[derive(Clone, Copy)]
struct Interval {
    lo: f64,
    hi: f64,
}

impl Interval {
    fn require(&mut self, intercept: f64, slope: f64, min: f64) -> bool {
        if slope.abs() < EPS {
            return intercept >= min - EPS;
        }
        let edge = (min - intercept) / slope;
        if slope > 0. {
            self.lo = self.lo.max(edge);
        } else {
            self.hi = self.hi.min(edge);
        }
        self.lo <= self.hi + EPS
    }
}

#[derive(Debug, PartialEq)]
enum Obstacle {
    Station(usize),
    Name(usize),
    Track(usize),
}

#[derive(Clone)]
struct Scene {
    level: u8,
    ink: f64,
    marker: f64,
    markers: Vec<Point>,
    tracks: Vec<Stroke>,
    signs: Vec<Sign>,
    size: f64,
    new_font_scale: Option<f64>,
}
impl Scene {
    fn new(map: &Map, indices: &BTreeMap<&String, usize>, size: f64) -> Result<Self, Error> {
        let size = if size.is_finite() && size > EPS && size <= 1e6 { size } else { 0.3 };
        if map.stations.iter().any(|s| !valid(s.at)) {
            return Err(Error::NoLayout);
        }
        let pen = map.pen_scale();
        let mut tracks = Vec::with_capacity(map.tracks.len());
        for track in &map.tracks {
            if !track.points.iter().copied().all(valid) {
                return Err(Error::NoLayout);
            }
            let radius = pen * INK * track.lines.len().max(1) as f64;
            for &[a, b] in track.points.array_windows() {
                if distance(a, b) > EPS {
                    tracks.push(Stroke::new(a, b, radius));
                }
            }
        }
        let mut signs = Vec::with_capacity(map.labels.len());
        let mut extra_rows = Vec::new();
        for l in &map.labels {
            if !valid(l.at) || !l.angle.is_finite() {
                return Err(Error::NoLayout);
            }
            let owner = indices.get(&l.station).map_or(l.at, |&i| map.stations[i].at);
            let sign = Sign::new(owner, l, size);
            if !valid(sign.center) || !valid(sign.half) {
                return Err(Error::NoLayout);
            }
            if l.text.len() > 1 {
                // Keep a single sight line to the nearest row. Reserving a
                // rectangle around both rows needlessly blocks short exits.
                let mut rows: Vec<_> =
                    crate::label::row_ink(l, size).into_iter().map(|r| Sign::at(owner, r.center, r.axis, r.half)).collect();
                rows.sort_by(|a, b| a.sight.len.total_cmp(&b.sight.len));
                signs.push(rows[0]);
                let sight = rows[0].sight;
                for row in &mut rows[1..] {
                    row.sight = sight;
                    extra_rows.push(*row);
                }
            } else {
                signs.push(sign);
            }
        }
        // The editor removes draft signs by their original label indices.
        signs.extend(extra_rows);
        for continuation in &map.continuations {
            let Some(boxes) = crate::label::continuation_boxes(continuation, size) else { return Err(Error::NoLayout) };
            signs.extend(boxes.map(|r| Sign::at(r.center, r.center, r.axis, r.half)));
        }
        Ok(Self {
            level: 0,
            ink: INK * pen,
            marker: MARKER * pen,
            markers: map.stations.iter().map(|s| s.at).collect(),
            tracks,
            signs,
            size,
            new_font_scale: None,
        })
    }

    fn center(&self) -> Point {
        let sum = self.markers.iter().copied().fold([0.; 2], add);
        scale(sum, 1. / self.markers.len().max(1) as f64)
    }

    #[cfg(test)]
    fn room(&self, at: Point, pinned: bool) -> bool {
        valid(at)
            && self
                .markers
                .iter()
                .filter(|&&m| !pinned || m != at)
                .all(|&m| distance(at, m) >= 0.46_f64.max(2. * self.marker + EPS))
            && self.tracks.iter().all(|s| s.gap(at) > self.marker + s.radius + EPS)
            && self.signs.iter().all(|l| !l.hides(at, self.marker))
    }

    fn nearby(&self, area: Area) -> Self {
        Self {
            level: self.level,
            ink: self.ink,
            marker: self.marker,
            markers: self.markers.iter().copied().filter(|&m| area.contains(m)).collect(),
            tracks: self.tracks.iter().copied().filter(|s| area.intersects(s.area)).collect(),
            signs: self.signs.iter().copied().filter(|l| area.intersects(l.area)).collect(),
            size: self.size,
            new_font_scale: self.new_font_scale,
        }
    }

    fn clearance(&self) -> f64 {
        match self.level {
            0 => CLEARANCE.max(self.marker + self.ink + EPS),
            1 => self.marker + self.ink + 0.02,
            2 => self.marker + self.ink + 0.015,
            3 | 4 => self.marker + self.ink + 0.01,
            _ => self.marker + self.ink + EPS,
        }
    }

    fn site_free(&self, index: usize, p: Point) -> bool {
        let marker = Area::new(p, p, self.marker + EPS);
        let separation = 0.46_f64.max(2. * self.marker + EPS);
        let area = Area::new(p, p, separation);
        self.markers.iter().enumerate().all(|(i, &m)| !area.contains(m) || i == index || distance(p, m) >= separation)
            && self.tracks.iter().all(|t| !marker.intersects(t.area) || t.gap(p) > t.radius + self.marker + EPS)
            && self.signs.iter().all(|l| !l.hides(p, self.marker))
    }

    #[inline]
    fn clear(&self, s: Stroke, a: Point, b: Point) -> bool {
        let area = Area::new(s.a, s.b, 1.);
        if self.markers.iter().any(|&m| area.contains(m) && m != a && m != b && s.gap(m) < self.clearance()) {
            return false;
        }
        if self.signs.iter().any(|sign| sign.hits(s)) {
            return false;
        }
        for &t in &self.tracks {
            if !area.intersects(t.area) {
                continue;
            }
            if det(s.axis, t.axis).abs() < EPS {
                if s.bad_spacing(t) && (self.level < 5 || det(s.axis, sub(t.a, s.a)).abs() < s.radius + t.radius + EPS) {
                    return false;
                }
            } else if let Some([d, _]) = s.crossing(t) {
                // Do not put a corner at a crossing. The old track may
                // itself be split at a crossing, so its endpoints are fine.
                if (s.a == a && t.ends_at(a)) || (s.b == b && t.ends_at(b)) {
                    continue;
                }
                if d.min(s.len - d) < if self.level == 5 { 1e-7 } else { 0.015 } {
                    return false;
                }
            }
        }
        true
    }

    fn accepts(&self, path: &[Point]) -> bool {
        let a = path[0];
        let b = path[path.len() - 1];
        path.array_windows().all(|&[p, q]| {
            let s = Stroke::new(p, q, self.ink);
            valid(p) && valid(q) && s.len > EPS && self.clear(s, a, b)
        })
    }

    fn extensions(&self, a: Point, away: Point, span: f64, reverse: bool) -> Vec<Course> {
        let mut result = Vec::new();
        for u in DIR {
            let b = add(a, scale(u, span));
            let path = if reverse { vec![b, a] } else { vec![a, b] };
            if self.accepts(&path) {
                let mut c = Course::new(path);
                c.score += 6. * (1. - dot(away, u) / length(away).max(EPS));
                result.push(c);
            }
        }
        if result.is_empty() {
            // A name at a terminus may cut across the only long ray.
            // Turn once on a short free ray before extending into space.
            for u in DIR {
                for v in DIR {
                    if det(u, v).abs() < EPS || dot(u, v) < -EPS {
                        continue;
                    }
                    for t in [0.3, 0.6, 1., 1.5, 2., 3., 4., 6.] {
                        if t >= span {
                            continue;
                        }
                        let p = add(a, scale(u, t));
                        let b = add(p, scale(v, span - t));
                        let mut path = vec![a, p, b];
                        if reverse {
                            path.reverse()
                        }
                        if self.accepts(&path) {
                            let mut c = Course::new(path);
                            c.score += 6. * (1. - dot(away, v) / length(away).max(EPS));
                            result.push(c);
                        }
                    }
                }
            }
        }
        result
    }

    fn factor(&self) -> f64 {
        if self.level == 0 {
            LIMIT
        } else {
            RELAXED
        }
    }
}

fn spacing(map: &Map) -> f64 {
    let mut lengths: Vec<f64> = map
        .tracks
        .iter()
        .map(|track| track.points.windows(2).map(|pair| distance(pair[0], pair[1])).sum::<f64>())
        .filter(|length| length.is_finite() && *length > EPS)
        .collect();
    lengths.sort_by(f64::total_cmp);
    lengths.get(lengths.len() / 2).copied().unwrap_or(1.0).clamp(0.5, 4.0)
}

#[cfg(test)]
#[path = "grow_tests.rs"]
mod tests;
