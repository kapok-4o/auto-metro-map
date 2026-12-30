use std::collections::{BTreeMap, BTreeSet};

// The 5% cutoff keeps occasional diversions off the default map and limits
// the minimum cover search to 20 candidates, even when keeping branches.
const MIN_SHARE_DENOMINATOR: u128 = 20;

// A route can sum a u32 departure count for every trip indexed by usize.
#[derive(Default)]
pub(crate) struct Patterns {
    counts: BTreeMap<Vec<usize>, u128>,
    total: u128,
}

impl Patterns {
    pub fn add(&mut self, mut path: Vec<usize>, weight: u32) {
        if path.len() < 2 {
            return;
        }
        if path.first() == path.last() {
            path.pop();
            let mut reverse: Vec<_> = path.iter().rev().copied().collect();
            rotate_loop(&mut path);
            rotate_loop(&mut reverse);
            path = path.min(reverse);
            path.push(path[0]);
        } else if path.iter().rev().lt(path.iter()) {
            path.reverse();
        }
        *self.counts.entry(path).or_default() += u128::from(weight);
        self.total += u128::from(weight);
    }
}

// A loop may visit its lowest-numbered station more than once. Compare
// rotations in linear time: when two starts match for k stops, the losing
// start and its next k offsets all lose to the corresponding winning offsets.
fn rotate_loop(path: &mut [usize]) {
    let n = path.len();
    let (mut a, mut b, mut k) = (0, 1, 0);
    while a < n && b < n && k < n {
        let x = path[(a + k) % n];
        let y = path[(b + k) % n];
        if x == y {
            k += 1;
            continue;
        }
        if x > y {
            a += k + 1;
        } else {
            b += k + 1;
        }
        if a == b {
            b += 1;
        }
        k = 0;
    }
    path.rotate_left(a.min(b));
}

pub(crate) fn cover(patterns: Patterns, keep_branches: bool) -> Vec<Vec<usize>> {
    let cutoff = patterns.total.div_ceil(MIN_SHARE_DENOMINATOR);
    let (candidates, mut rare): (Vec<_>, Vec<_>) = patterns.counts.into_iter().partition(|(_, n)| *n >= cutoff);
    let mut paths = if candidates.is_empty() {
        // If even the most frequent service falls below the threshold, keep
        // the most frequent (then longest) trip as the line's representative.
        let Some((i, _)) = rare.iter().enumerate().max_by_key(|(_, (p, n))| (*n, p.len())) else {
            return Vec::new();
        };
        vec![rare.swap_remove(i).0]
    } else {
        minimum_cover(candidates)
    };
    if !keep_branches || rare.is_empty() {
        return paths;
    }

    // Track hops separately from the search mask so any number of rare
    // paths can extend the original cover.
    rare.sort_unstable_by(|(a, n), (b, m)| m.cmp(n).then(b.len().cmp(&a.len())).then_with(|| a.cmp(b)));
    let mut covered: BTreeSet<_> = paths.iter().flat_map(|p| undirected_hops(p)).collect();
    for (path, _) in rare {
        let before = covered.len();
        covered.extend(undirected_hops(&path));
        if covered.len() > before {
            paths.push(path);
        }
    }
    paths
}

fn undirected_hops(path: &[usize]) -> impl Iterator<Item = (usize, usize)> + '_ {
    path.windows(2).map(|pair| (pair[0].min(pair[1]), pair[0].max(pair[1])))
}

fn minimum_cover(mut candidates: Vec<(Vec<usize>, u128)>) -> Vec<Vec<usize>> {
    if candidates.len() == 1 {
        return candidates.into_iter().map(|(path, _)| path).collect();
    }
    candidates.sort_by(|(a, n), (b, m)| b.len().cmp(&a.len()).then(m.cmp(n)).then(a.cmp(b)));

    // Each undirected hop needs at least one of its serving paths. Hops with
    // the same set of services impose the same constraint, even on long lines.
    let mut hops = BTreeMap::new();
    for (i, (path, _)) in candidates.iter().enumerate() {
        for hop in undirected_hops(path) {
            *hops.entry(hop).or_insert(0u32) |= 1 << i;
        }
    }
    if let Some(ring) = ring(&hops) {
        return vec![ring];
    }
    let mut needs: Vec<_> = hops.into_values().collect::<BTreeSet<_>>().into_iter().collect();
    needs.sort_by_key(|mask| mask.count_ones());
    let mut best = (1 << candidates.len()) - 1;
    search(&needs, 0, best, &mut best);
    candidates.into_iter().enumerate().filter_map(|(i, (p, _))| (best & (1 << i) != 0).then_some(p)).collect()
}

