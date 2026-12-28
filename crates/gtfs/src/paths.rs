use std::collections::{BTreeMap, BTreeSet};

// Ignore patterns below 1/20 (5%) of this route's drawable trips. Occasional
// diversions would otherwise create permanent branches on the map. This also
// bounds the minimum cover search to 20 candidates, even on a very large feed.
const MIN_SHARE_DENOMINATOR: usize = 20;

#[derive(Default)]
pub(crate) struct Patterns {
    counts: BTreeMap<Vec<usize>, usize>,
    total: usize,
}

impl Patterns {
    pub fn add(&mut self, mut path: Vec<usize>) {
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
        *self.counts.entry(path).or_default() += 1;
        self.total += 1;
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

pub(crate) fn cover(patterns: Patterns) -> Vec<Vec<usize>> {
    let mut candidates: Vec<_> = patterns.counts.into_iter().collect();
    let cutoff = patterns.total.div_ceil(MIN_SHARE_DENOMINATOR);
    if !candidates.iter().any(|(_, n)| *n >= cutoff) {
        // If even the most frequent service falls below the threshold, keep
        // the most frequent (then longest) trip as the line's representative.
        return candidates.into_iter().max_by_key(|(p, n)| (*n, p.len())).map(|(p, _)| p).into_iter().collect();
    }
    candidates.retain(|(_, n)| *n >= cutoff);
    if candidates.len() == 1 {
        return candidates.into_iter().map(|(path, _)| path).collect();
    }
    candidates.sort_by(|(a, n), (b, m)| b.len().cmp(&a.len()).then(m.cmp(n)).then(a.cmp(b)));

    // Each undirected hop needs at least one of its serving paths. Hops with
    // the same set of services impose the same constraint, even on long lines.
    let mut hops = BTreeMap::new();
    for (i, (path, _)) in candidates.iter().enumerate() {
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            *hops.entry((a.min(b), a.max(b))).or_insert(0u32) |= 1 << i;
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
