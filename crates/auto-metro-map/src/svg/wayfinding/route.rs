//! One edge per continuous painted path. Only original course endpoints
//! identify junctions. Intersecting strokes do not imply a connection.
use super::*;
use std::collections::{BTreeMap, VecDeque};

pub(super) type Vertex = [u64; 2];

#[derive(Clone, Copy)]
pub(super) struct Piece {
    pub a: Point,
    pub b: Point,
    pub start: f64,
    pub len: f64,
    pub sag: f64,
}

pub(in crate::svg) fn printed(x: f64) -> f64 {
    hundredths(x) as f64 / 100.
}

pub(in crate::svg) struct Trace {
    ends: [Vertex; 2],
    pen: Point,
    middle: Option<Point>,
    len: f64,
    pieces: Vec<Piece>,
}

impl Trace {
    pub(in crate::svg) fn new(points: &[Point], start: Point) -> Self {
        Self {
            ends: [points[0], points[points.len() - 1]].map(key),
            pen: start.map(printed),
            middle: None,
            len: 0.,
            pieces: Vec::new(),
        }
    }

    fn push(&mut self, b: Point, len: f64, sag: f64) {
        if len > 0. {
            self.pieces.push(Piece { a: self.pen, b, start: self.len, len, sag });
            self.len += len;
        }
        self.pen = b;
    }

    // Bend::append supplies a midpoint and endpoint per A command. Recover
    // the SVG minor arc from the rounded endpoints, radius and sweep. Use
    // the exact length for travel and padded chords for clearance.
    pub(in crate::svg) fn record(&mut self, p: Point, r: f64) {
        let b = p.map(printed);
        let a = self.pen;
        let chord = distance(a, b);
        if r == 0. {
            self.push(b, chord, 0.);
            return;
        }
        let Some(mid) = self.middle.take() else {
            self.middle = Some(p);
            return;
        };
        if chord == 0. {
            return;
        }
        let radius = printed(r).max(chord / 2.);
        let h = ((radius - chord / 2.) * (radius + chord / 2.)).sqrt();
        let theta = 2. * crate::math::atan2(chord / 2., h);
        let n = (theta * 6.).ceil().max(1.) as usize;
        let axis = direction(a, b);
        let normal = right(axis);
        let sign = dot(delta(mid, a), normal).signum();
        let len = theta * radius / n as f64;
        let half_sin = crate::math::sin_cos(theta / (4. * n as f64)).0;
        let sag = 2. * radius * half_sin * half_sin;
        for i in 1..=n {
            let t = theta * (i as f64 / n as f64 - 0.5);
            let (sin, cos) = crate::math::sin_cos(t);
            let q = along(along(a, axis, chord / 2. + radius * sin), normal, sign * (radius * cos - h));
            self.push(if i == n { b } else { q }, len, sag);
        }
    }

    pub(in crate::svg) fn rails(&self, out: &mut Vec<Rail>, lines: &[usize], radius: f64) {
        for p in &self.pieces {
            out.extend(lines.iter().map(|&line| Rail { a: p.a, b: p.b, line, radius: radius + p.sag }));
        }
    }

    pub(in crate::svg) fn finish(self, routes: &mut Vec<Route>, lines: &[usize]) {
        for &i in lines {
            routes.resize_with(routes.len().max(i + 1), Route::default);
            let route = &mut routes[i];
            let nodes = self.ends.map(|v| {
                let n = route.nodes.len();
                *route.nodes.entry(v).or_insert(n)
            });
            route.adjacent.resize_with(route.nodes.len(), Vec::new);
            let [a, b] = nodes;
            route.adjacent[a].push((b, self.len));
            route.adjacent[b].push((a, self.len));
            route.edges.push(Edge { nodes, members: lines.to_vec(), len: self.len, pieces: self.pieces.clone() });
        }
    }
}

