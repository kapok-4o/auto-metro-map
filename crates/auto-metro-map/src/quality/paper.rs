use super::{line_indices, norm, runs, sub, Lines, Report};
use crate::{
    graph::Graph,
    model::{Map, Network, Point},
    svg,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct PaperMetrics {
    /// Mean course length of the longest tenth of distinct physical hops
    /// divided by their overall median course length.
    pub long_hop_ratio: f64,
    /// Convex hull of the densest group of interchanges as a fraction
    /// of the painted page area.
    pub centre_area: f64,
}

pub(crate) struct Centre<'a> {
    ids: BTreeSet<&'a str>,
    pub(crate) at: Point,
    pub(crate) radius: f64,
}

impl<'a> Centre<'a> {
    pub(crate) fn from_graph(network: &'a Network, graph: &Graph) -> Self {
        let linked: BTreeSet<_> = graph.links.iter().flatten().copied().collect();
        let mut stops: Vec<_> = graph
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let s = network.stations.get(n.station?)?;
                Some((s.id.as_str(), n.at, n.lines.len() > 1 || linked.contains(&i)))
            })
            .collect();
        if stops.iter().filter(|(_, _, transfer)| *transfer).count() >= 3 {
            stops.retain(|(_, _, transfer)| *transfer);
        }
        stops.sort_by_key(|s| s.0);
        // Locate the smallest geographic circle containing half the
        // interchanges with its centre at an interchange.
        let count = stops.len().div_ceil(2).max(5).min(stops.len());
        let mut result = Self { ids: BTreeSet::new(), at: [0.; 2], radius: f64::INFINITY };
        let mut near = Vec::with_capacity(stops.len());
        for &(_, at, _) in &stops {
            near.clear();
            near.extend(stops.iter().map(|&(id, p, _)| (norm(sub(p, at)), id)));
            let (inside, last, _) = near.select_nth_unstable_by(count - 1, |a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
            let (radius, id) = *last;
            if radius < result.radius {
                result = Self { at, radius, ids: inside.iter().map(|(_, id)| *id).chain([id]).collect() };
            }
        }
        result
    }

    pub(crate) fn measure(&self, map: &Map, size: Point) -> PaperMetrics {
        let placed = map.stations.iter().enumerate().filter(|(_, s)| super::valid(s.at)).map(|(i, s)| (i, s.at)).collect();
        let runs = runs(map, &line_indices(None, map), &Lines::new(), placed, &mut Report::default());
        let mut lengths = BTreeMap::<_, f64>::new();
        for run in runs {
            let Some(hop) = run.hop() else { continue };
            let length = run.points.array_windows().map(|&[a, b]| norm(sub(b, a))).sum();
            lengths.entry(hop).and_modify(|old| *old = old.min(length)).or_insert(length);
        }
        let mut lengths: Vec<_> = lengths.into_values().filter(|d| d.is_finite() && *d > 0.).collect();
        lengths.sort_by(f64::total_cmp);
        let long_hop_ratio = if let Some(middle) = median(&lengths) {
            let count = lengths.len().div_ceil(10);
            lengths[lengths.len() - count..].iter().map(|d| d / middle / count as f64).sum()
        } else {
            0.
        };
        let points = map.stations.iter().filter(|s| self.ids.contains(s.id.as_str())).map(|s| s.at).collect();
        let area = hull_area(points);
        let page = size[0] * size[1] / (svg::DEFAULT_SCALE * svg::DEFAULT_SCALE);
        let centre_area = if page > 0. { (area / page).clamp(0., 1.) } else { 0. };
        PaperMetrics { long_hop_ratio, centre_area }
    }

    pub(crate) fn bounds(&self, map: &Map) -> [Point; 2] {
        let [mut low, mut high] = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
        for s in map.stations.iter().filter(|s| self.ids.contains(s.id.as_str())) {
            for ((lo, hi), x) in low.iter_mut().zip(&mut high).zip(s.at) {
                *lo = lo.min(x);
                *hi = hi.max(x);
            }
        }
        [low, high]
    }

    pub(crate) fn indices(&self, map: &Map) -> Vec<usize> {
        map.stations.iter().enumerate().filter_map(|(i, s)| self.ids.contains(s.id.as_str()).then_some(i)).collect()
    }
}

pub(crate) fn median(sorted: &[f64]) -> Option<f64> {
    let low = sorted.get(sorted.len().saturating_sub(1) / 2)?;
    Some(low * 0.5 + sorted[sorted.len() / 2] * 0.5)
}

fn hull_area(mut points: Vec<Point>) -> f64 {
    points.retain(|p| p.iter().all(|v| v.is_finite()));
    if points.len() < 3 {
        return 0.;
    }
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let mut hull: Vec<Point> = Vec::new();
    for order in [false, true] {
        let base = hull.len();
        for i in 0..points.len() {
            let p = points[if order { points.len() - 1 - i } else { i }];
            while hull.len() >= base + 2 {
                let [.., a, b] = hull[..] else { break };
                if super::cross(sub(b, a), sub(p, b)) > 0. {
                    break;
                }
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    let origin = points[0];
    (hull.iter().zip(hull.iter().cycle().skip(1)).map(|(&a, &b)| super::cross(sub(a, origin), sub(b, origin))).sum::<f64>() * 0.5)
        .abs()
}

/// Measure stop spacing and the transfer core on the page at the given
/// base text size. Supply the matching visible network and its graph.
pub fn measure_paper(network: &Network, graph: &Graph, map: &Map, text_size: f64) -> PaperMetrics {
    let target = map.aspect.map(|fit| fit.target);
    let size = svg::page_size(svg::page_details(map, text_size, target).size, target);
    Centre::from_graph(network, graph).measure(map, size)
}
