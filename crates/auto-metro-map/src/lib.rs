//! Lays out a transit network as a schematic metro map.
//!
//! Every stage is a plain function, so a caller can stop early or replace one:
//!
//! 1. [`graph::build`] turns lines into a graph of stations, crossings and shared track.
//! 2. [`shape::plan`] decides the overall shape: rings, trunk lines, a wider centre.
//! 3. [`route::lay_out`] puts every node on the grid and bends lines by 45 degrees only.
//! 4. [`space::fit`] adjusts track lengths to make room for names.
//! 5. [`order::bundle`] orders the lines that run side by side.
//! 6. [`label::place`] finds room for the station names.
//! 7. [`svg::render`] draws the result.

pub mod graph;
pub mod grow;
pub mod label;
pub mod math;
pub mod model;
pub mod order;
pub mod quality;
pub mod route;
pub mod shape;
pub mod space;
pub mod svg;
mod text;
pub mod water;

pub use model::{Error, Map, Network, Options};

/// A stable map and the indices needed to join it to the original input.
/// Permuting the input only permutes the two lookup tables.
#[derive(Debug)]
pub struct Layout {
    pub map: Map,
    pub report: quality::Report,
    /// Input station to map station. Platforms can share an index.
    pub station_of: Vec<Option<usize>>,
    /// Input line to map line.
    pub line_of: Vec<usize>,
}

#[derive(Debug)]
pub enum LayoutError {
    Input(Error),
    /// Counts from the best rejected drawing, including the individual
    /// missing hops, false crossings and other hard rule violations.
    Invalid(Box<quality::Report>),
}

impl From<Error> for LayoutError {
    fn from(error: Error) -> Self {
        Self::Input(error)
    }
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(error) => error.fmt(f),
            Self::Invalid(report) => write!(f, "no valid layout: {report:?}"),
        }
    }
}

impl std::error::Error for LayoutError {}

/// Runs all stages. See [`lay_out_detailed`] for input indices and diagnostics.
pub fn lay_out(network: &Network, options: &Options) -> Result<Map, Error> {
    lay_out_detailed(network, options).map(|result| result.map).map_err(|error| match error {
        LayoutError::Input(error) => error,
        LayoutError::Invalid(_) => Error::NoLayout,
    })
}

/// No candidate with a hard violation can be returned as a finished map.
pub fn lay_out_detailed(network: &Network, options: &Options) -> Result<Layout, LayoutError> {
    let mut sorted = network.clone();
    sorted.stations.sort_by(|a, b| a.id.cmp(&b.id));
    sorted.lines.sort_by(|a, b| a.id.cmp(&b.id));
    let graph = graph::build(&sorted)?;
    // The water projection also reads the geographic origin directly.
    for s in &mut sorted.stations {
        s.lon = graph::snap(s.lon % 360.);
        s.lat = graph::snap(s.lat);
    }
    let targets = shape::plan(&graph, options);
    let routed = route::lay_out(&graph, &targets, options)?;
    let mut map = finish(&sorted, &graph, &routed, options);
    let report = quality::measure_with_text_size(&sorted, &graph, &map, options.text_size);
    if report.hard_violations != 0 {
        return Err(LayoutError::Invalid(Box::new(report)));
    }
    map.water = water::place(&sorted, &graph, &map, options);

    // All station nodes precede crossing nodes in a graph built from input.
    let mut station_of = Vec::with_capacity(sorted.stations.len());
    for s in &network.stations {
        let index = sorted.stations.binary_search_by(|x| x.id.cmp(&s.id)).map_err(|_| Error::NoLayout)?;
        station_of.push(graph.node_of[index]);
    }
    let line_of = network
        .lines
        .iter()
        .map(|l| sorted.lines.binary_search_by(|x| x.id.cmp(&l.id)).map_err(|_| Error::NoLayout))
        .collect::<Result<_, _>>()?;
    Ok(Layout { map, report, station_of, line_of })
}

