//! Writes contours as SVG paths, putting back the arcs the mesh broke into short lines.

use crate::geometry::{P2, from_line};
use std::fmt::Write;

/// A mesh point this close to a circle is on it, in mm.
const ON_CIRCLE: f64 = 2e-4;

#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Line(P2),
    /// To a point, around a centre; anticlockwise when the last field is true.
    Arc(P2, P2, bool),
}

struct Circle {
    center: P2,
    radius: f64,
    anticlockwise: bool,
}

fn circle(a: P2, b: P2, c: P2) -> Option<Circle> {
    let (bx, by, cx, cy) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
    let d = 2.0 * (bx * cy - by * cx);
    if d.abs() < 1e-12 {
        return None;
    }
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    let (x, y) = ((cy * b2 - by * c2) / d, (bx * c2 - cx * b2) / d);
    Some(Circle { center: [a[0] + x, a[1] + y], radius: x.hypot(y), anticlockwise: d > 0.0 })
}

/// Whether every point is on the circle, in order, and each step bulges no more than the mesh
/// tolerance allows. The last check keeps, say, a square's corners from becoming a circle.
fn fits(points: &[P2], circle: &Circle, bulge: f64) -> bool {
    let from = |p: P2| [p[0] - circle.center[0], p[1] - circle.center[1]];
    points.iter().all(|p| (from(*p)[0].hypot(from(*p)[1]) - circle.radius).abs() < ON_CIRCLE)
        && points.windows(2).all(|w| {
            let (a, b) = (from(w[0]), from(w[1]));
            let turn = (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]);
            (turn > 0.0) == circle.anticlockwise && circle.radius * (1.0 - (turn / 2.0).cos()) <= bulge
        })
}

fn fit(points: &[P2], bulge: f64) -> Option<Circle> {
    let circle = circle(points[0], points[points.len() / 2], points[points.len() - 1])?;
    fits(points, &circle, bulge).then_some(circle)
}

/// The start point and segments of a closed contour. `tolerance` is the mesh's.
pub fn trace(contour: &[P2], tolerance: f64) -> (P2, Vec<Segment>) {
    let n = contour.len();
    // A curve's facets stay within the tolerance; the margin allows for how the mesh rounds it.
    let bulge = tolerance * 1.5;
    let at = |i: usize| contour[i % n];
    let run = |start: usize, count: usize| (start..start + count).map(at).collect::<Vec<_>>();

    // A whole circle: two half turns, since one SVG arc can't end where it starts.
    if n >= 6
        && let Some(c) = circle(at(0), at(n / 3), at(2 * n / 3))
        && fits(&run(0, n + 1), &c, bulge)
    {
        let start = [c.center[0] + c.radius, c.center[1]];
        let half = [c.center[0] - c.radius, c.center[1]];
        return (start, vec![Segment::Arc(half, c.center, c.anticlockwise), Segment::Arc(start, c.center, c.anticlockwise)]);
    }

    // The longest arc from `start`, as its number of points. Four at least: any three fit a circle.
    let longest = |start: usize, limit: usize| {
        let mut best = None;
        let mut count = 4;
        while count <= limit {
            match fit(&run(start, count), bulge) {
                Some(c) => best = Some((count, c)),
                None => break,
            }
            count += 1;
        }
        best
    };
    // Start at a corner, so no arc is split where the contour happens to begin.
    let first = (0..n).find(|i| fit(&run(i + n - 2, 4), bulge).is_none() && fit(&run(i + n - 1, 4), bulge).is_none()).unwrap_or(0);

    let mut segments = vec![];
    let mut i = 0;
    while i < n {
        if let Some((count, c)) = longest(first + i, n - i + 1) {
            let (from, to) = (at(first + i), at(first + i + count - 1));
            // Split past a half turn so no reader has to pick between the two possible arcs.
            let angle = |p: P2| (p[1] - c.center[1]).atan2(p[0] - c.center[0]);
            let full = std::f64::consts::TAU;
            let sweep = if c.anticlockwise { (angle(to) - angle(from)).rem_euclid(full) } else { -(angle(from) - angle(to)).rem_euclid(full) };
            if sweep.abs() > std::f64::consts::PI * 0.99 {
                let middle = angle(from) + sweep / 2.0;
                let p = [c.center[0] + c.radius * middle.cos(), c.center[1] + c.radius * middle.sin()];
                segments.push(Segment::Arc(p, c.center, c.anticlockwise));
            }
            segments.push(Segment::Arc(to, c.center, c.anticlockwise));
            i += count - 1;
        } else {
            i += 1;
            segments.push(Segment::Line(at(first + i)));
        }
    }
    (at(first), segments)
}

