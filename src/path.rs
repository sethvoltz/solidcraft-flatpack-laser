//! Turns contours into lines and arcs, putting back the arcs the mesh broke into short lines.

use crate::geometry::{P2, distance};
use std::f64::consts::{PI, TAU};
use std::fmt::Write;

/// SolidCraft's mesh points can be this far off the circle they stand for, in mm.
const ON_CIRCLE: f64 = 0.005;
/// How well a length must match one of the body's circular edges, in mm.
const SAME_LENGTH: f64 = 0.03;
/// Steps up to this turn are taken for an arc without a matching edge. SolidCraft draws small
/// circles with as few as 4 sides, so coarser steps could be a real polygon.
const FINE_STEP: f64 = 23.0 * PI / 180.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Line(P2),
    Arc(Arc),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Arc {
    pub to: P2,
    pub center: P2,
    pub radius: f64,
    pub anticlockwise: bool,
}

/// Lines and arcs, one after the other. Each arc is well short of half a turn: at half a turn, a
/// radius rounded by 0.00005 mm would move the arc's centre by 0.03 mm.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub start: P2,
    pub segments: Vec<Segment>,
    pub closed: bool,
}

/// What the mesh and the body say about curves.
pub struct Curves<'a> {
    /// How closely the mesh follows curves, in mm.
    pub tolerance: f64,
    /// The length of every circular edge of the body, or none if they are not known.
    pub circular: Option<&'a [f64]>,
}

struct Circle {
    center: P2,
    radius: f64,
}

/// The circle nearest to all the points (Kåsa's least squares), about the first point.
fn nearest_circle(points: &[P2]) -> Option<Circle> {
    let o = points[0];
    let count = points.len() as f64;
    let mean = points.iter().fold([0.0; 2], |m, p| [m[0] + (p[0] - o[0]) / count, m[1] + (p[1] - o[1]) / count]);
    let (mut xx, mut xy, mut yy, mut xz, mut yz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for p in points {
        let (x, y) = (p[0] - o[0] - mean[0], p[1] - o[1] - mean[1]);
        let z = x * x + y * y;
        (xx, xy, yy, xz, yz) = (xx + x * x, xy + x * y, yy + y * y, xz + x * z, yz + y * z);
    }
    let d = 2.0 * (xx * yy - xy * xy);
    if d.abs() < 1e-14 {
        return None;
    }
    let (x, y) = ((xz * yy - yz * xy) / d, (yz * xx - xz * xy) / d);
    let radius = (x * x + y * y + (xx + yy) / count).sqrt();
    Some(Circle { center: [o[0] + mean[0] + x, o[1] + mean[1] + y], radius })
}

/// The signed turn about `c` from `a` to `b`, within half a turn.
fn turn(c: P2, a: P2, b: P2) -> f64 {
    let (a, b) = ([a[0] - c[0], a[1] - c[1]], [b[0] - c[0], b[1] - c[1]]);
    (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1])
}

enum Fit {
    No,
    /// On a circle, but it could be a polygon.
    Maybe,
    /// The circle and the signed turn along it.
    Yes(Circle, f64, bool),
}

/// Whether the points run along a circle. Each step may bulge no more than the mesh tolerance
/// allows, so a square's corners don't become a circle.
fn fit(points: &[P2], curves: &Curves) -> Fit {
    let Some(circle) = nearest_circle(points) else { return Fit::No };
    if points.iter().any(|p| (distance(*p, circle.center) - circle.radius).abs() > ON_CIRCLE) {
        return Fit::No;
    }
    let (mut total, mut largest) = (0.0f64, 0.0f64);
    for w in points.windows(2) {
        let step = turn(circle.center, w[0], w[1]);
        if step == 0.0 || total * step < 0.0 {
            return Fit::No;
        }
        total += step;
        largest = largest.max(step.abs());
    }
    if circle.radius * (1.0 - (largest / 2.0).cos()) > curves.tolerance * 1.05 + ON_CIRCLE / 2.0 {
        return Fit::No;
    }
    let length = circle.radius * total.abs();
    let known = curves.circular.is_some_and(|all| all.iter().any(|l| (l - length).abs() < SAME_LENGTH.min(0.02 * l)));
    if known || largest < FINE_STEP && points.len() > 3 { Fit::Yes(circle, total, known) } else { Fit::Maybe }
}