// Keep feedback from a rejected drawing separate from the map we return.
struct Candidate {
    map: Map,
    report: quality::Report,
    lost: Vec<usize>,
    crowded: Vec<usize>,
}

impl Candidate {
    fn measure(network: &Network, graph: &graph::Graph, geometry: &route::Routed, options: &Options) -> Self {
        let order = order::bundle(graph, geometry);
        let mut mixed = Vec::new();
        let (labels, mut crowded) = label::place_with_feedback(network, graph, geometry, &order, options, |n| mixed.push(n));
        let map = Map::assemble(network, graph, geometry, &order, labels);
        let report = quality::measure_with_text_size(network, graph, &map, options.text_size);
        // Lexicographic comparison protects the busiest interchange
        // even against several less important omissions.
        let mut lost: Vec<_> = crowded.iter().map(|&i| graph.nodes[i].lines.len()).collect();
        lost.sort_unstable_by(|a, b| b.cmp(a));
        if report.label_flips > 0 {
            crowded.extend(mixed);
            crowded.sort_unstable();
            crowded.dedup();
        }
        Self { map, report, lost, crowded }
    }

    fn longest_walk(&self) -> f64 {
        self.map.links.iter().map(|&[a, b]| shape::distance(self.map.stations[a].at, self.map.stations[b].at)).fold(0., f64::max)
    }

    fn better_than(&self, other: &Self) -> bool {
        use std::cmp::Reverse;
        let key = |c: &Self| {
            let r = &c.report;
            (r.hard_violations, Reverse(r.labelled))
        };
        let a = &self.report;
        let b = &other.report;
        key(self)
            .cmp(&key(other))
            .then_with(|| self.lost.cmp(&other.lost))
            .then_with(|| a.bends.cmp(&b.bends))
            .then_with(|| a.label_flips.cmp(&b.label_flips))
            .then_with(|| self.longest_walk().total_cmp(&other.longest_walk()))
            .then_with(|| a.spacing.total_cmp(&b.spacing))
            .then_with(|| b.horizontal_ratio.total_cmp(&a.horizontal_ratio))
            .is_lt()
    }

    fn consider(&mut self, candidate: Self) {
        if candidate.better_than(self) {
            *self = candidate;
        }
    }

    fn needs_room(&self) -> bool {
        !self.crowded.is_empty() || self.report.station_hits > 0 || self.report.track_overlaps > 0
    }
}

fn choose_spacing(network: &Network, graph: &graph::Graph, routed: &route::Routed, options: &Options) -> Candidate {
    let measure = |geometry: &route::Routed| Candidate::measure(network, graph, geometry, options);
    // Spacing is a geometric optimization. A well spaced drawing can
    // hide names that already fit beside the original track.
    let mut best = measure(routed);
    let repair = best.report.hard_violations > 0;
    let fitted = space::adjust(network, graph, routed, &[], options, routed, &[]);
    // Each strict solve starts from the fitted drawing, so carry
    // pressure from that sequence independently of the winning map.
    let fitted_requests = if let Some(geometry) = &fitted {
        let candidate = measure(geometry);
        let gaps = candidate.crowded.clone();
        best.consider(candidate);
        gaps
    } else {
        best.crowded.clone()
    };
    let base = fitted.as_ref().unwrap_or(routed);
    // Keep pressure on the best valid gaps when repairing a fault.
    // Otherwise follow each local solve from its fitted starting point.
    let mut requests = if repair { best.crowded.clone() } else { fitted_requests };
    for _ in 0..3 {
        if !best.needs_room() || requests.is_empty() {
            break;
        }
        let Some(next) = space::adjust(network, graph, base, &requests, options, routed, &[]) else {
            break;
        };
        let candidate = measure(&next);
        if !candidate.needs_room() && candidate.longest_walk() > 2.5 {
            if let Some(compact) = space::adjust(network, graph, &next, &requests, options, &next, &[]) {
                best.consider(measure(&compact));
            }
        }
        let outstanding = candidate.crowded.clone();
        best.consider(candidate);
        for &n in if repair { &best.crowded } else { &outstanding } {
            requests.extend([n, n]);
        }
    }
    // A short walk can make even the first solve infeasible. Retry
    // just the affected links before enlarging the entire drawing.
    if graph.links.iter().flatten().any(|n| best.crowded.contains(n)) {
        if requests.is_empty() {
            requests.clone_from(&best.crowded);
        }
        if let Some(next) = space::adjust(network, graph, base, &requests, options, routed, &best.crowded) {
            best.consider(measure(&next));
        }
    }
    // An infeasible walk limit or a rigid cycle can defeat the local
    // solver. Uniform dilation preserves all angles and relative lengths.
    for factor in [1.5, 2., 3., 4.5, 7.] {
        if !best.needs_room() {
            break;
        }
        let Some(larger) = space::dilate(base, factor) else { break };
        best.consider(measure(&larger));
    }
    best
}

