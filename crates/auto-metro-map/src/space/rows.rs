//! Clearance between upright name rows in the finished typography.

use crate::{
    graph::Graph,
    label::{self, Rect},
    model::{Anchor, Label, Network, Options},
    quality, svg, text, Candidate,
};
use std::collections::BTreeMap;

const EPS: f64 = 1e-6;
const SHARED_BASELINE: f64 = 0.60;

#[derive(Clone, Copy)]
pub(crate) struct Row {
    baseline: f64,
    left: f64,
    right: f64,
    size: f64,
    gap: f64,
}

impl Row {
    pub(crate) fn of(name: &Label, base: f64) -> Vec<Self> {
        if name.angle.rem_euclid(360.).abs() > EPS {
            return Vec::new();
        }
        let size = name.size(base);
        name.text
            .iter()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(i, line)| {
                let row_size = name.row_size(i, size);
                let width = crate::text::text_width(line, row_size);
                let left = name.at[0]
                    - width
                        * match name.anchor {
                            Anchor::Start => 0.,
                            Anchor::Middle => 0.5,
                            Anchor::End => 1.,
                        };
                let gap = if line.chars().any(text::cjk) { row_size } else { text::text_width("M", row_size) };
                Self { baseline: name.at[1] + i as f64 * text::LEADING * size, left, right: left + width, size: row_size, gap }
            })
            .collect()
    }

    // Up to a little over half a glyph in baseline difference reads as
    // one row. Report the visual gap in units of the larger required space.
    fn clearance(self, other: Self) -> Option<f64> {
        ((self.baseline - other.baseline).abs() <= self.size.min(other.size) * SHARED_BASELINE + EPS)
            .then(|| (self.left.max(other.left) - self.right.min(other.right)) / self.gap.max(other.gap))
    }
}

pub(crate) fn clear(a: &[Row], b: &[Row]) -> bool {
    a.iter().all(|&a| b.iter().all(|&b| a.clearance(b).is_none_or(|gap| gap >= 1. - EPS)))
}

fn inspect(rows: &[Vec<Row>], mut conflict: impl FnMut(usize, usize)) -> Option<f64> {
    let mut ordered: Vec<_> = rows.iter().enumerate().flat_map(|(i, rows)| rows.iter().map(move |&row| (i, row))).collect();
    ordered.sort_unstable_by(|a, b| a.1.baseline.total_cmp(&b.1.baseline).then(a.0.cmp(&b.0)));
    let mut minimum: Option<f64> = None;
    for (at, &(i, row)) in ordered.iter().enumerate() {
        for &(j, next) in &ordered[at + 1..] {
            if next.baseline - row.baseline > row.size * SHARED_BASELINE + EPS {
                break;
            }
            if i != j {
                if let Some(gap) = row.clearance(next) {
                    minimum = Some(minimum.map_or(gap, |v| v.min(gap)));
                    if gap < 1. - EPS {
                        conflict(i, j);
                    }
                }
            }
        }
    }
    minimum
}

pub(crate) fn measure(labels: &[Label], size: f64, report: &mut quality::Report) {
    let rows: Vec<_> = labels.iter().map(|l| Row::of(l, size)).collect();
    let mut pairs = Vec::new();
    report.minimum_name_gap = inspect(&rows, |a, b| pairs.push([a.min(b), a.max(b)]));
    pairs.sort_unstable();
    pairs.dedup();
    report.crowded_name_pairs = pairs.len();
}