/// A number to a tenth of a micron, without trailing zeros.
pub fn number(v: f64) -> String {
    let text = format!("{v:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

/// SVG path data for a contour, placed by `to_page`, which flips y as SVG's points down.
pub fn data(contour: &[P2], tolerance: f64, to_page: &dyn Fn(P2) -> P2) -> String {
    let (start, segments) = trace(contour, tolerance);
    let point = |p: P2| {
        let [x, y] = to_page(p);
        format!("{} {}", number(x), number(y))
    };
    let mut out = format!("M{}", point(start));
    let last = segments.len() - 1;
    for (i, segment) in segments.iter().enumerate() {
        match segment {
            // Z draws a closing line itself.
            Segment::Line(_) if i == last => {}
            Segment::Line(p) => write!(out, "L{}", point(*p)).unwrap(),
            Segment::Arc(p, center, anticlockwise) => {
                let r = number((p[0] - center[0]).hypot(p[1] - center[1]));
                write!(out, "A{r} {r} 0 0 {} {}", u8::from(!anticlockwise), point(*p)).unwrap();
            }
        }
    }
    out + "Z"
}

/// Path data for a contour as a line to follow, without the stretches that run along a cut, which
/// would burn the same line twice. Empty when all of it does.
pub fn score(contour: &[P2], cuts: &[&Vec<P2>], tolerance: f64, to_page: &dyn Fn(P2) -> P2) -> String {
    let (start, segments) = trace(contour, tolerance);
    let is_cut = |p: P2| cuts.iter().any(|c| (0..c.len()).any(|i| from_line(p, c[i], c[(i + 1) % c.len()]) < 2.0 * tolerance));
    let mut from = start;
    let mut kept = vec![];
    for segment in segments {
        let (to, middle) = match &segment {
            Segment::Line(p) => (*p, [(from[0] + p[0]) / 2.0, (from[1] + p[1]) / 2.0]),
            Segment::Arc(p, c, anticlockwise) => {
                let angle = |q: P2| (q[1] - c[1]).atan2(q[0] - c[0]);
                let full = std::f64::consts::TAU;
                let turn = if *anticlockwise { (angle(*p) - angle(from)).rem_euclid(full) } else { -(angle(from) - angle(*p)).rem_euclid(full) };
                let (t, r) = (angle(from) + turn / 2.0, (p[0] - c[0]).hypot(p[1] - c[1]));
                (*p, [c[0] + r * t.cos(), c[1] + r * t.sin()])
            }
        };
        if !(is_cut(from) && is_cut(middle) && is_cut(to)) {
            kept.push((from, segment));
        }
        from = to;
    }
    let point = |p: P2| {
        let [x, y] = to_page(p);
        format!("{} {}", number(x), number(y))
    };
    let mut out = String::new();
    let mut pen = None;
    for (from, segment) in &kept {
        if pen != Some(*from) {
            write!(out, "M{}", point(*from)).unwrap();
        }
        pen = Some(match segment {
            Segment::Line(p) => {
                write!(out, "L{}", point(*p)).unwrap();
                *p
            }
            Segment::Arc(p, c, anticlockwise) => {
                let r = number((p[0] - c[0]).hypot(p[1] - c[1]));
                write!(out, "A{r} {r} 0 0 {} {}", u8::from(!anticlockwise), point(*p)).unwrap();
                *p
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arc(center: P2, r: f64, from: f64, to: f64, steps: usize) -> Vec<P2> {
        (0..=steps)
            .map(|i| {
                let t = (from + (to - from) * i as f64 / steps as f64).to_radians();
                [center[0] + r * t.cos(), center[1] + r * t.sin()]
            })
            .collect()
    }
    fn plain(p: P2) -> P2 {
        p
    }

    #[test]
    fn a_square_stays_four_lines_though_its_corners_fit_a_circle() {
        assert_eq!(data(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], 0.01, &plain), "M0 0L10 0L10 10L0 10Z");
    }

    #[test]
    fn a_hexagon_stays_six_lines() {
        assert_eq!(trace(&arc([0.0, 0.0], 5.0, 0.0, 300.0, 5), 0.01).1.len(), 6);
        assert!(trace(&arc([0.0, 0.0], 5.0, 0.0, 300.0, 5), 0.01).1.iter().all(|s| matches!(s, Segment::Line(_))));
    }

    #[test]
    fn a_slot_becomes_lines_and_half_turns_wherever_the_contour_starts() {
        let mut slot = arc([10.0, 0.0], 3.0, -90.0, 90.0, 40);
        slot.extend(arc([0.0, 0.0], 3.0, 90.0, 270.0, 40));
        for start in 0..slot.len() {
            let mut turned = slot.clone();
            turned.rotate_left(start);
            let segments = trace(&turned, 0.01).1;
            let lines = segments.iter().filter(|s| matches!(s, Segment::Line(_))).count();
            // Each half turn is written as two arcs, since one half turn could go either way.
            assert_eq!((lines, segments.len()), (2, 6), "starting at {start}");
        }
    }

    #[test]
    fn a_hole_run_clockwise_sweeps_the_other_way() {
        let mut points = arc([5.0, 5.0], 2.0, 0.0, 360.0, 60);
        points.pop();
        assert_eq!(data(&points, 0.01, &plain), "M7 5A2 2 0 0 0 3 5A2 2 0 0 0 7 5Z");
        points.reverse();
        assert_eq!(data(&points, 0.01, &plain), "M7 5A2 2 0 0 1 3 5A2 2 0 0 1 7 5Z");
    }

    #[test]
    fn a_score_line_leaves_out_what_a_cut_already_follows() {
        let part = vec![[0.0, 0.0], [50.0, 0.0], [50.0, 30.0], [0.0, 30.0]];
        // A step along the left edge: only its inner side is scored.
        let step = [[0.0, 0.0], [5.0, 0.0], [5.0, 30.0], [0.0, 30.0]];
        assert_eq!(score(&step, &[&part], 0.01, &plain), "M5 0L5 30");
        assert_eq!(score(&part, &[&part], 0.01, &plain), "");
        let inside = [[10.0, 10.0], [20.0, 10.0], [20.0, 20.0]];
        assert_eq!(score(&inside, &[&part], 0.01, &plain), "M10 10L20 10L20 20L10 10");
    }

    #[test]
    fn numbers_are_short_and_never_minus_zero() {
        assert_eq!([number(-0.00001), number(10.0), number(1.23456), number(0.5)], ["0", "10", "1.2346", "0.5"]);
    }
}
