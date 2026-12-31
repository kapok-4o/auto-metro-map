//! Lays out a transit network as a schematic metro map.
//!
//! Call [`validate()`] to check input fields before layout. [`lay_out`] does not run this check.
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
#![cfg_attr(any(doc, doctest), doc = include_str!("../../../docs/rust-stages.md"))]
#![cfg_attr(any(doc, doctest), doc = include_str!("../../../docs/rust-preview.md"))]

mod continuation;
pub mod graph;
pub mod grow;
mod hubs;
pub mod label;
pub mod math;
pub mod model;
pub mod order;
pub mod quality;
pub mod route;
pub mod shape;
mod skeleton;
pub mod space;
pub mod svg;
mod text;
mod validate;
pub mod water;

pub use model::{AspectFit, Continuation, Cut, Error, Map, Network, Options, Style};
pub use validate::{validate, ValidationError, MAX_VALIDATION_ERRORS};

/// A stable map and the indices needed to join it to the original input.
/// Permuting the input only permutes the two lookup tables.
#[derive(Debug)]
pub struct Layout {
    pub map: Map,
    pub report: quality::Report,
    /// Input station to map station. Platforms can share an index.
    /// For a split stop this points to the first marker in its group.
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
    if [options.target_aspect_ratio, options.fold_aspect_ratio].into_iter().flatten().any(|r| !r.is_finite() || r <= 0.) {
        return Err(Error::InvalidAspectRatio.into());
    }
    options.check_label_scales()?;
    let mut sorted = canonical_network(network.clone());
    sorted.data_date.clear();
    let coordinates = graph::Coordinates::new(&sorted);
    let tails = continuation::trim(&mut sorted, &options.cuts, &options.language, coordinates)?;
    let graph = graph::build_with(&sorted, coordinates)?;
    let requests = continuation::requests(&sorted, &graph, tails)?;
    // The water projection also reads the geographic origin directly.
    for s in &mut sorted.stations {
        [s.lon, s.lat] = coordinates.station(s);
    }
    // Keep the new painter out of every search, including compact
    // sheet retries. A date in the heading must not select a new route.
    let schematic = options.style == Style::Schematic;
    let layout = |search: &Options| {
        hubs::layout(&sorted, &graph, |graph| {
            let mut result = draw(network, &sorted, graph, search, &requests)?;
            // Resolve channel bends with the painted pen, after choosing the railway geometry.
            result.map.water = water::place(&sorted, graph, &result.map, options);
            Ok(result)
        })
    };
    let mut result = if schematic { layout(&Options { style: Style::Classic, ..options.clone() })? } else { layout(options)? };
    let map = &mut result.map;
    map.legend.date = network.data_date.trim().to_owned();
    if schematic {
        map.style = Style::Schematic;
        let language = if options.bilingual || options.language.is_empty() { "local" } else { &options.language };
        if let Some(title) = network.names.get(language).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            map.name = title.to_owned();
        }
    }
    if schematic || !map.legend.date.is_empty() {
        let page = svg::page_details(map, options.text_size, options.target_aspect_ratio);
        result.report.label_fill = page.label_fill(options.target_aspect_ratio);
        if let Some(target) = options.target_aspect_ratio {
            map.aspect = Some(AspectFit::new(target, svg::fitted_aspect(page.size, target)));
            map.paper_omissions = page.omissions(map);
            result.report.paper =
                Some(quality::Centre::from_graph(&sorted, &graph).measure(map, svg::page_size(page.size, Some(target))));
        }
    }
    Ok(result)
}

