// SPDX-License-Identifier: MIT OR Apache-2.0
//! Exact geometry on a whole-number grid, for the operations that must never be wrong about which
//! side of a plane something is on.
//!
//! Points come in as whole numbers of at most [`REACH`]; planes through three of them have whole
//! coefficients, and the point where three planes meet is a fraction with whole parts. Every
//! number then fits 256 bits (the bounds are worked out beside each step), so the sign of any
//! point against any plane is known for certain. A test in floating point with its error bound
//! goes first and settles nearly all of them.

use glam::DVec3;

/// The largest coordinate on the grid.
pub const REACH: f64 = (1 << 25) as f64;

/// A whole number of 256 bits, in two's complement, the lowest word first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wide([u64; 4]);

impl Wide {
    pub const ZERO: Wide = Wide([0; 4]);

    pub fn new(v: i128) -> Wide {
        let fill = if v < 0 { u64::MAX } else { 0 };
        Wide([v as u64, (v >> 64) as u64, fill, fill])
    }

    pub fn add(self, o: Wide) -> Wide {
        let mut out = [0; 4];
        let mut carry = 0u128;
        for i in 0..4 {
            let sum = self.0[i] as u128 + o.0[i] as u128 + carry;
            out[i] = sum as u64;
            carry = sum >> 64;
        }
        Wide(out)
    }

    pub fn neg(self) -> Wide {
        Wide(self.0.map(|w| !w)).add(Wide([1, 0, 0, 0]))
    }

    /// The product, as long as it fits.
    pub fn mul(self, o: Wide) -> Wide {
        let mut out = [0u64; 4];
        for i in 0..4 {
            let mut carry = 0u128;
            for j in 0..4 - i {
                let sum = self.0[i] as u128 * o.0[j] as u128 + out[i + j] as u128 + carry;
                out[i + j] = sum as u64;
                carry = sum >> 64;
            }
        }
        Wide(out)
    }

    pub fn sign(self) -> i32 {
        if self.0[3] >> 63 == 1 {
            -1
        } else {
            i32::from(self != Wide::ZERO)
        }
    }

    pub fn to_f64(self) -> f64 {
        if self.sign() < 0 {
            return -self.neg().to_f64();
        }
        self.0
            .iter()
            .rev()
            .fold(0.0, |v, w| v * 18_446_744_073_709_551_616.0 + *w as f64)
    }
}

/// A point of the grid.
pub type Cell = [i64; 3];

/// The plane `n · p + d = 0`. `n` stays under 2^53 and `d` under 2^80.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plane {
    n: [i64; 3],
    d: i128,
}