/// The longest arc from the start of `points`: how many points it takes, its circle and its turn.
/// One that matches an edge of the body comes before a longer one that doesn't.
fn longest_arc(points: &dyn Fn(usize) -> P2, limit: usize, curves: &Curves) -> Option<(usize, Circle, f64)> {
    let mut run: Vec<P2> = (0..limit.min(2)).map(points).collect();
    let mut best: Option<(usize, Circle, f64, bool)> = None;
    while run.len() < limit {
        run.push(points(run.len()));
        match fit(&run, curves) {
            Fit::No => break,
            Fit::Maybe => {}
            Fit::Yes(circle, turn, known) => {
                if known || best.as_ref().is_none_or(|b| !b.3) {
                    best = Some((run.len(), circle, turn, known));
                }
            }
        }
    }
    best.map(|(count, circle, turn, _)| (count, circle, turn))
}

fn add_arc(segments: &mut Vec<Segment>, from: P2, to: P2, circle: &Circle, total: f64) {
    let Circle { center, radius } = *circle;
    if total.abs() > PI * 0.95 {
        let middle = (from[1] - center[1]).atan2(from[0] - center[0]) + total / 2.0;
        let to = [center[0] + radius * middle.cos(), center[1] + radius * middle.sin()];
        segments.push(Segment::Arc(Arc { to, center, radius, anticlockwise: total > 0.0 }));
    }
    segments.push(Segment::Arc(Arc { to, center, radius, anticlockwise: total > 0.0 }));
}

/// The lines and arcs along points. Also gives a place where an arc really begins or ends: the end of
/// the longest one, or the start of one that was still going at the last point.
fn follow(at: &dyn Fn(usize) -> P2, steps: usize, curves: &Curves) -> (Vec<Segment>, usize) {
    let (mut segments, mut i, mut corner, mut longest) = (vec![], 0, 0, 0);
    while i < steps {
        if let Some((count, circle, turn)) = longest_arc(&|k| at(i + k), steps - i + 1, curves) {
            add_arc(&mut segments, at(i), at(i + count - 1), &circle, turn);
            if i + count <= steps && count > longest {
                (corner, longest) = (i + count - 1, count);
            } else if longest == 0 {
                corner = i;
            }
            i += count - 1;
        } else {
            i += 1;
            segments.push(Segment::Line(at(i)));
        }
    }
    (segments, corner)
}

/// The path along points, back to the first one if closed.
pub fn trace(points: &[P2], closed: bool, curves: &Curves) -> Path {
    let n = points.len();
    if !closed {
        return Path { start: points[0], segments: follow(&|i| points[i], n - 1, curves).0, closed };
    }
    let around: Vec<P2> = (0..=n).map(|i| points[i % n]).collect();
    if n >= 4
        && let Fit::Yes(mut circle, total, known) = fit(&around, curves)
        && (total.abs() - TAU).abs() < 1e-6
    {
        if known && let Some(length) = curves.circular.and_then(|all| all.iter().min_by(|a, b| (*a - circle.radius * TAU).abs().total_cmp(&(*b - circle.radius * TAU).abs()))) {
            circle.radius = length / TAU;
        }
        let Circle { center, radius } = circle;
        let up = if total > 0.0 { radius } else { -radius };
        let ends = [[center[0], center[1] + up], [center[0] - radius, center[1]], [center[0], center[1] - up], [center[0] + radius, center[1]]];
        let segments = ends.map(|to| Segment::Arc(Arc { to, center, radius, anticlockwise: total > 0.0 })).to_vec();
        return Path { start: ends[3], segments, closed };
    }
    // Start again from there, so no arc is split where the contour happens to begin.
    let first = follow(&|i| points[i % n], n, curves).1;
    Path { start: points[first % n], segments: follow(&|i| points[(first + i) % n], n, curves).0, closed }
}