fn draw(
    network: &Network,
    sorted: &Network,
    graph: &graph::Graph,
    options: &Options,
    requests: &[continuation::Request],
) -> Result<Layout, LayoutError> {
    let natural = options.target_aspect_ratio.map(|_| Options { target_aspect_ratio: None, ..options.clone() });
    let natural_options = natural.as_ref().unwrap_or(options);
    let targets = shape::plan(graph, natural_options);
    // All trunk guides retry the same two independent projections.
    // Scope their routes and spacing to this graph and option set.
    let retries = Retries::default();
    let prepare = |r: &route::Routed, restart| {
        let candidate = if restart {
            finish(sorted, graph, r, natural_options, requests, &retries)
        } else {
            choose_spacing(sorted, graph, r, natural_options, requests)
        };
        fit_route(sorted, graph, options, natural_options, requests, candidate, restart)
    };
    let finish = |candidate| fit_paper(sorted, graph, options, requests, candidate);
    let mut candidate = if options.target_aspect_ratio.is_none() && requests.is_empty() {
        let mut best = skeleton::choose(graph, &targets, natural_options, prepare, finish)?;
        space::compact::axes::register(sorted, graph, options, &mut best);
        best
    } else {
        finish(prepare(&route::trial(graph, &targets, natural_options, 0)?, true)?)
    };
    candidate.map.set_legend_content(sorted, options);
    let mut page = svg::page_details(&candidate.map, options.text_size, options.target_aspect_ratio);
    candidate.report.label_fill = page.label_fill(options.target_aspect_ratio);
    let folding = Options { style: Style::Classic, bilingual: false, ..options.clone() };
    if options.target_aspect_ratio.is_none() && requests.is_empty() {
        space::compact::enlarge::pack_sheet(sorted, graph, options, &mut candidate, &mut page);
    }
    if options.fold_tails {
        space::fold::fit(sorted, graph, &folding, &mut candidate, &page);
    }
    label::open_slots(sorted, graph, options, &mut candidate);
    // Keep service cycles fixed after making room for names. Solve
    // walks before style-specific labels can change the clearances.
    space::compact::walking::tighten(sorted, graph, &folding, &mut candidate);
    if options.style == Style::Transit || options.bilingual {
        label::restyle(sorted, graph, options, &mut candidate)?;
    }
    label::finalize_wraps(sorted, graph, options, &mut candidate);
    space::rows::finish(sorted, graph, options, &mut candidate);
    label::uniform(sorted, graph, options, &mut candidate);
    label::polish(sorted, graph, options, &mut candidate);
    candidate.report.empty = quality::measure_empty(&candidate.map, options.text_size);
    space::fold::measure(sorted, graph, &candidate.map, &mut candidate.report);
    let Candidate { mut map, mut report, .. } = candidate;
    if map.continuations.len() != requests.len() {
        return Err(Error::NoLayout.into());
    }
    if let Some(target) = options.target_aspect_ratio {
        let page = svg::page_details(&map, options.text_size, Some(target));
        map.aspect = Some(AspectFit::new(target, svg::fitted_aspect(page.size, target)));
        map.paper_omissions = page.omissions(&map);
        report.label_fill = page.label_fill(Some(target));
        report.paper = Some(quality::Centre::from_graph(sorted, graph).measure(&map, svg::page_size(page.size, Some(target))));
    }
    map.label_coverage = (report.labelled < report.stations)
        .then_some(model::LabelCoverage { labelled: report.labelled, stations: report.stations });

    // All station nodes precede crossing nodes in a graph built from input.
    let mut station_of = Vec::with_capacity(sorted.stations.len());
    for s in &network.stations {
        let index = sorted.stations.binary_search_by(|x| x.id.cmp(&s.id)).ok();
        station_of.push(index.and_then(|i| graph.node_of[i]));
    }
    let line_of = network
        .lines
        .iter()
        .map(|l| sorted.lines.binary_search_by(|x| x.id.cmp(&l.id)).map_err(|_| Error::NoLayout))
        .collect::<Result<_, _>>()?;
    Ok(Layout { map, report, station_of, line_of })
}

fn fit_route(
    sorted: &Network,
    graph: &graph::Graph,
    options: &Options,
    natural_options: &Options,
    requests: &[continuation::Request],
    mut candidate: Candidate,
    restart: bool,
) -> Result<(Candidate, svg::PageDetails), LayoutError> {
    if restart && options.target_aspect_ratio.is_none() && requests.is_empty() {
        let fit = |r: &route::Routed| choose_spacing(sorted, graph, r, options, requests);
        route::refine_hops(graph, &mut candidate, fit);
    }
    if restart && !graph.station_groups.is_empty() && candidate.report.hard_violations != 0 {
        let mut targets = shape::plan(graph, natural_options);
        shape::separate_markers(graph, &mut targets);
        if let Ok(other) = route::trial(graph, &targets, natural_options, 3) {
            candidate.consider(choose_spacing(sorted, graph, &other, natural_options, requests));
        }
    }
    if candidate.report.hard_violations != 0 {
        return Err(LayoutError::Invalid(Box::new(candidate.report)));
    }
    let stop = |id: &str| {
        let index = sorted.stations.binary_search_by(|s| s.id.as_str().cmp(id)).ok()?;
        graph.node_of[index]
    };
    candidate.map.protected_walks = options
        .important_links
        .iter()
        .filter_map(|[a, b]| {
            let [a, b] = [stop(a)?, stop(b)?];
            let pair = [a.min(b), a.max(b)];
            candidate.map.links.iter().any(|&[u, v]| pair == [u.min(v), u.max(v)]).then_some(pair)
        })
        .collect();
    candidate.map.protected_walks.sort_unstable();
    candidate.map.protected_walks.dedup();
    let page = svg::page_details(&candidate.map, options.text_size, None);
    candidate.report.label_fill = page.label_fill(None);
    Ok((candidate, page))
}

