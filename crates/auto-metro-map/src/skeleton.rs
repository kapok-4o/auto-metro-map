//! Service priority is a property of the transfers, independent of line colour.
use crate::{graph::Graph, model::Point, route, Candidate, LayoutError, Options};
use std::collections::BTreeMap;

// A walking connection counts once at each end. Never count a crossing
// or count the same stop twice because three services call there.
pub(crate) fn trunks<'a>(stops: impl Iterator<Item = (&'a [usize], bool)>) -> Vec<usize> {
    let mut calls = BTreeMap::<usize, usize>::new();
    for (lines, walk) in stops {
        if walk || lines.len() > 1 {
            for &line in lines {
                *calls.entry(line).or_default() += 1;
            }
        }
    }
    let mut rank: Vec<_> = calls.into_iter().filter(|&(_, n)| n >= 3).collect();
    rank.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    rank.into_iter().map(|(line, _)| line).collect()
}

// A loop can have a tail (or several). Strip those before classifying
// the perimeter in the router, spacing solver and final drawing.
pub(crate) fn peel<K: Copy + Ord>(adj: &mut BTreeMap<K, Vec<K>>) {
    let mut leaves: Vec<_> = adj.iter().filter_map(|(&v, ns)| (ns.len() < 2).then_some(v)).collect();
    while let Some(v) = leaves.pop() {
        for w in adj.remove(&v).unwrap_or_default() {
            if let Some(ns) = adj.get_mut(&w) {
                ns.retain(|&x| x != v);
                if ns.len() == 1 {
                    leaves.push(w);
                }
            }
        }
    }
}

// Measure with names on both drawings. Keeping a straighter trunk at
// the cost of shrinking every label on the page is a poor trade.
pub(crate) fn choose(
    graph: &Graph,
    targets: &[Point],
    options: &Options,
    fit: impl Fn(&route::Routed, bool) -> Result<(Candidate, crate::svg::PageDetails), LayoutError>,
    finish: impl Fn((Candidate, crate::svg::PageDetails)) -> Candidate,
) -> Result<Candidate, LayoutError> {
    let lines = route::trunks(graph);
    let trial = || route::trial(graph, targets, options, 0);
    if lines.len() < 2 {
        return fit(&trial()?, true).map(finish);
    }
    let guided = |local| route::guided(graph, targets, options, route::Plan { lines: &lines, local });
    let Ok(free) = trial() else { return fit(&guided(false)?.0, true).map(finish) };
    let original = match fit(&free, true) {
        Ok(c) => finish(c),
        Err(e) => return guided(false).map_or(Err(e), |(a, _)| fit(&a, true).map(finish)),
    };
    let accept = |(route, frame): &(route::Routed, route::Frame)| {
        if route.paths == free.paths {
            return None;
        }
        // Restarting on another lattice discards the guided corridors.
        // Reject incompatible turns before paying to fit the entire page.
        let restart = graph.local_refinements() || !graph.links.is_empty() || route.paths.iter().any(|p| p.len() > 3);
        let trial = fit(route, restart).ok()?;
        let a = &trial.0.report;
        let b = &original.report;
        if !restart
            && (a.bends_at_interchanges > b.bends_at_interchanges
                || a.bends + a.bends_at_interchanges > b.bends + b.bends_at_interchanges
                || !frame.preserved(route, &trial.0.map))
        {
            return None;
        }
        let candidate = finish(trial);
        (candidate.keeps_frame(&original) && frame.preserved(route, &candidate.map)).then_some(candidate)
    };
    let first = guided(false);
    if let Some(candidate) = first.as_ref().ok().and_then(accept) {
        return Ok(candidate);
    }
    if !graph.links.is_empty() && lines.len() >= 4 && original.report.stations > 80 {
        let retry = guided(true).ok().filter(|(r, _)| !first.as_ref().is_ok_and(|(prev, _)| prev.paths == r.paths));
        if let Some(candidate) = retry.as_ref().and_then(accept) {
            return Ok(candidate);
        }
    }
    Ok(original)
}

impl Candidate {
    fn keeps_frame(&self, free: &Self) -> bool {
        let (a, b) = (&self.report, &free.report);
        if a.labelled != b.labelled {
            return a.labelled > b.labelled;
        }
        // Use name area as a proxy for apparent type size.
        // Give turns at interchanges a second vote.
        a.label_fill >= 0.81 * b.label_fill
            && a.score + 0.5 >= b.score
            && a.horizontal_ratio + 0.03 >= b.horizontal_ratio
            && a.label_flips <= b.label_flips
            && self.longest_walk() <= free.longest_walk().max(2.) + 1e-7
            && crate::space::compact::outside_walks(&self.map) <= crate::space::compact::outside_walks(&free.map)
            && a.ring_error <= b.ring_error + 2.
            && a.bends_at_interchanges <= b.bends_at_interchanges
            && a.bends + a.bends_at_interchanges <= b.bends + b.bends_at_interchanges
            && (a.bends_at_interchanges < b.bends_at_interchanges || a.bends < b.bends || a.score > b.score)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walking_transfers_count_and_ties_use_canonical_order() {
        let rows: &[(&[usize], bool)] =
            &[(&[2, 1, 0], true), (&[1, 2], false), (&[1], true), (&[2], true), (&[0], false), (&[0], true)];
        assert_eq!(trunks(rows.iter().copied()), [1, 2]);
        assert_eq!(trunks(rows.iter().rev().copied()), [1, 2]);
    }

    #[test]
    fn fewer_bends_cannot_buy_smaller_names_or_more_turns_at_transfers() {
        let drawing = |bends, bends_at_interchanges, label_fill| Candidate {
            map: crate::Map::default(),
            report: crate::quality::Report { bends, bends_at_interchanges, label_fill, ..Default::default() },
            lost: vec![],
            crowded: vec![],
        };
        let free = drawing(10, 4, 0.06);
        assert!(drawing(11, 2, 0.06).keeps_frame(&free));
        assert!(!drawing(8, 5, 0.06).keeps_frame(&free));
        assert!(!drawing(8, 2, 0.02).keeps_frame(&free));
    }

    #[test]
    fn a_terminal_branch_does_not_hide_the_ring() {
        let mut adj = BTreeMap::from([(0, vec![1, 2, 3]), (1, vec![0, 2]), (2, vec![0, 1]), (3, vec![0, 4]), (4, vec![3])]);
        peel(&mut adj);
        assert_eq!(adj.keys().copied().collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(adj[&0], [1, 2]);
    }
}