impl Path {
    /// The lower left and upper right corners, arcs included.
    pub fn bounds(&self) -> (P2, P2) {
        let (mut low, mut high) = (self.start, self.start);
        let mut add = |p: P2| {
            low = [low[0].min(p[0]), low[1].min(p[1])];
            high = [high[0].max(p[0]), high[1].max(p[1])];
        };
        let mut from = self.start;
        for segment in &self.segments {
            match segment {
                Segment::Line(to) => {
                    add(*to);
                    from = *to;
                }
                Segment::Arc(a) => {
                    add(a.to);
                    let sign = if a.anticlockwise { 1.0 } else { -1.0 };
                    let ahead = |to: P2| (sign * turn(a.center, from, to)).rem_euclid(TAU);
                    for d in [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]] {
                        let p = [a.center[0] + a.radius * d[0], a.center[1] + a.radius * d[1]];
                        if ahead(p) < ahead(a.to) {
                            add(p);
                        }
                    }
                    from = a.to;
                }
            }
        }
        (low, high)
    }

    /// SVG path data, placed by `to_page`, which flips y as SVG's points down.
    pub fn data(&self, to_page: &dyn Fn(P2) -> P2) -> String {
        let point = |p: P2| {
            let [x, y] = to_page(p);
            format!("{} {}", number(x), number(y))
        };
        let mut out = format!("M{}", point(self.start));
        for (i, segment) in self.segments.iter().enumerate() {
            match segment {
                // Z draws a closing line itself.
                Segment::Line(_) if self.closed && i + 1 == self.segments.len() => {}
                Segment::Line(p) => write!(out, "L{}", point(*p)).unwrap(),
                Segment::Arc(a) => {
                    let r = number(a.radius);
                    write!(out, "A{r} {r} 0 0 {} {}", u8::from(!a.anticlockwise), point(a.to)).unwrap();
                }
            }
        }
        if self.closed { out + "Z" } else { out }
    }
}