fn fit_paper(
    sorted: &Network,
    graph: &graph::Graph,
    options: &Options,
    requests: &[continuation::Request],
    (mut candidate, natural): (Candidate, svg::PageDetails),
) -> Candidate {
    let bend_limit = if options.target_aspect_ratio.is_some() {
        candidate.report.bends.saturating_mul(11) / 10
    } else {
        candidate.report.bends.saturating_add(1)
    };
    let (mut candidate, page) = if let Some(target) = options.target_aspect_ratio {
        candidate.map.set_legend_content(sorted, options);
        space::paper::fit(sorted, graph, options, requests, candidate, target)
    } else {
        (candidate, natural)
    };
    let page = space::compact::tighten(sorted, graph, options, requests, &mut candidate, page, bend_limit);
    space::compact::fit_names(sorted, graph, options, requests, &mut candidate, &page);
    if options.target_aspect_ratio.is_none() && requests.is_empty() && candidate.report.labelled == candidate.report.stations {
        space::compact::separate_tracks(sorted, graph, options, &mut candidate);
        space::compact::compact_intervals(sorted, graph, options, &mut candidate);
        space::compact::enlarge::fit(sorted, graph, options, &mut candidate);
    }
    candidate
}

fn canonical_network(mut network: Network) -> Network {
    network.stations.sort_by(|a, b| a.id.cmp(&b.id));
    network.lines.sort_by(|a, b| a.id.cmp(&b.id));
    for line in &mut network.lines {
        line.paths.sort_by(|a, b| graph::path_order(a, b));
    }
    for link in &mut network.links {
        link.sort();
    }
    network.links.sort();
    network
}

// Keep feedback from a rejected drawing separate from the map we return.
#[derive(Clone)]
struct Candidate {
    map: Map,
    report: quality::Report,
    lost: Vec<usize>,
    crowded: Vec<usize>,
}

impl Candidate {
    fn measure(
        network: &Network,
        graph: &graph::Graph,
        geometry: &route::Routed,
        options: &Options,
        requests: &[continuation::Request],
    ) -> Self {
        let order = order::bundle(graph, geometry);
        let mut mixed = Vec::new();
        let (labels, signs, mut crowded) =
            label::place_with_continuations(network, graph, geometry, &order, options, requests, |n| mixed.push(n));
        let mut map = Map::assemble(network, graph, geometry, &order, labels);
        map.continuations = signs;
        let report = quality::measure_geometry(network, graph, &map, options.text_size);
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
            (r.hard_violations, Reverse(c.map.continuations.len()), Reverse(r.labelled))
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

fn choose_spacing(
    network: &Network,
    graph: &graph::Graph,
    routed: &route::Routed,
    options: &Options,
    requests: &[continuation::Request],
) -> Candidate {
    let measure = |geometry: &route::Routed| Candidate::measure(network, graph, geometry, options, requests);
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

struct Retry {
    route: route::Routed,
    spaced: std::cell::OnceCell<Candidate>,
}

type Retries = [std::cell::OnceCell<Option<Retry>>; 2];

fn finish(
    network: &Network,
    graph: &graph::Graph,
    routed: &route::Routed,
    options: &Options,
    requests: &[continuation::Request],
    retries: &Retries,
) -> Candidate {
    // The topological fallback has long detours and is independent of
    // the targets. Postpone labels until the other starts have failed.
    let expanded = |route: &route::Routed| route.paths.iter().any(|path| path.len() > 3);
    let mut best = (!expanded(routed)).then(|| choose_spacing(network, graph, routed, options, requests));
    for (slot, (spread, seed)) in retries.iter().zip([(5. / 6., 1), (0.75, 7)]) {
        if best.as_ref().is_some_and(|c| {
            let r = &c.report;
            r.hard_violations == 0
                && c.map.continuations.len() == requests.len()
                && r.labelled == r.stations
                && r.bends <= r.hops
                && r.score >= 75.
        }) {
            break;
        }
        let Some(retry) = slot.get_or_init(|| {
            let variant = Options { spread: options.spread * spread, ..options.clone() };
            let targets = shape::plan(graph, &variant);
            let route = route::trial(graph, &targets, &variant, seed).ok()?;
            (!expanded(&route)).then(|| Retry { route, spaced: Default::default() })
        }) else {
            continue;
        };
        if retry.route.paths == routed.paths {
            continue;
        }
        let candidate = retry.spaced.get_or_init(|| choose_spacing(network, graph, &retry.route, options, requests));
        if best.as_ref().is_none_or(|current| candidate.better_than(current)) {
            best = Some(candidate.clone());
        }
    }
    let mut best = match best {
        Some(best) => best,
        None => {
            let targets = shape::plan(graph, options);
            match route::lay_out(graph, &targets, options) {
                Ok(closest) if !expanded(&closest) => choose_spacing(network, graph, &closest, options, requests),
                _ => return choose_spacing(network, graph, routed, options, requests),
            }
        }
    };
    if expanded(routed) && best.report.hard_violations > 0 {
        best.consider(choose_spacing(network, graph, routed, options, requests));
    }
    if best.report.hard_violations == 0 {
        if let Some(open) = route::open_folds(graph, &best.map, false) {
            let revised = Candidate::measure(network, graph, &open, options, requests);
            if revised.report.hard_violations == 0
                && revised.map.continuations.len() >= best.map.continuations.len()
                && revised.report.labelled >= best.report.labelled
                && revised.report.bends <= best.report.bends
                && revised.report.label_flips <= best.report.label_flips
                && revised.lost <= best.lost
            {
                return revised;
            }
        }
    }
    best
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
