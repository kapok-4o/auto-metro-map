use super::*;

pub(super) type Cell = [i32; 2];

pub(super) fn delta(a: Cell, b: Cell) -> Cell {
    [b[0] - a[0], b[1] - a[1]]
}
pub(super) fn point(a: Cell) -> Point {
    a.map(f64::from)
}
pub(super) fn length(a: Cell, b: Cell) -> f64 {
    let [x, y] = delta(a, b).map(i32::abs);
    f64::from(x.max(y)) + (SQRT_2 - 1.) * f64::from(x.min(y))
}
pub(super) fn direction(a: Cell, b: Cell) -> u8 {
    let [x, y] = delta(a, b);
    [[5, 4, 3], [6, 0, 2], [7, 0, 1]][(x.signum() + 1) as usize][(y.signum() + 1) as usize]
}

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct Path {
    pub(super) ends: [Cell; 2],
    pub(super) bend: Cell,
    pub(super) dirs: [u8; 2],
}

impl Path {
    pub(super) fn new(a: Cell, b: Cell, side: usize, diagonal: bool) -> Self {
        let [x, y] = delta(a, b);
        let d = x.abs().min(y.abs());
        let mut bend = if diagonal {
            [a[0] + x.signum() * d, a[1] + y.signum() * d]
        } else {
            [b[0] - x.signum() * d, b[1] - y.signum() * d]
        };
        let [p, q] = if side == 0 { [a, b] } else { [b, a] };
        if bend == p {
            bend = q;
        }
        Self { ends: [p, q], bend, dirs: [direction(p, bend), direction(q, if bend == q { p } else { bend })] }
    }

    // At a common vertex the first runs may meet. Their directions
    // are checked at the vertex. Any later contact is forbidden.
    #[inline(always)]
    pub(super) fn beyond(self, i: usize, other: Self, j: usize) -> bool {
        // Each bend stays strictly inside the adjacent 45 degree sector.
        // First rays two sectors apart cannot meet again. Even adjacent
        // rays need two bends before their paths can meet.
        let separation = gap(self.dirs[i], other.dirs[j]);
        if separation > 1 || (separation == 1 && !(self.turns() && other.turns())) {
            return false;
        }
        let (a, b) = (self.ends[i], self.ends[1 - i]);
        let d = other.ends[1 - j];
        let (m, n) = (if self.turns() { self.bend } else { b }, if other.turns() { other.bend } else { d });
        self.turns() && intersects(m, b, a, n)
            || other.turns() && intersects(a, m, n, d)
            || self.turns() && other.turns() && intersects(m, b, n, d)
    }

    pub(super) fn turns(self) -> bool {
        self.bend != self.ends[1]
    }

    #[inline(always)]
    pub(super) fn hits(self, other: Self) -> bool {
        let [a, b] = self.ends;
        let [c, d] = other.ends;
        if separated(a, b, c, d) {
            return false;
        }
        let (m, n) = (self.bend, other.bend);
        intersects(a, m, c, n)
            || other.turns() && intersects(a, m, n, d)
            || self.turns() && (intersects(m, b, c, n) || other.turns() && intersects(m, b, n, d))
    }
}

#[inline(always)]
pub(super) fn separated(a: Cell, b: Cell, c: Cell, d: Cell) -> bool {
    (0..2).any(|k| a[k].max(b[k]) < c[k].min(d[k]) || c[k].max(d[k]) < a[k].min(b[k]))
}

fn cross(a: Cell, b: Cell, c: Cell) -> i64 {
    let [x, y] = delta(a, b).map(i64::from);
    let [u, v] = delta(a, c).map(i64::from);
    x * v - y * u
}

#[inline]
pub(super) fn intersects(a: Cell, b: Cell, c: Cell, d: Cell) -> bool {
    if separated(a, b, c, d) {
        return false;
    }
    let straddles = |p, q, r, s| {
        let first = cross(p, q, r);
        let last = cross(p, q, s);
        first == 0 || last == 0 || (first < 0) != (last < 0)
    };
    // The box test already checked the normal of each axis-aligned run.
    (a[0] == b[0] || a[1] == b[1] || straddles(a, b, c, d)) && (c[0] == d[0] || c[1] == d[1] || straddles(c, d, a, b))
}

pub(super) fn gap(a: u8, b: u8) -> u8 {
    let d = a.abs_diff(b);
    d.min(8 - d)
}