// Some timetables split a loop at a terminus. Join the parts only if
// following the observed hops closes one cycle with no branches or gaps.
fn ring(hops: &BTreeMap<(usize, usize), u32>) -> Option<Vec<usize>> {
    let mut neighbours = BTreeMap::<usize, Vec<usize>>::new();
    for &(a, b) in hops.keys() {
        neighbours.entry(a).or_default().push(b);
        neighbours.entry(b).or_default().push(a);
    }
    if neighbours.values().any(|adjacent| adjacent.len() != 2) {
        return None;
    }
    let &start = neighbours.keys().next()?;
    let mut path = vec![start];
    let (mut previous, mut current) = (start, start);
    for _ in 0..hops.len() {
        let adjacent = neighbours.get(&current)?;
        let next = if adjacent[0] == previous { adjacent[1] } else { adjacent[0] };
        path.push(next);
        if next == start {
            return (path.len() == hops.len() + 1).then_some(path);
        }
        (previous, current) = (current, next);
    }
    None
}

// Branch on a missing hop. Exclude each choice from subsequent siblings so a
// solution containing several of those paths is visited only once.
fn search(needs: &[u32], chosen: u32, mut available: u32, best: &mut u32) {
    let Some(&missing) = needs.iter().find(|&&choices| choices & chosen == 0) else {
        if chosen.count_ones() < best.count_ones()
            || (chosen.count_ones() == best.count_ones() && chosen.reverse_bits() > best.reverse_bits())
        {
            *best = chosen;
        }
        return;
    };
    if chosen.count_ones() >= best.count_ones() {
        return;
    }
    let mut choices = missing & available;
    while choices != 0 {
        let bit = 1 << choices.trailing_zeros();
        available &= !bit;
        choices &= !bit;
        search(needs, chosen | bit, available, best);
    }
}

#[cfg(test)]
mod tests {
    use super::{cover, Patterns};
    use std::cmp::Reverse;
    use std::collections::{BTreeMap, BTreeSet};

    type Trip = (Vec<usize>, u32);

    fn run(trips: &[Trip]) -> Vec<Vec<usize>> {
        let mut patterns = Patterns::default();
        for (path, weight) in trips {
            patterns.add(path.clone(), *weight);
        }
        cover(patterns, false)
    }

