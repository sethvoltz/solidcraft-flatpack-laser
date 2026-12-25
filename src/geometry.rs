//! Turns the mesh of a finished solid into what a laser needs: a flat cut profile and the areas to
//! engrave. Works on the mesh alone, so it doesn't matter which sketches or features made the part.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use std::collections::{HashMap, HashSet};

pub type P3 = [f64; 3];
pub type P2 = [f64; 2];
pub type Contour = Vec<P2>;
/// An outer contour followed by its holes.
pub type Shape = Vec<Contour>;

/// Heights closer than this are the same face, in mm.
const SAME_HEIGHT: f64 = 1e-3;
/// Normals whose dot product is within this of 1 are parallel.
const PARALLEL: f64 = 1e-7;
/// The share of the profile that must be one flat face for a part to count as flat.
const FLAT_SHARE: f64 = 0.5;

pub struct Mesh {
    pub positions: Vec<P3>,
    pub triangles: Vec<[usize; 3]>,
}

/// A part laid flat, engraved side up. The y axis points up and the lower left corner is 0, 0.
#[derive(Debug, Clone)]
pub struct FlatPart {
    pub cut: Vec<Shape>,
    pub engrave: Vec<Shape>,
    pub thickness: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, PartialEq)]
pub enum Problem {
    NotFlat,
    EngravedOnBothSides,
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn scale(a: P3, k: f64) -> P3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn unit(a: P3) -> Option<(P3, f64)> {
    let length = dot(a, a).sqrt();
    (length > 1e-12).then(|| (scale(a, 1.0 / length), length))
}

pub fn contour_area(c: &[P2]) -> f64 {
    (0..c.len())
        .map(|i| {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            a[0] * b[1] - a[1] * b[0]
        })
        .sum::<f64>()
        / 2.0
}
fn shape_area(shape: &Shape) -> f64 {
    let mut areas = shape.iter().map(|c| contour_area(c).abs());
    areas.next().unwrap_or(0.0) - areas.sum::<f64>()
}
fn area(shapes: &[Shape]) -> f64 {
    shapes.iter().map(shape_area).sum()
}

/// Lay a body flat. `ignore_back` engraves only the side with more engraving instead of refusing
/// a part that has recesses on both. `tolerance` is how closely the mesh follows curves, in mm.
pub fn flatten(mesh: &Mesh, tolerance: f64, ignore_back: bool) -> Result<FlatPart, Problem> {
    let facets: Vec<(P3, f64)> = mesh
        .triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.positions[i]);
            unit(cross(sub(b, a), sub(c, a))).map_or(([0.0; 3], 0.0), |(n, twice)| (n, twice / 2.0))
        })
        .collect();

    // The thinnest direction with a flat face covering most of the profile is the sheet's.
    let mut directions: Vec<(f64, P3)> = flat_directions(&facets)
        .into_iter()
        .map(|n| {
            let (low, high) = extent(mesh, n);
            (high - low, n)
        })
        .filter(|(thickness, _)| *thickness > SAME_HEIGHT)
        .collect();
    directions.sort_by(|a, b| a.0.total_cmp(&b.0));

    for (thickness, n) in directions {
        let front = View::new(mesh, &facets, n);
        let back = View::new(mesh, &facets, scale(n, -1.0));
        let whole = area(&front.profile);
        if front.face_area.max(back.face_area) < FLAT_SHARE * whole {
            continue;
        }
        let (front_engraving, back_engraving) = (front.engraving(tolerance), back.engraving(tolerance));
        let (a, b) = (area(&front_engraving), area(&back_engraving));
        if a > 0.0 && b > 0.0 && !ignore_back {
            return Err(Problem::EngravedOnBothSides);
        }
        let (view, engrave) = if a > b || (a == b && faces_viewer(n)) { (front, front_engraving) } else { (back, back_engraving) };
        let smooth = |shapes: Vec<Shape>| -> Vec<Shape> {
            shapes.into_iter().map(|s| s.into_iter().map(|c| through_points(&c, &view.wall, tolerance)).collect()).collect()
        };
        return Ok(place(smooth(view.profile), smooth(engrave), thickness));
    }
    Err(Problem::NotFlat)
}

/// Whether a direction is the one you would naturally look at: from above, the front or the right.
fn faces_viewer(n: P3) -> bool {
    [n[2], -n[1], n[0]].into_iter().find(|v| v.abs() > 1e-6).is_some_and(|v| v > 0.0)
}

/// The directions of the largest flat areas, opposite faces counted together.
fn flat_directions(facets: &[(P3, f64)]) -> Vec<P3> {
    let mut buckets: HashMap<[i64; 3], (f64, f64, P3)> = HashMap::new();
    for &(n, a) in facets.iter().filter(|f| f.1 > 0.0) {
        let n = if faces_viewer(n) { n } else { scale(n, -1.0) };
        let bucket = buckets.entry(n.map(|v| (v * 1e4).round() as i64)).or_insert((0.0, 0.0, n));
        bucket.0 += a;
        // The largest triangle gives the most accurate normal.
        if a > bucket.1 {
            (bucket.1, bucket.2) = (a, n);
        }
    }
    let mut found: Vec<_> = buckets.into_values().collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal)));
    found.truncate(24);
    found.into_iter().map(|f| f.2).collect()
}