/// A number to a tenth of a micron, without trailing zeros.
pub fn number(v: f64) -> String {
    let text = format!("{v:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

/// The stretches of a closed contour that don't run along any of `drawn`, each with whether it is
/// the whole contour. Lines a cut already follows would burn twice.
pub fn undrawn(contour: &[P2], drawn: &[&Vec<P2>], tolerance: f64) -> Vec<(Vec<P2>, bool)> {
    let near = (1.2 * tolerance).max(0.02);
    let n = contour.len();
    let mut chains: Vec<Vec<P2>> = vec![];
    let mut whole = true;
    let mut joined = false;
    for i in 0..n {
        let (a, b) = (contour[i], contour[(i + 1) % n]);
        let length = distance(a, b);
        if length < 1e-9 {
            continue;
        }
        let d = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
        // The parts of this edge that are drawn already.
        let mut covered: Vec<(f64, f64)> = vec![];
        for c in drawn {
            for j in 0..c.len() {
                let (p, q) = (c[j], c[(j + 1) % c.len()]);
                if (0..2).any(|k| p[k].min(q[k]) > a[k].max(b[k]) + near || p[k].max(q[k]) < a[k].min(b[k]) - near) {
                    continue;
                }
                let size = distance(p, q);
                if size < 1e-9 {
                    continue;
                }
                let e = [(q[0] - p[0]) / size, (q[1] - p[1]) / size];
                let (sin, cos) = (e[0] * d[1] - e[1] * d[0], e[0] * d[0] + e[1] * d[1]);
                if sin.abs() > 0.3 && size > 3.0 * near && length > 3.0 * near {
                    continue;
                }
                let r = [a[0] - p[0], a[1] - p[1]];
                let (off, along) = (e[0] * r[1] - e[1] * r[0], e[0] * r[0] + e[1] * r[1]);
                // Within `near` of its line, and between its ends.
                let clip = |start: f64, rate: f64, low: f64, high: f64| {
                    if rate.abs() < 1e-12 {
                        return if (low..=high).contains(&start) { (f64::MIN, f64::MAX) } else { (1.0, 0.0) };
                    }
                    let (s, t) = ((low - start) / rate, (high - start) / rate);
                    (s.min(t), s.max(t))
                };
                let (u, v) = (clip(off, sin, -near, near), clip(along, cos, 0.0, size));
                let (from, to) = (u.0.max(v.0).max(0.0), u.1.min(v.1).min(length));
                if to > from {
                    covered.push((from, to));
                }
            }
        }
        covered.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut free, mut at) = (vec![], 0.0);
        for (from, to) in &covered {
            if *from > at + 2.0 * near {
                free.push((at, *from));
            }
            at = f64::max(at, *to);
        }
        if covered.is_empty() || length > at + 2.0 * near {
            free.push((at, length));
        }
        let point = |t: f64| if t <= 0.0 { a } else if t >= length { b } else { [a[0] + d[0] * t, a[1] + d[1] * t] };
        let mut open_end = false;
        for (from, to) in &free {
            if *from <= 0.0 && joined {
                chains.last_mut().unwrap().push(point(*to));
            } else {
                chains.push(vec![point(*from), point(*to)]);
            }
            open_end = *to >= length;
        }
        whole &= free == [(0.0, length)];
        joined = open_end;
    }
    if whole {
        return vec![(contour.to_vec(), true)];
    }
    // Join the last stretch to the first across the contour's start.
    if joined && chains.len() > 1 && chains[0][0] == contour[0] {
        let first = chains.remove(0);
        chains.last_mut().unwrap().extend(&first[1..]);
    }
    chains.into_iter().map(|c| (c, false)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINE: Curves = Curves { tolerance: 0.01, circular: None };

    fn arc(center: P2, r: f64, from: f64, to: f64, steps: usize) -> Vec<P2> {
        (0..=steps)
            .map(|i| {
                let t = (from + (to - from) * i as f64 / steps as f64).to_radians();
                [center[0] + r * t.cos(), center[1] + r * t.sin()]
            })
            .collect()
    }
    fn polygon(r: f64, sides: usize) -> Vec<P2> {
        let mut points = arc([0.0, 0.0], r, 0.0, 360.0, sides);
        points.pop();
        points
    }
    fn data(points: &[P2], curves: &Curves) -> String {
        trace(points, true, curves).data(&|p| p)
    }

    #[test]
    fn a_square_stays_four_lines_though_its_corners_fit_a_circle() {
        assert_eq!(data(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], &FINE), "M0 0L10 0L10 10L0 10Z");
    }

    #[test]
    fn a_coarse_circle_and_a_polygon_are_told_apart_by_the_bodys_edges() {
        // At 0.1 mm SolidCraft draws a 1 mm radius circle as an octagon.
        let circular = [TAU];
        let coarse = Curves { tolerance: 0.1, circular: Some(&circular) };
        assert_eq!(data(&polygon(1.0, 8), &coarse), "M1 0A1 1 0 0 0 0 1A1 1 0 0 0 -1 0A1 1 0 0 0 0 -1A1 1 0 0 0 1 0Z");
        let real = trace(&polygon(1.05, 8), true, &coarse);
        assert!(real.segments.iter().all(|s| matches!(s, Segment::Line(_))) && real.segments.len() == 8, "{real:?}");
        let unknown = trace(&polygon(1.0, 8), true, &Curves { tolerance: 0.1, circular: None });
        assert_eq!(unknown.segments.len(), 8);
    }

    #[test]
    fn a_circle_whose_points_are_a_little_off_is_still_one_circle() {
        let mut points = polygon(45.0, 256);
        for (i, p) in points.iter_mut().enumerate() {
            let k = 1.0 + [0.003, -0.002, 0.0, 0.001][i % 4] / 45.0;
            *p = [p[0] * k, p[1] * k];
        }
        let path = trace(&points, true, &FINE);
        assert_eq!(path.segments.len(), 4);
        let (low, high) = path.bounds();
        assert!((high[0] - low[0] - 90.0).abs() < 0.003 && (high[1] - low[1] - 90.0).abs() < 0.003);
    }

    #[test]
    fn a_slot_becomes_lines_and_half_turns_wherever_the_contour_starts() {
        let mut slot = arc([10.0, 0.0], 3.0, -90.0, 90.0, 40);
        slot.extend(arc([0.0, 0.0], 3.0, 90.0, 270.0, 40));
        for start in 0..slot.len() {
            let mut turned = slot.clone();
            turned.rotate_left(start);
            let path = trace(&turned, true, &FINE);
            let lines = path.segments.iter().filter(|s| matches!(s, Segment::Line(_))).count();
            // Each half turn is written as two arcs, since one half turn could go either way.
            assert_eq!((lines, path.segments.len()), (2, 6), "starting at {start}");
            let (low, high) = path.bounds();
            assert!([low[0] + 3.0, low[1] + 3.0, high[0] - 13.0, high[1] - 3.0].iter().all(|d| d.abs() < 1e-6), "{low:?} {high:?}");
        }
    }

    #[test]
    fn a_hole_run_clockwise_sweeps_the_other_way() {
        let mut points = polygon(2.0, 60);
        assert_eq!(data(&points, &FINE), "M2 0A2 2 0 0 0 0 2A2 2 0 0 0 -2 0A2 2 0 0 0 0 -2A2 2 0 0 0 2 0Z");
        points.reverse();
        assert_eq!(data(&points, &FINE), "M2 0A2 2 0 0 1 0 -2A2 2 0 0 1 -2 0A2 2 0 0 1 0 2A2 2 0 0 1 2 0Z");
    }

    fn lines(contour: &[P2], drawn: &[&Vec<P2>]) -> Vec<String> {
        undrawn(contour, drawn, 0.01).iter().map(|(c, closed)| trace(c, *closed, &FINE).data(&|p| p)).collect()
    }

    #[test]
    fn only_stretches_no_cut_follows_are_left() {
        let part = vec![[0.0, 0.0], [50.0, 0.0], [50.0, 30.0], [0.0, 30.0]];
        // A step along the left edge: only its inner side is left.
        assert_eq!(lines(&[[0.0, 0.0], [5.0, 0.0], [5.0, 30.0], [0.0, 30.0]], &[&part]), ["M5 0L5 30"]);
        assert_eq!(lines(&part, &[&part]), Vec::<String>::new());
        assert_eq!(lines(&[[10.0, 10.0], [20.0, 10.0], [20.0, 20.0]], &[&part]), ["M10 10L20 10L20 20Z"]);
    }

    #[test]
    fn an_edge_partly_along_a_cut_is_split_where_the_cut_leaves() {
        // Two tabs below a 100 mm edge: the edge is only free across their bases.
        let part = vec![
            [0.0, 0.0], [20.0, 0.0], [20.0, -8.0], [30.0, -8.0], [30.0, 0.0], [45.0, 0.0], [45.0, -8.0], [55.0, -8.0], [55.0, 0.0], [100.0, 0.0], [100.0, 60.0], [0.0, 60.0],
        ];
        let recess = [[0.0, 0.0], [100.0, 0.0], [100.0, 20.0], [0.0, 20.0]];
        assert_eq!(lines(&recess, &[&part]), ["M20 0L30 0", "M45 0L55 0", "M100 20L0 20"]);
        // The other way about: a cut along only part of the edge.
        let notch = vec![[30.0, -5.0], [60.0, -5.0], [60.0, 0.0], [30.0, 0.0]];
        assert_eq!(lines(&recess, &[&notch]), ["M60 0L100 0L100 20L0 20L0 0L30 0"]);
    }

    #[test]
    fn numbers_are_short_and_never_minus_zero() {
        assert_eq!([number(-0.00001), number(10.0), number(1.23456), number(0.5)], ["0", "10", "1.2346", "0.5"]);
    }
}