pub(crate) fn finish(net: &Network, graph: &Graph, options: &Options, candidate: &mut Candidate) {
    let map = &candidate.map;
    let size = options.text_size;
    let mut rows: Vec<_> = map.labels.iter().map(|l| Row::of(l, size)).collect();
    let mut clashes = Vec::new();
    let minimum = inspect(&rows, |a, b| clashes.push([a.min(b), a.max(b)]));
    if clashes.is_empty() {
        candidate.report.minimum_name_gap = minimum;
        return;
    }
    clashes.sort_unstable();
    clashes.dedup();
    let at: BTreeMap<_, _> = map.stations.iter().enumerate().rev().map(|(i, stop)| (stop.id.as_str(), i)).collect();
    let previous = svg::page_details(map, size, options.target_aspect_ratio);
    let safe = quality::name_clearance(map, size);
    let mut boxes: Vec<_> = map.labels.iter().map(|l| label::name_box(l, size)).collect();
    let mut labels = map.labels.clone();
    let mut changed = false;
    for [a, b] in clashes {
        if clear(&rows[a], &rows[b]) {
            continue;
        }
        let station = [a, b].map(|i| at[labels[i].station.as_str()]);
        let pair = if map.stations[station[0]].lines.len() <= map.stations[station[1]].lines.len() { [a, b] } else { [b, a] };
        for i in pair {
            let index = at[labels[i].station.as_str()];
            let pin = map.stations[index].at;
            let old = &labels[i];
            let em = old.size(size);
            let other = if i == a { b } else { a };
            let dx = (boxes[i].center[0] - boxes[other].center[0]).signum();
            let dy = if boxes[i].center[1] < pin[1] { -1. } else { 1. };
            let fits = |trial: &Label| -> Option<(Vec<Row>, Rect)> {
                let new = Row::of(trial, size);
                let rect = label::name_box(trial, size);
                (rows.iter().enumerate().all(|(j, r)| i == j || clear(&new, r) && !rect.overlaps(boxes[j])) && safe(index, trial))
                    .then_some((new, rect))
            };
            let mut trial = old.clone();
            let offsets = [
                [0.38 * dx, 0.],
                [0.75 * dx, 0.],
                [0., 0.66 * dy],
                [0., -0.66 * dy],
                [0., 0.94 * dy],
                [0., -0.94 * dy],
                [0.58 * dx, 0.68 * dy],
                [0., 1.25 * dy],
                [dx, 0.65 * dy],
                [0., -1.28 * dy],
                [0., 1.65 * dy],
            ];
            let found = offsets.into_iter().find_map(|[x, y]| {
                trial.at = [old.at[0] + x * em, old.at[1] + y * em];
                fits(&trial)
            });
            let found = found.or_else(|| {
                [dy, -dy].into_iter().find_map(|side| {
                    trial.anchor = Anchor::Middle;
                    trial.at = [pin[0], pin[1] + 0.3 * em + side * (0.23 * map.pen_scale() + boxes[i].half[1])];
                    fits(&trial)
                })
            });
            let found = found.or_else(|| {
                trial.at = old.at;
                trial.anchor = old.anchor;
                trial.angle = -45.;
                fits(&trial)
            });
            if let Some((r, rect)) = found {
                labels[i] = trial;
                rows[i] = r;
                boxes[i] = rect;
                changed = true;
                break;
            }
        }
        if !clear(&rows[a], &rows[b]) {
            let [left, right] = if boxes[a].center[0] <= boxes[b].center[0] { [a, b] } else { [b, a] };
            let indices = [left, right];
            for shift in [0.16, 0.35, 0.60] {
                let names = indices.map(|i| {
                    let mut l = labels[i].clone();
                    let em = l.size(size);
                    l.at[0] += if i == left { -shift * em } else { shift * em };
                    l
                });
                let band = names.each_ref().map(|name| Row::of(name, size));
                let rect = names.each_ref().map(|name| label::name_box(name, size));
                if !clear(&band[0], &band[1]) || rect[0].overlaps(rect[1]) {
                    continue;
                }
                if names.iter().zip(&band).zip(rect).all(|((name, band), rect)| {
                    safe(at[name.station.as_str()], name)
                        && rows
                            .iter()
                            .enumerate()
                            .all(|(i, other)| indices.contains(&i) || clear(band, other) && !rect.overlaps(boxes[i]))
                }) {
                    for (((i, name), band), rect) in indices.into_iter().zip(names).zip(band).zip(rect) {
                        labels[i] = name;
                        rows[i] = band;
                        boxes[i] = rect;
                    }
                    changed = true;
                    break;
                }
            }
        }
    }
    if changed {
        let mut next = map.clone();
        next.labels = labels;
        let mut report = quality::measure_geometry(net, graph, &next, size);
        let page = svg::page_details(&next, size, options.target_aspect_ratio);
        if report.hard_violations == 0
            && report.labelled == candidate.report.labelled
            && previous.walks.iter().all(|pair| page.walks.contains(pair))
        {
            report.label_fill = page.label_fill(options.target_aspect_ratio);
            candidate.map = next;
            candidate.report = report;
        }
    }
    measure(&candidate.map.labels, size, &mut candidate.report);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upright_row_reserves_a_letter_of_clearance() {
        let left = Label { station: "a".into(), text: vec!["Park".into()], ..Label::default() };
        let mut right = Label { station: "b".into(), text: vec!["Mill".into()], ..Label::default() };
        let size = 0.3;
        right.at[0] = text::text_width("Park", size) + text::text_width("M", size) * 0.98;
        assert!(!clear(&Row::of(&left, size), &Row::of(&right, size)));
        right.at[1] += 0.50 * size;
        assert!(!clear(&Row::of(&left, size), &Row::of(&right, size)));
        right.at[1] += 0.14 * size;
        assert!(clear(&Row::of(&left, size), &Row::of(&right, size)));
        right.at = [text::text_width("Park M", size) + 0.01, 0.];
        assert!(clear(&Row::of(&left, size), &Row::of(&right, size)));
    }
}