fn extent(mesh: &Mesh, n: P3) -> (f64, f64) {
    mesh.positions.iter().map(|p| dot(*p, n)).fold((f64::MAX, f64::MIN), |(low, high), h| (low.min(h), high.max(h)))
}

/// The part seen from the side its normal points to.
struct View {
    /// The mesh points on walls that run straight away from the viewer, as seen. The outline follows
    /// those walls; points on a rounded edge can be close to it without being on it.
    wall: Vec<P2>,
    /// The widest outline: everything the part covers, less what goes right through.
    profile: Vec<Shape>,
    /// The flat face nearest the viewer, and its area.
    face: Vec<Shape>,
    face_area: f64,
    /// Flat faces below it that look the same way.
    floors: Vec<Shape>,
}

impl View {
    fn new(mesh: &Mesh, facets: &[(P3, f64)], n: P3) -> Self {
        let up = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] };
        let up = unit(sub(up, scale(n, dot(up, n)))).map_or(up, |u| u.0);
        let right = cross(up, n);
        let flat: Vec<P2> = mesh.positions.iter().map(|p| [dot(*p, right), dot(*p, up)]).collect();
        let heights: Vec<f64> = mesh.positions.iter().map(|p| dot(*p, n)).collect();
        let top = heights.iter().copied().fold(f64::MIN, f64::max);

        let (mut all, mut face, mut floors) = (vec![], vec![], vec![]);
        let mut face_area = 0.0;
        let mut wall = HashSet::new();
        for (t, (normal, facet_area)) in mesh.triangles.iter().zip(facets) {
            if *facet_area > 0.0 && dot(*normal, n).abs() < 1e-6 {
                wall.extend(t);
            }
            let mut triangle: Contour = t.iter().map(|i| flat[*i]).collect();
            let signed = contour_area(&triangle);
            if signed.abs() < 1e-12 {
                continue;
            }
            if signed < 0.0 {
                triangle.reverse();
            }
            if dot(*normal, n) > 1.0 - PARALLEL {
                if t.iter().all(|i| top - heights[*i] < SAME_HEIGHT) {
                    face.push(triangle.clone());
                    face_area += facet_area;
                } else {
                    floors.push(triangle.clone());
                }
            }
            all.push(triangle);
        }
        let wall = wall.into_iter().map(|i: usize| flat[i]).collect();
        View { wall, profile: union(&all), face: union(&face), face_area, floors: union(&floors) }
    }

    /// The recessed areas: every flat floor below the face, and every recess of any shape that
    /// doesn't reach an edge. A chamfer or rounded edge always reaches one, so it isn't engraved.
    fn engraving(&self, tolerance: f64) -> Vec<Shape> {
        let floors = overlay(&self.floors, &self.face, OverlayRule::Difference);
        let edges: HashSet<[i64; 2]> = self.profile.iter().flatten().flatten().map(|p| grid(*p)).collect();
        let on_edge = |p: P2| {
            let [x, y] = grid(p);
            (-1..=1).any(|i| (-1..=1).any(|j| edges.contains(&[x + i, y + j])))
        };
        let enclosed: Vec<Shape> = overlay(&self.profile, &self.face, OverlayRule::Difference)
            .into_iter()
            .filter(|shape| !shape.iter().flatten().any(|p| on_edge(*p)))
            .collect();
        let mut found = overlay(&floors, &enclosed, OverlayRule::Union);
        found.retain(|shape| {
            let length: f64 = shape.iter().map(|c| perimeter(c)).sum();
            shape_area(shape) > tolerance * length
        });
        found
    }
}

