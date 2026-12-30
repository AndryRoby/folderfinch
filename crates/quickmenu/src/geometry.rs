// Rectangles in pixels of the whole desktop (all monitors, negative coordinates are normal).

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Area {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Area {
    pub const fn fresh(l: i32, t: i32, r: i32, b: i32) -> Area {
        Area { l, t, r, b }
    }
    /// The rectangle between two points (both included), in any order.
    pub fn from_points(a: (i32, i32), b: (i32, i32)) -> Area {
        Area { l: a.0.min(b.0), t: a.1.min(b.1), r: a.0.max(b.0) + 1, b: a.1.max(b.1) + 1 }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn is_void(&self) -> bool {
        self.r <= self.l || self.b <= self.t
    }
    pub fn holds_point(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    /// The intersection; an empty result is always the zero rectangle at (l, t).
    pub fn intersection(self, o: Area) -> Area {
        let v = Area { l: self.l.max(o.l), t: self.t.max(o.t), r: self.r.min(o.r), b: self.b.min(o.b) };
        if v.is_void() {
            Area { l: v.l, t: v.t, r: v.l, b: v.t }
        } else {
            v
        }
    }
    pub fn union(self, o: Area) -> Area {
        if self.is_void() {
            o
        } else if o.is_void() {
            self
        } else {
            Area { l: self.l.min(o.l), t: self.t.min(o.t), r: self.r.max(o.r), b: self.b.max(o.b) }
        }
    }
    pub fn scroll(self, dx: i32, dy: i32) -> Area {
        Area { l: self.l + dx, t: self.t + dy, r: self.r + dx, b: self.b + dy }
    }
    pub fn inflated(self, k: i32) -> Area {
        Area { l: self.l - k, t: self.t - k, r: self.r + k, b: self.b + k }
    }
    pub fn centre(&self) -> (i32, i32) {
        (self.l + self.w() / 2, self.t + self.h() / 2)
    }
    /// Moved so that all of it is inside `o` (if it is larger, the top left corner is kept).
    pub fn moved_inside(self, o: Area) -> Area {
        let dx = (o.r - self.r).min(0).max(o.l - self.l);
        let dy = (o.b - self.b).min(0).max(o.t - self.t);
        self.scroll(dx, dy)
    }
    /// The parts of `self` that are not in `o` (four strips at most).
    pub fn run_loop(self, o: Area) -> Vec<Area> {
        let p = self.intersection(o);
        if p.is_void() {
            return if self.is_void() { vec![] } else { vec![self] };
        }
        [
            Area::fresh(self.l, self.t, self.r, p.t),
            Area::fresh(self.l, p.b, self.r, self.b),
            Area::fresh(self.l, p.t, p.l, p.b),
            Area::fresh(p.r, p.t, self.r, p.b),
        ]
        .into_iter()
        .filter(|x| !x.is_void())
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let a = Area::from_points((10, 20), (5, 3));
        assert_eq!(a, Area::fresh(5, 3, 11, 21));
        assert!(a.intersection(Area::fresh(50, 50, 60, 60)).is_void());
        assert_eq!(Area::fresh(-50, 0, -10, 10).moved_inside(Area::fresh(0, 0, 100, 100)), Area::fresh(0, 0, 40, 10));
    }

    #[test]
    fn a_difference_covers_exactly() {
        let (a, b) = (Area::fresh(0, 0, 10, 8), Area::fresh(3, 2, 14, 5));
        let v = a.run_loop(b);
        for y in -1..12 {
            for x in -1..16 {
                let has = a.holds_point(x, y) && !b.holds_point(x, y);
                assert_eq!(v.iter().filter(|o| o.holds_point(x, y)).count(), has as usize);
            }
        }
    }
}
