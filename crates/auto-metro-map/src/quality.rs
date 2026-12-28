//! Numbers that say how good a map is. Every change to a stage is judged by them.

use crate::{
    graph::Graph,
    model::{Map, Point},
    shape::distance,
};
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub stations: usize,
    pub hops: usize,
    /// Stations of the network that are missing from the map.
    pub missing_stations: usize,
    /// Share of track length that runs horizontally, vertically or at 45 degrees.
    pub on_axis: f64,
    /// Bends, counted once per shared track.
    pub bends: usize,
    /// Longest course divided by the shortest possible one, over all hops.
    pub worst_detour: f64,
    /// 90th percentile of hop lengths divided by the 10th.
    pub spacing: f64,
    pub labelled: usize,
}

pub fn measure(graph: &Graph, map: &Map) -> Report {
    let mut report = Report {
        stations: graph.nodes.iter().filter(|n| n.station.is_some()).count(),
        hops: graph.edges.len(),
        labelled: map.labels.len(),
        ..Report::default()
    };
    report.missing_stations = report.stations.saturating_sub(map.stations.len());
    let (mut total, mut straight) = (0.0, 0.0);
    let mut lengths = Vec::new();
    for track in &map.tracks {
        let mut length = 0.0;
        for w in track.points.windows(2) {
            let d = distance(w[0], w[1]);
            length += d;
            if on_axis(w[0], w[1]) {
                straight += d;
            }
        }
        total += length;
        report.bends += track.points.windows(3).filter(|w| turns(w[0], w[1], w[2])).count();
        if let (Some(a), Some(b)) = (track.points.first(), track.points.last()) {
            let (dx, dy) = ((a[0] - b[0]).abs(), (a[1] - b[1]).abs());
            let shortest = dx.max(dy) + (std::f64::consts::SQRT_2 - 1.0) * dx.min(dy);
            if shortest > 1e-9 {
                report.worst_detour = report.worst_detour.max(length / shortest);
            }
        }
        lengths.push(length);
    }
    report.on_axis = if total > 0.0 { straight / total } else { 1.0 };
    lengths.sort_by(f64::total_cmp);
    if let (Some(low), Some(high)) = (lengths.get(lengths.len() / 10), lengths.get(lengths.len() * 9 / 10)) {
        report.spacing = high / low.max(1e-9);
    }
    report
}

fn on_axis(a: Point, b: Point) -> bool {
    let (dx, dy) = ((a[0] - b[0]).abs(), (a[1] - b[1]).abs());
    dx < 1e-6 || dy < 1e-6 || (dx - dy).abs() < 1e-6
}

fn turns(a: Point, b: Point, c: Point) -> bool {
    let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
    cross.abs() > 1e-6 * distance(a, b) * distance(b, c)
}