pub(super) struct Edge {
    pub members: Vec<usize>,
    nodes: [usize; 2],
    pub len: f64,
    pub pieces: Vec<Piece>,
}

#[derive(Default)]
pub(in crate::svg) struct Route {
    nodes: BTreeMap<Vertex, usize>,
    pub(super) edges: Vec<Edge>,
    terminals: Vec<usize>,
    adjacent: Vec<Vec<(usize, f64)>>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Site {
    pub edge: usize,
    pub offset: f64,
}

pub(super) struct Coverage {
    ends: Vec<f64>,
    sites: Vec<Site>,
}

impl Coverage {
    // Combine single-source results without another graph traversal.
    pub(super) fn combine(&mut self, base: &Self, extra: &Self) {
        for ((end, &a), &b) in self.ends.iter_mut().zip(&base.ends).zip(&extra.ends) {
            *end = a.min(b);
        }
        self.sites.clear();
        self.sites.extend_from_slice(&base.sites);
        let site = extra.sites[0];
        self.sites.insert(self.sites.partition_point(|s| s.offset < site.offset), site);
    }
}

impl Route {
    pub(in crate::svg) fn terminal(&mut self, v: Vertex) {
        if let Some(&node) = self.nodes.get(&v) {
            self.terminals.push(node);
        }
    }

    pub(super) fn length(&self) -> f64 {
        self.edges.iter().map(|e| e.len).sum()
    }

    pub(super) fn coverage(&self, sites: &[Site]) -> Coverage {
        let mut ends = vec![f64::INFINITY; self.nodes.len()];
        let mut queue = VecDeque::new();
        for &node in &self.terminals {
            ends[node] = 0.;
            queue.push_back(node);
        }
        for site in sites {
            let edge = &self.edges[site.edge];
            for (node, d) in edge.nodes.into_iter().zip([site.offset, edge.len - site.offset]) {
                if d < ends[node] {
                    ends[node] = d;
                    queue.push_back(node);
                }
            }
        }
        while let Some(node) = queue.pop_front() {
            for &(next, d) in &self.adjacent[node] {
                if ends[node] + d < ends[next] {
                    ends[next] = ends[node] + d;
                    queue.push_back(next);
                }
            }
        }
        let mut sites = sites.to_vec();
        sites.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        Coverage { ends, sites }
    }

    pub(super) fn nearest(&self, c: &Coverage, at: Site) -> f64 {
        let e = &self.edges[at.edge];
        let [a, b] = e.nodes.map(|n| c.ends[n]);
        c.sites
            .iter()
            .filter(|s| s.edge == at.edge)
            .map(|s| (s.offset - at.offset).abs())
            .fold((a + at.offset).min(b + e.len - at.offset), f64::min)
    }

    // On each interval with no interior source the two distance functions
    // have slopes +1 and -1. Their intersection gives the continuous maximum.
    pub(super) fn worst(&self, c: &Coverage) -> f64 {
        let (unserved, worst, _) = self.loss(c);
        if unserved > 0. {
            f64::INFINITY
        } else {
            worst
        }
    }

    // Length without a sign, maximum finite distance and integral of
    // distance. The last breaks ties when several gaps share the maximum.
    pub(super) fn loss(&self, c: &Coverage) -> (f64, f64, f64) {
        let (mut unserved, mut worst, mut area) = (0., 0_f64, 0.);
        for (i, e) in self.edges.iter().enumerate() {
            let [mut left, right] = e.nodes.map(|n| c.ends[n]);
            if !left.is_finite() {
                unserved += e.len;
                continue;
            }
            let mut prev = 0.;
            for (offset, d) in c.sites.iter().filter(|s| s.edge == i).map(|s| (s.offset, 0.)).chain([(e.len, right)]) {
                let peak = (left + d + offset - prev) / 2.;
                worst = worst.max(peak);
                area += peak * peak - (left * left + d * d) / 2.;
                left = d;
                prev = offset;
            }
        }
        (unserved, worst, area)
    }
}