fn cross(a: Cell, b: Cell) -> Cell {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn less(a: Cell, b: Cell) -> Cell {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

impl Plane {
    /// The plane at `p` that faces along `n`.
    fn at(n: Cell, p: Cell) -> Plane {
        let d = (0..3).map(|i| n[i] as i128 * p[i] as i128).sum::<i128>();
        Plane { n, d: -d }
    }

    /// Through three points, facing where they turn counter-clockwise. None if they are in line.
    pub fn through(a: Cell, b: Cell, c: Cell) -> Option<Plane> {
        // Differences stay under 2^26, so each product stays under 2^52.
        let n = cross(less(b, a), less(c, a));
        (n != [0; 3]).then(|| Plane::at(n, a))
    }

    /// A plane that holds the line from `a` to `b` and cuts this one there, facing its left.
    pub fn along(&self, a: Cell, b: Cell) -> Plane {
        let i = self.widest();
        let mut up = [0; 3];
        up[i] = if self.n[i] < 0 { -1 } else { 1 };
        Plane::at(cross(up, less(b, a)), a)
    }

    /// The axis it faces the most.
    pub fn widest(&self) -> usize {
        let n = self.n.map(i64::abs);
        if n[0] >= n[1] && n[0] >= n[2] {
            0
        } else if n[1] >= n[2] {
            1
        } else {
            2
        }
    }

    pub fn flipped(&self) -> Plane {
        Plane {
            n: self.n.map(|v| -v),
            d: -self.d,
        }
    }

    pub fn normal(&self) -> DVec3 {
        DVec3::from_array(self.n.map(|v| v as f64))
    }

    /// The side a point of the grid is on.
    pub fn side_of_cell(&self, p: Cell) -> i32 {
        let v = (0..3)
            .map(|i| self.n[i] as i128 * p[i] as i128)
            .sum::<i128>()
            + self.d;
        v.signum() as i32
    }

    /// The side a point is on: 1 where the plane faces, -1 behind it, 0 on it.
    pub fn side(&self, p: &Point) -> i32 {
        let terms = [
            self.n[0] as f64 * p.near.x,
            self.n[1] as f64 * p.near.y,
            self.n[2] as f64 * p.near.z,
            self.d as f64,
        ];
        let v: f64 = terms.iter().sum();
        // `near` is right to a few units in its last place and so is every step here.
        if v.abs() > terms.iter().map(|t| t.abs()).sum::<f64>() * 1e-14 {
            return if v > 0.0 { 1 } else { -1 };
        }
        // Under 2^242 each, so the sum fits.
        let mut v = Wide::new(self.d).mul(p.w);
        for i in 0..3 {
            v = v.add(Wide::new(self.n[i] as i128).mul(p.at[i]));
        }
        v.sign()
    }
}

/// A point where three planes meet: `at / w`, with `w` above 0.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    at: [Wide; 3],
    w: Wide,
    /// The planes that meet here.
    planes: [Plane; 3],
    /// Where it is, as near as floating point says it.
    pub near: DVec3,
}

/// `a·b − c·d`, of numbers under 2^53 and 2^80: under 2^134 may not fit i128, so it is wide.
fn minor(a: i128, b: i128, c: i128, d: i128) -> Wide {
    let (a, b, c, d) = (Wide::new(a), Wide::new(b), Wide::new(c), Wide::new(d));
    a.mul(b).add(c.mul(d).neg())
}

/// The determinant of three rows; under 2^189 with one column of `d`s.
fn det(a: [i128; 3], b: [i128; 3], c: [i128; 3]) -> Wide {
    let x = Wide::new(a[0]).mul(minor(b[1], c[2], b[2], c[1]));
    let y = Wide::new(a[1]).mul(minor(b[2], c[0], b[0], c[2]));
    let z = Wide::new(a[2]).mul(minor(b[0], c[1], b[1], c[0]));
    x.add(y).add(z)
}

impl Point {
    /// A point of the grid.
    pub fn on_grid(p: Cell) -> Point {
        let axis = |i: usize| {
            let mut n = [0; 3];
            n[i] = 1;
            Plane {
                n,
                d: -(p[i] as i128),
            }
        };
        Point {
            at: p.map(|v| Wide::new(v as i128)),
            w: Wide::new(1),
            planes: [axis(0), axis(1), axis(2)],
            near: DVec3::from_array(p.map(|v| v as f64)),
        }
    }

    /// Where three planes meet. None if they do not meet in one point.
    pub fn meet(a: &Plane, b: &Plane, c: &Plane) -> Option<Point> {
        let row = |p: &Plane, skip: usize| {
            let mut r = p.n.map(|v| v as i128);
            if skip < 3 {
                r[skip] = -p.d;
            }
            r
        };
        let solve = |i: usize| det(row(a, i), row(b, i), row(c, i));
        let mut w = solve(3);
        let mut at = [solve(0), solve(1), solve(2)];
        if w.sign() == 0 {
            return None;
        }
        if w.sign() < 0 {
            w = w.neg();
            at = at.map(Wide::neg);
        }
        let near = DVec3::from_array(at.map(|v| v.to_f64())) / w.to_f64();
        Some(Point {
            at,
            w,
            planes: [*a, *b, *c],
            near,
        })
    }

    /// Whether both are the same point.
    pub fn same(&self, o: &Point) -> bool {
        self.planes.iter().all(|p| p.side(o) == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_numbers_add_up() {
        let a = Wide::new(i128::MAX);
        let b = Wide::new(-3);
        assert_eq!(a.add(a.neg()), Wide::ZERO);
        assert_eq!(a.mul(b).sign(), -1);
        assert_eq!(a.mul(b).neg(), a.add(a).add(a));
        let square = a.mul(a).to_f64();
        assert!((square / (i128::MAX as f64).powi(2) - 1.0).abs() < 1e-12);
        assert_eq!(Wide::new(-7).mul(Wide::new(-6)), Wide::new(42));
    }

    #[test]
    fn the_farthest_corners_still_fit() {
        let r = REACH as i64;
        let far = |x: i64, y: i64, z: i64| [x * r, y * r, z * r];
        let one = |p: Cell| [p[0] - 1, p[1], p[2] + 1];
        let a = Plane::through(far(-1, -1, -1), far(1, 1, -1), one(far(1, -1, 1))).unwrap();
        let b = Plane::through(far(1, -1, -1), far(-1, 1, -1), one(far(1, 1, 0))).unwrap();
        let c = Plane::through(far(-1, 1, 1), far(1, 1, 1), one(far(1, -1, -1))).unwrap();
        let p = Point::meet(&a, &b, &c).unwrap();
        for q in [&a, &b, &c] {
            assert_eq!(q.side(&p), 0);
            assert_eq!(q.flipped().side(&p), 0);
        }
        // One step of the grid to a side is a different side.
        let near = p.near.round();
        let cell = [near.x as i64, near.y as i64, near.z as i64 + 1];
        let up = Plane::at([0, 0, 1], cell);
        assert_eq!(up.side(&p), -1);
        assert!(p.same(&Point::meet(&c, &a, &b).unwrap()));
        assert!(!p.same(&Point::on_grid(cell)));
    }

    #[test]
    fn a_grid_point_is_where_it_says() {
        let p = Point::on_grid([3, -4, 5]);
        let a = Plane::through([0, 0, 5], [1, 0, 5], [0, 1, 5]).unwrap();
        assert_eq!(a.side(&p), 0);
        assert_eq!(a.side(&Point::on_grid([0, 0, 6])), 1);
        assert_eq!(a.side_of_cell([0, 0, 4]), -1);
        assert!(Plane::through([0; 3], [1; 3], [2; 3]).is_none());
        let left = a.along([0, 0, 5], [1, 0, 5]);
        assert_eq!(left.side_of_cell([0, 1, 9]), 1);
    }
}