    fn hops<'a>(paths: impl Iterator<Item = &'a Vec<usize>>) -> BTreeSet<[usize; 2]> {
        paths
            .flat_map(|p| p.windows(2))
            .map(|pair| {
                let mut edge = [pair[0], pair[1]];
                edge.sort();
                edge
            })
            .collect()
    }

    fn subsets<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
        let mut sets = vec![Vec::new()];
        for item in items {
            for i in 0..sets.len() {
                let mut next = sets[i].clone();
                next.push(item.clone());
                sets.push(next);
            }
        }
        sets
    }

    // All input trips here are open, so the smaller endpoint fixes the
    // direction. Count both directions together before applying the 5% rule.
    fn minimum_subset(trips: &[Trip]) -> Vec<Vec<usize>> {
        let mut counts = BTreeMap::<_, u32>::new();
        for (mut path, weight) in trips.iter().cloned() {
            assert_ne!(path.first(), path.last());
            if path.first() > path.last() {
                path.reverse();
            }
            *counts.entry(path).or_default() += weight;
        }
        let total: u32 = counts.values().sum();
        let mut candidates: Vec<_> = counts
            .iter()
            .filter(|&(_, &count)| 20 * count >= total)
            .map(|(path, &count)| (Reverse(path.len()), Reverse(count), path))
            .collect();
        candidates.sort_unstable();
        let required = hops(candidates.iter().map(|c| c.2));
        // Check every subset without pruning. Break ties by comparing the
        // ranked trips in each cover, starting with its most preferred trip.
        let best = subsets(&candidates)
            .into_iter()
            .filter(|set| hops(set.iter().map(|c| c.2)) == required)
            .min_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)))
            .unwrap();
        best.into_iter().map(|(_, _, path)| path.clone()).collect()
    }

    fn check_orders(trips: &[Trip], expected: &[Vec<usize>]) {
        let required = hops(expected.iter());
        let mut order = trips.to_vec();
        let mut seed = 0x5eed_u32;
        for pass in 0..4 {
            if pass != 0 {
                for i in (1..order.len()).rev() {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    order.swap(i, seed as usize % (i + 1));
                }
            }
            let actual = run(&order);
            assert_eq!(hops(actual.iter()), required, "trips: {order:?}, cover: {actual:?}");
            assert_eq!(actual.len(), expected.len(), "trips: {order:?}, cover: {actual:?}");
            assert_eq!(actual, expected, "trips: {order:?}");
        }
    }

    #[test]
    fn overlapping_services_match_exhaustive_covers() {
        // Every pair of termini via a hub. Even the full set has no forced
        // choice, and many different subsets cover all five spokes.
        let spokes: Vec<_> = (0..5).flat_map(|a| (a + 1..5).map(move |b| (vec![a, 5, b], 1))).collect();
        // A shared trunk, short turns, a reverse trip and a rare diversion.
        let trunk = [
            (vec![1, 2, 3, 4, 5], 12),
            (vec![0, 1, 2, 3], 5),
            (vec![3, 4, 5, 6], 5),
            (vec![0, 1, 2, 7], 4),
            (vec![8, 4, 3, 2, 7], 4),
            (vec![6, 5, 4, 8], 4),
            (vec![2, 3, 4], 3),
            (vec![7, 2, 3], 1),
            (vec![3, 2, 7], 1),
            (vec![4, 9], 1),
        ];
        // Smallest timetables first, so a failure reports a minimal reproducer.
        let mut tables = subsets(&spokes);
        tables.extend(subsets(&trunk));
        tables.sort_by_key(Vec::len);
        for trips in tables {
            check_orders(&trips, &minimum_subset(&trips));
        }
    }

    #[test]
    fn split_ring_cover() {
        let mut trips = vec![(vec![0, 1, 2], 10), (vec![0, 3, 2], 10)];
        let parts = minimum_subset(&trips);
        assert_eq!(parts.len(), 2, "{trips:?}");
        let ring = [vec![0, 1, 2, 3, 0]];
        assert_eq!(hops(ring.iter()), hops(parts.iter()), "{trips:?}");
        check_orders(&trips, &ring);

        // Only a retained spur prevents joining the two halves.
        trips.push((vec![2, 4], 1));
        check_orders(&trips, &ring);
        trips[2].1 = 2;
        check_orders(&trips, &minimum_subset(&trips));

        // Degree two everywhere is insufficient for two disconnected rings.
        let separate = [(vec![0, 1, 2], 1), (vec![0, 2], 1), (vec![3, 4, 5], 1), (vec![3, 5], 1)];
        check_orders(&separate, &minimum_subset(&separate));
    }

    #[test]
    fn equal_size_covers_prefer_length_then_frequency_then_station_order() {
        let line = [(vec![0, 1, 2], 4), (vec![2, 3, 4], 4), (vec![1, 2, 3, 4], 1)];
        check_orders(&line, &[vec![1, 2, 3, 4], vec![0, 1, 2]]);

        // Any two trips cover all three arms.
        let mut arms = [(vec![0, 1, 2], 3), (vec![0, 1, 3], 4), (vec![2, 1, 3], 4)];
        check_orders(&arms, &[vec![0, 1, 3], vec![2, 1, 3]]);
        arms[0].1 = 4;
        check_orders(&arms, &[vec![0, 1, 2], vec![0, 1, 3]]);
    }

    #[test]
    fn below_cutoff_the_longest_of_the_most_frequent_trips_represents_the_route() {
        // At exactly 5%, all twenty services have a unique hop and must stay.
        let mut trips = vec![(vec![0, 21, 22], 2)];
        trips.extend((2..21).map(|i| (vec![i, 21], 2)));
        let all: Vec<_> = trips.iter().map(|(p, _)| p.clone()).collect();
        check_orders(&trips, &all);

        // One longer trip puts even the most frequent services below 5%.
        trips.push((vec![1, 21, 22, 23], 1));
        check_orders(&trips, &[vec![0, 21, 22]]);
    }
}
