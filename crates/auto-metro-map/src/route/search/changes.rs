//! Track local grid edits during a single search stage.
use super::{Cell, Drawing};

#[derive(Clone, Copy, Default)]
struct Area {
    lo: Cell,
    hi: Cell,
}

impl Area {
    fn include(&mut self, p: Cell) {
        for (i, x) in p.into_iter().enumerate() {
            self.lo[i] = self.lo[i].min(x);
            self.hi[i] = self.hi[i].max(x);
        }
    }

    // Wrap two-cell buckets. Aliases can invalidate extra sites only.
    fn buckets(self, k: usize) -> impl Iterator<Item = usize> {
        let lo = self.lo[k] >> 1;
        (lo..=(self.hi[k] >> 1).min(lo + 31)).map(|i| (i & 31) as usize)
    }
}

pub(super) struct Changes {
    revision: usize,
    edits: [[usize; 32]; 32],
    sites: Vec<(Area, usize)>,
    partners: Vec<Vec<usize>>,
}

impl Changes {
    pub(super) fn new(d: &Drawing) -> Self {
        let mut partners = vec![vec![]; d.at.len()];
        for &[a, b] in &d.mesh.walks {
            partners[a].push(b);
            partners[b].push(a);
        }
        Self { revision: 1, edits: [[0; 32]; 32], sites: vec![Default::default(); d.at.len()], partners }
    }

    pub(super) fn reset(&mut self) {
        self.sites.fill(Default::default());
    }

    // Cover all folds and walks, including their far endpoints. An
    // edit to a remote exit touches that endpoint even if the adjoining
    // chain merely changes its bend.
    fn area(&self, d: &Drawing, v: usize, r: i32) -> Area {
        let mut area = Area { lo: d.at[v].map(|x| x - r), hi: d.at[v].map(|x| x + r) };
        for end in &d.mesh.junctions[v].ends {
            area.include(d.at[end.far]);
        }
        for &w in &self.partners[v] {
            area.include(d.at[w]);
        }
        area
    }

    pub(super) fn refresh(&mut self, d: &Drawing, v: usize, r: i32) -> bool {
        let (area, seen) = self.sites[v];
        if seen != 0 && !area.buckets(0).any(|x| area.buckets(1).any(|y| self.edits[x][y] > seen)) {
            return false;
        }
        self.sites[v] = (self.area(d, v, r), self.revision);
        true
    }

    pub(super) fn mark(&mut self, d: &Drawing, v: usize, other: Cell) {
        let mut area = self.area(d, v, 0);
        area.include(other);
        self.revision += 1;
        for x in area.buckets(0) {
            for y in area.buckets(1) {
                self.edits[x][y] = self.revision;
            }
        }
    }
}

#[test]
fn moves_invalidate_old_and_new_crossings_and_remote_exits() {
    use super::super::{rotation, Graph, Mesh};
    use crate::graph::{Edge, Node};
    let targets = [[0., 0.], [5., 0.], [5., 4.], [6., 4.], [19., 19.], [20., 19.], [12., 1.], [12., 3.]];
    let mut g = Graph::default();
    for (i, &at) in targets.iter().enumerate() {
        g.nodes.push(Node { at, station: Some(i), lines: vec![i / 2] });
    }
    for i in 0..4 {
        g.edges.push(Edge { ends: [2 * i, 2 * i + 1], lines: vec![i] });
    }
    let adj = rotation(&g, &targets).unwrap();
    let mut mesh = Mesh::new(&g, &targets, &adj, &[], 1.);
    mesh.targets.copy_from_slice(&targets);
    let d = Drawing::new(&mesh, 1.);
    let mut edits = Changes::new(&d);
    for v in [0, 2, 4, 6] {
        assert!(edits.refresh(&d, v, 2));
        assert!(!edits.refresh(&d, v, 2));
    }
    edits.mark(&d, 2, [12, 0]);
    assert!(edits.refresh(&d, 0, 2));
    assert!(edits.refresh(&d, 2, 2));
    assert!(!edits.refresh(&d, 4, 2));
    assert!(edits.refresh(&d, 6, 2));
    edits.reset();
    assert!(edits.refresh(&d, 4, 3));
}