/// Redraw a contour through the wall points it passes. The two edges of a curved wall are often
/// broken at different points, so their combined outline has corners where facets cross, slightly
/// off the curve. The walls' own points are always on it.
fn through_points(contour: &[P2], wall: &[P2], tolerance: f64) -> Contour {
    let near = tolerance * 1.5;
    let n = contour.len();
    let (low, high) = contour.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(l, h), p| {
        ([l[0].min(p[0]), l[1].min(p[1])], [h[0].max(p[0]), h[1].max(p[1])])
    });
    // Each point with its place along the contour, and whether it is a wall point.
    let mut along: Vec<(f64, P2, bool)> = contour.iter().enumerate().map(|(i, p)| (i as f64, *p, false)).collect();
    let mut seen = HashSet::new();
    for &p in wall {
        if (0..2).any(|k| p[k] < low[k] - near || p[k] > high[k] + near) || !seen.insert(grid(p)) {
            continue;
        }
        let closest = (0..n)
            .map(|i| {
                let (a, b) = (contour[i], contour[(i + 1) % n]);
                let d = [b[0] - a[0], b[1] - a[1]];
                let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
                (distance(p, [a[0] + d[0] * t, a[1] + d[1] * t]), i as f64 + t)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((d, at)) = closest
            && d <= near
        {
            along.push((at % n as f64, p, true));
        }
    }
    along.sort_by(|a, b| a.0.total_cmp(&b.0));

    // Drop the contour's own points, unless a corner would go with them.
    let Some(first) = along.iter().position(|p| p.2) else { return contour.to_vec() };
    along.rotate_left(first);
    let mut out: Vec<(P2, bool)> = vec![];
    for i in 0..along.len() {
        let (_, p, real) = along[i];
        let next = along.iter().cycle().skip(i + 1).take(along.len()).find(|q| q.2).map_or(p, |q| q.1);
        let last = out.last().map_or(p, |q| q.0);
        if real || from_line(p, last, next) > near {
            out.push((p, real));
        }
    }
    let mut out: Contour = out.into_iter().map(|p| p.0).collect();
    out.dedup_by(|a, b| distance(*a, *b) < 1e-4);

    // Points in the middle of a straight edge add nothing.
    let mut i = 0;
    while out.len() > 3 && i < out.len() {
        let m = out.len();
        if from_line(out[i], out[(i + m - 1) % m], out[(i + 1) % m]) < 1e-5 {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

/// The distance from a point to the segment between two others.
pub fn from_line(p: P2, a: P2, b: P2) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let squared = d[0] * d[0] + d[1] * d[1];
    let t = if squared > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / squared).clamp(0.0, 1.0) } else { 0.0 };
    distance(p, [a[0] + d[0] * t, a[1] + d[1] * t])
}

fn grid(p: P2) -> [i64; 2] {
    p.map(|v| (v * 1e4).round() as i64)
}
fn perimeter(c: &[P2]) -> f64 {
    (0..c.len()).map(|i| distance(c[i], c[(i + 1) % c.len()])).sum()
}
fn distance(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn union(contours: &[Contour]) -> Vec<Shape> {
    if contours.is_empty() {
        return vec![];
    }
    let none: Vec<Contour> = vec![];
    contours.overlay_as::<i64>(&none, OverlayRule::Subject, FillRule::NonZero)
}
fn overlay(a: &Vec<Shape>, b: &Vec<Shape>, rule: OverlayRule) -> Vec<Shape> {
    if a.is_empty() && b.is_empty() {
        return vec![];
    }
    a.overlay_as::<i64>(b, rule, FillRule::NonZero)
}

/// Turn a skewed part square to the sheet and move its corner to 0, 0.
fn place(mut cut: Vec<Shape>, mut engrave: Vec<Shape>, thickness: f64) -> FlatPart {
    let angle = skew(&cut);
    let (sin, cos) = (-angle).sin_cos();
    let points = |shapes: &mut Vec<Shape>, f: &dyn Fn(P2) -> P2| {
        for p in shapes.iter_mut().flatten().flatten() {
            *p = f(*p);
        }
    };
    if angle != 0.0 {
        let turn = |p: P2| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos];
        points(&mut cut, &turn);
        points(&mut engrave, &turn);
    }
    let (low, high) = bounds(&cut);
    let shift = |p: P2| [p[0] - low[0], p[1] - low[1]];
    points(&mut cut, &shift);
    points(&mut engrave, &shift);
    FlatPart { cut, engrave, thickness, width: high[0] - low[0], height: high[1] - low[1] }
}

fn bounds(shapes: &[Shape]) -> (P2, P2) {
    shapes.iter().flatten().flatten().fold(([f64::MAX; 2], [f64::MIN; 2]), |(low, high), p| {
        ([low[0].min(p[0]), low[1].min(p[1])], [high[0].max(p[0]), high[1].max(p[1])])
    })
}

/// How far the longest straight edge is from horizontal or vertical, within 45 degrees. 0 when an
/// edge about as long is already square, or when no edge is long enough to go by.
fn skew(cut: &[Shape]) -> f64 {
    let (low, high) = bounds(cut);
    let edges: Vec<(f64, f64)> = cut
        .iter()
        .flatten()
        .flat_map(|c| (0..c.len()).map(move |i| (c[i], c[(i + 1) % c.len()])))
        .map(|(a, b)| {
            let quarter = std::f64::consts::FRAC_PI_2;
            let angle = (b[1] - a[1]).atan2(b[0] - a[0]);
            (distance(a, b), angle - (angle / quarter).round() * quarter)
        })
        .collect();
    let Some(&(longest, angle)) = edges.iter().max_by(|a, b| a.0.total_cmp(&b.0)) else { return 0.0 };
    let square = edges.iter().any(|e| e.1.abs() < 1e-6 && e.0 > longest / 2.0);
    if square || longest < 0.1 * distance(low, high) { 0.0 } else { angle }
}