fn finish(network: &Network, graph: &graph::Graph, routed: &route::Routed, options: &Options) -> Map {
    // The topological fallback has long detours and is independent of
    // the targets. Postpone labels until the other starts have failed.
    let expanded = |route: &route::Routed| route.paths.iter().any(|path| path.len() > 3);
    let mut best = (!expanded(routed)).then(|| choose_spacing(network, graph, routed, options));
    for (spread, seed) in [(5. / 6., 1), (0.75, 7)] {
        if best.as_ref().is_some_and(|c| {
            let r = &c.report;
            r.hard_violations == 0 && r.labelled == r.stations && r.bends <= r.hops && r.score >= 75.
        }) {
            break;
        }
        let variant = Options { spread: options.spread * spread, ..options.clone() };
        let targets = shape::plan(graph, &variant);
        let Ok(another) = route::trial(graph, &targets, &variant, seed) else { continue };
        if expanded(&another) || another.paths == routed.paths {
            continue;
        }
        let candidate = choose_spacing(network, graph, &another, options);
        if let Some(current) = &mut best {
            current.consider(candidate);
        } else {
            best = Some(candidate);
        }
    }
    let Some(mut best) = best else { return choose_spacing(network, graph, routed, options).map };
    if expanded(routed) && best.report.hard_violations > 0 {
        best.consider(choose_spacing(network, graph, routed, options));
    }
    if best.report.hard_violations == 0 {
        if let Some(open) = route::open_folds(graph, &best.map) {
            let revised = Candidate::measure(network, graph, &open, options);
            if revised.report.hard_violations == 0
                && revised.report.labelled >= best.report.labelled
                && revised.report.bends <= best.report.bends
                && revised.report.label_flips <= best.report.label_flips
                && revised.lost <= best.lost
            {
                return revised.map;
            }
        }
    }
    best.map
}

#[cfg(test)]
mod space_tests;

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn another_name_cannot_hide_a_fault() {
        let draw = |labelled, hard_violations| Candidate {
            map: Map::default(),
            report: quality::Report { labelled, hard_violations, ..Default::default() },
            lost: vec![],
            crowded: vec![],
        };
        let mut best = draw(4, 0);
        best.consider(draw(5, 1));
        assert_eq!(best.report.hard_violations, 0);
    }

    #[test]
    fn rejected_candidates_keep_the_fault_counts() {
        let mut network: Network = serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap();
        network.stations.push(model::Station { id: "unserved".into(), ..Default::default() });
        let opts = Options::default();
        let error = lay_out_detailed(&network, &opts).unwrap_err();
        assert!(matches!(error, LayoutError::Invalid(r) if r.missing_stations == 1));
        assert_eq!(lay_out(&network, &opts).unwrap_err(), Error::NoLayout);
    }
}
