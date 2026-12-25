//! Turns the mesh of a finished solid into what a laser needs: a flat cut profile and the areas to
//! engrave. Works on the mesh alone, so it doesn't matter which sketches or features made the part.
//! Where a part could be read more than one way, it reports a [`Problem`] and never guesses.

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
/// Facets whose normals' dot product is over this, about 40 degrees, belong to one smooth surface.
const SMOOTH: f64 = 0.766;
/// The share of the profile that must be flat or engraved, on both sides, for a part to be flat.
const FLAT_SHARE: f64 = 0.5;
/// Overlay leaves slivers a few microns wide. Anything narrower than twice this isn't a recess.
/// Fixed, not tied to the mesh tolerance: fine engraving must survive a coarse mesh.
const SLIVER: f64 = 0.0025;
/// A part is only taken to lie another way if it is at most this much thicker that way.
const OTHER_WAY: f64 = 3.0;
/// A recess deeper than both of these is a tray or a bracket, not engraving.
const DEEP_SHARE: f64 = 0.7;
const DEEP: f64 = 3.0;

pub struct Mesh {
    pub positions: Vec<P3>,
    pub triangles: Vec<[usize; 3]>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum BothSides {
    #[default]
    Stop,
    /// Engrave the side that faces up, or to the front or right on a standing part.
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Choices {
    pub both_sides: BothSides,
    /// Leave out what a laser can't make, where the default is to stop.
    pub allow_unmakeable: bool,
    /// The sheet's thickness, for a part that could lie more than one way.
    pub thickness: Option<f64>,
}

/// A part laid flat, engraved side up, with y up.
#[derive(Debug, Clone)]
pub struct FlatPart {
    pub cut: Vec<Shape>,
    pub engrave: Vec<Shape>,
    /// The recesses' floors, one entry for each depth.
    pub floors: Vec<Vec<Shape>>,
    /// The parts of recesses with sloped or curved floors.
    pub sloped: Vec<Shape>,
    pub thickness: f64,
}

#[derive(Debug, PartialEq)]
pub enum Problem {
    NotFlat,
    /// It could be cut from sheets of either thickness.
    TwoWays(f64, f64),
    WrongThickness,
    EngravedOnBothSides,
    /// Something hidden from both sides: a hole in the edge, an angled hole, an undercut, a cavity.
    Hidden,
    Raised,
    /// A recess of this depth in this thickness.
    Deep(f64, f64),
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
fn length(shapes: &[Shape]) -> f64 {
    shapes.iter().flatten().map(|c| perimeter(c)).sum()
}
/// Whether a point is inside the shapes: an odd number of contours around it.
fn inside(shapes: &[Shape], p: P2) -> bool {
    shapes.iter().flatten().filter(|c| within(c, p)).count() % 2 == 1
}
fn within(c: &[P2], p: P2) -> bool {
    (0..c.len())
        .filter(|&i| {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        })
        .count()
        % 2
        == 1
}

struct Facet {
    normal: P3,
    area: f64,
}

fn facets(mesh: &Mesh) -> Vec<Facet> {
    mesh.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.positions[i]);
            unit(cross(sub(b, a), sub(c, a))).map_or(Facet { normal: [0.0; 3], area: 0.0 }, |(normal, twice)| Facet { normal, area: twice / 2.0 })
        })
        .collect()
}

/// Whether every surface either faces along `n` or runs along it, so that curves bend one way only.
/// Such a mesh grows far less when its tolerance is tightened.
pub fn is_plain_sheet(mesh: &Mesh) -> bool {
    let facets = facets(mesh);
    flat_directions(&facets).iter().any(|n| {
        facets.iter().all(|f| {
            let slope = dot(f.normal, *n).abs();
            f.area < 1e-9 || !(0.05..=1.0 - PARALLEL).contains(&slope)
        })
    })
}

/// Lay a body flat. `tolerance` is how closely the mesh follows curves, in mm.
pub fn flatten(mesh: &Mesh, tolerance: f64, choices: Choices) -> Result<FlatPart, Problem> {
    let facets = facets(mesh);
    // Every way it could lie, thinnest first: the ones with enough flat surface on both sides.
    let mut ways: Vec<(f64, P3)> = flat_directions(&facets)
        .into_iter()
        .filter(|n| {
            let (mut flat, mut all) = ([0.0; 2], [0.0; 2]);
            for f in &facets {
                let slope = dot(f.normal, *n);
                let side = usize::from(slope < 0.0);
                all[side] += f.area * slope.abs();
                if slope.abs() > 1.0 - PARALLEL {
                    flat[side] += f.area;
                }
            }
            flat[0].min(flat[1]) >= FLAT_SHARE * all[0].min(all[1])
        })
        .map(|n| {
            let heights = mesh.positions.iter().map(|p| dot(*p, n));
            let (low, high) = heights.fold((f64::MAX, f64::MIN), |(low, high), h| (low.min(h), high.max(h)));
            (high - low, n)
        })
        .filter(|(thickness, _)| *thickness > SAME_HEIGHT)
        .collect();
    ways.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut lies = ways.iter().map(|(_, n)| Lying::new(mesh, &facets, *n, tolerance)).filter(Lying::is_flat);
    let lying = match choices.thickness {
        Some(t) => {
            let mut any = false;
            lies.inspect(|_| any = true).find(|l| (l.thickness - t).abs() < 0.05).ok_or(Problem::WrongThickness).map_err(|e| if any { e } else { Problem::NotFlat })?
        }
        None => {
            let first = lies.next().ok_or(Problem::NotFlat)?;
            // Something would be lost this way. If nothing would be another way, it may well be
            // meant to lie that way: a narrow bar, say, is not always thinnest through the sheet.
            if !first.is_exact(tolerance)
                && let Some(other) = lies.take_while(|l| l.thickness <= OTHER_WAY * first.thickness).find(|l| l.is_exact(tolerance))
            {
                return Err(Problem::TwoWays(first.thickness, other.thickness));
            }
            first
        }
    };

    if !choices.allow_unmakeable {
        if lying.hidden {
            return Err(Problem::Hidden);
        }
        let raised = lying.sides[0].raised.max(lying.sides[1].raised);
        if raised > 0.0 {
            // A tall one is the wall of a bracket.
            return Err(if raised > lying.thickness { Problem::NotFlat } else { Problem::Raised });
        }
    }
    let engraved = lying.sides.each_ref().map(|s| !s.engraving.is_empty());
    let top = usize::from(!faces_viewer(lying.sides[0].normal));
    let side = match (engraved, choices.both_sides) {
        ([true, true], BothSides::Stop) => return Err(Problem::EngravedOnBothSides),
        ([true, true], BothSides::Bottom) => 1 - top,
        ([true, false], _) => 0,
        ([false, true], _) => 1,
        _ => top,
    };
    let thickness = lying.thickness;
    let [a, b] = lying.sides;
    let side = if side == 0 { a } else { b };
    if side.depth > DEEP && side.depth > DEEP_SHARE * thickness && !choices.allow_unmakeable {
        return Err(Problem::Deep(side.depth, thickness));
    }
    let mut part = FlatPart { cut: side.profile, engrave: side.engraving, floors: side.floors, sloped: side.sloped, thickness };
    for c in part.cut.iter_mut().chain(&mut part.engrave).flatten() {
        *c = through_points(c, &side.wall, tolerance);
    }
    // Slivers a little too wide to go before may have closed up.
    (part.cut, part.engrave) = (clean(part.cut), clean(part.engrave));
    turn_square(&mut part);
    Ok(part)
}

/// Whether a direction is the one you would naturally look at: from above, the front or the right.
fn faces_viewer(n: P3) -> bool {
    [n[2], -n[1], n[0]].into_iter().find(|v| v.abs() > 1e-6).is_some_and(|v| v > 0.0)
}

/// The directions of the largest flat areas, opposite faces counted together.
fn flat_directions(facets: &[Facet]) -> Vec<P3> {
    let mut buckets: HashMap<[i64; 3], (f64, f64, P3)> = HashMap::new();
    for f in facets.iter().filter(|f| f.area > 0.0) {
        let n = if faces_viewer(f.normal) { f.normal } else { scale(f.normal, -1.0) };
        let bucket = buckets.entry(n.map(|v| (v * 1e4).round() as i64)).or_insert((0.0, 0.0, n));
        bucket.0 += f.area;
        // The largest triangle gives the most accurate normal.
        if f.area > bucket.1 {
            (bucket.1, bucket.2) = (f.area, n);
        }
    }
    let mut found: Vec<_> = buckets.into_values().collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal)));
    found.truncate(24);
    found.into_iter().map(|f| f.2).collect()
}

/// A part lying one way.
struct Lying {
    sides: [Side; 2],
    thickness: f64,
    hidden: bool,
}

impl Lying {
    fn new(mesh: &Mesh, facets: &[Facet], n: P3, tolerance: f64) -> Self {
        let sides = [Side::new(mesh, facets, n, tolerance), Side::new(mesh, facets, scale(n, -1.0), tolerance)];
        // Seen from one side, a solid with nothing hidden shows each spot of its surface once.
        // Curves meshed differently above and below overlap by about the tolerance along them.
        let hidden = sides.iter().all(|s| s.facing - area(&s.profile) > 0.2 + 0.25 * tolerance * (length(&s.profile) + length(&s.engraving)));
        let thickness = sides[0].top + sides[1].top;
        Lying { sides, thickness, hidden }
    }
    fn is_flat(&self) -> bool {
        self.sides.iter().all(|s| area(&s.face) + area(&s.engraving) >= FLAT_SHARE * area(&s.profile))
    }
    /// Whether cutting and engraving it this way leaves nothing out, not even a chamfer.
    fn is_exact(&self, tolerance: f64) -> bool {
        !self.hidden
            && self.sides.iter().all(|s| {
                let bevels = area(&s.profile) - area(&s.face) - area(&s.engraving);
                s.raised == 0.0 && bevels < 0.2 + 0.25 * tolerance * (length(&s.profile) + length(&s.engraving))
            })
    }
}

/// The part seen from the side its normal points to.
struct Side {
    normal: P3,
    /// The height of the face.
    top: f64,
    /// The widest outline: everything the part covers, less what goes right through.
    profile: Vec<Shape>,
    /// The flat face nearest the viewer, not counting small raised details.
    face: Vec<Shape>,
    /// How far its raised details stand above it.
    raised: f64,
    /// The area of everything that faces the viewer, hidden or not, as seen.
    facing: f64,
    engraving: Vec<Shape>,
    floors: Vec<Vec<Shape>>,
    sloped: Vec<Shape>,
    depth: f64,
    /// The points on walls that run straight away from the viewer.
    wall: Vec<P2>,
}

impl Side {
    fn new(mesh: &Mesh, facets: &[Facet], n: P3, tolerance: f64) -> Self {
        let up = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] };
        let up = unit(sub(up, scale(n, dot(up, n)))).map_or(up, |u| u.0);
        let right = cross(up, n);
        let flat: Vec<P2> = mesh.positions.iter().map(|p| [dot(*p, right), dot(*p, up)]).collect();
        let heights: Vec<f64> = mesh.positions.iter().map(|p| dot(*p, n)).collect();

        let walls = walls(mesh, facets, n, &heights, tolerance);
        let (mut all, mut wall, mut facing) = (vec![], HashSet::new(), 0.0);
        // Flat faces by height, and facets that slope.
        let mut levels: Vec<(f64, Vec<Contour>)> = vec![];
        let mut slopes: Vec<usize> = vec![];
        for (i, (t, facet)) in mesh.triangles.iter().zip(facets).enumerate() {
            if facet.area == 0.0 {
                continue;
            }
            let slope = dot(facet.normal, n);
            let h = t.map(|i| heights[i]);
            let high = h[0].max(h[1]).max(h[2]);
            if walls[i] {
                wall.extend(t);
            } else if slope > 0.0 {
                facing += facet.area * slope;
            }
            let mut triangle: Contour = t.iter().map(|i| flat[*i]).collect();
            let signed = contour_area(&triangle);
            if signed.abs() < 1e-12 {
                continue;
            }
            if signed < 0.0 {
                triangle.reverse();
            }
            if slope > 1.0 - PARALLEL {
                match levels.iter_mut().find(|l| (l.0 - high).abs() < SAME_HEIGHT) {
                    Some(level) => level.1.push(triangle.clone()),
                    None => levels.push((high, vec![triangle.clone()])),
                }
            } else if slope > 1e-6 {
                slopes.push(i);
            }
            all.push(triangle);
        }
        // Facets that meet at an angle to the axes can leave hairline cracks.
        let profile = clean(union(&all));
        levels.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut levels: Vec<(f64, Vec<Shape>)> = levels.into_iter().map(|(h, t)| (h, union(&t))).collect();

        // A small island above a larger face that surrounds it is a raised detail.
        let highest = heights.iter().copied().fold(f64::MIN, f64::max);
        let mut raised = false;
        while let Some((_, face)) = levels.first() {
            let surrounds = |below: &Vec<Shape>| below.iter().any(|s| face.iter().all(|f| within(&s[0], f[0][0])));
            let Some(main) = levels[1..].iter().position(|(_, below)| surrounds(below) && area(face) < area(below)) else { break };
            raised = true;
            levels.drain(..=main);
        }
        let top = levels.first().map_or(highest, |l| l.0);
        // With nothing flat at the very top, the part comes to an edge or a dome there.
        let mut face = if raised || highest - top < SAME_HEIGHT { levels.first().map_or(vec![], |l| l.1.clone()) } else { vec![] };
        if raised {
            let above: Vec<Contour> = mesh
                .triangles
                .iter()
                .filter(|t| t.iter().any(|i| heights[*i] > top + SAME_HEIGHT))
                .map(|t| t.iter().map(|i| flat[*i]).collect::<Contour>())
                .filter(|t| contour_area(t).abs() > 1e-12)
                .map(|mut t| {
                    if contour_area(&t) < 0.0 {
                        t.reverse();
                    }
                    t
                })
                .collect();
            face = overlay(&face, &union(&above), OverlayRule::Union);
        }
        slopes.retain(|i| mesh.triangles[*i].iter().any(|p| heights[*p] < top - SAME_HEIGHT));

        let recessed = recessed_slopes(mesh, facets, &slopes, n, right, up, &flat, &profile, tolerance);
        let mut depth: f64 = 0.0;
        let mut floors = vec![];
        for (h, shapes) in levels.iter().skip(usize::from(!face.is_empty())) {
            let open = clean(overlay(shapes, &face, OverlayRule::Difference));
            if !open.is_empty() {
                depth = depth.max(top - h);
                floors.push(open);
            }
        }
        let sloped: Vec<Contour> = recessed
            .iter()
            .map(|i| {
                let mut t: Contour = mesh.triangles[*i].iter().map(|p| flat[*p]).collect();
                if contour_area(&t) < 0.0 {
                    t.reverse();
                }
                t
            })
            .collect();
        let sloped = clean(overlay(&union(&sloped), &face, OverlayRule::Difference));
        if !sloped.is_empty() {
            depth = recessed.iter().flat_map(|i| mesh.triangles[*i]).map(|p| top - heights[p]).fold(depth, f64::max);
        }
        let mut engraving = sloped.clone();
        for floor in &floors {
            engraving = overlay(&engraving, floor, OverlayRule::Union);
        }
        let engraving = clean(engraving);
        let wall = wall.into_iter().map(|i: usize| flat[i]).collect();
        let raised = if raised { highest - top } else { 0.0 };
        Side { normal: n, top, profile, face, raised, facing, engraving, floors, sloped, depth, wall }
    }
}

/// Which facets belong to walls that run straight away from the viewer. A curved wall leans a little
/// where its two edges are meshed at different points: some facets one way, and their neighbours
/// the other. The start of a rounded edge leans as little, but mostly one way, and is far lower
/// than the wall it carries on from.
fn walls(mesh: &Mesh, facets: &[Facet], n: P3, heights: &[f64], tolerance: f64) -> Vec<bool> {
    const UPRIGHT: f64 = 1e-6;
    let lean = |i: usize| dot(facets[i].normal, n);
    let tall = |i: usize| {
        let h = mesh.triangles[i].map(|p| heights[p]);
        h[0].max(h[1]).max(h[2]) - h[0].min(h[1]).min(h[2])
    };
    // How far the facet reaches sideways, seen from above.
    let near = |i: usize| facets[i].area > 0.0 && lean(i).abs() < 0.99 && tall(i) * lean(i).abs() < 2.5 * tolerance * (1.0 - lean(i).powi(2)).max(0.0).sqrt();
    // Join neighbours along the wall, not above and below each other.
    let mut groups = Groups::new(facets.len());
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    for (i, t) in mesh.triangles.iter().enumerate().filter(|(i, _)| near(*i)) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if (heights[a] - heights[b]).abs() > 0.5 * tall(i)
                && let Some(other) = edges.insert((a.min(b), a.max(b)), i)
            {
                groups.join(i, other);
            }
        }
    }
    // For each group, whether it leans either way, and its height.
    let mut leans: HashMap<usize, ([bool; 2], f64)> = HashMap::new();
    for i in (0..facets.len()).filter(|i| near(*i)) {
        let group = leans.entry(groups.of(i)).or_default();
        group.1 = group.1.max(tall(i));
        if lean(i).abs() >= UPRIGHT {
            group.0[usize::from(lean(i) < 0.0)] = true;
        }
    }
    // Join strips that carry on smoothly above and below each other, and see which of those
    // surfaces go on to slope away.
    let mut surfaces = Groups::new(facets.len());
    let mut rounded = HashSet::new();
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    for (i, t) in mesh.triangles.iter().enumerate() {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if let Some(other) = edges.insert((a.min(b), a.max(b)), i)
                && dot(facets[i].normal, facets[other].normal) > SMOOTH
            {
                match (near(i), near(other)) {
                    (true, true) => surfaces.join(groups.of(i), groups.of(other)),
                    (true, false) => drop(rounded.insert(i)),
                    (false, true) => drop(rounded.insert(other)),
                    _ => {}
                }
            }
        }
    }
    let rounded: HashSet<usize> = rounded.into_iter().map(|i| surfaces.of(groups.of(i))).collect();
    let mut upright = HashSet::new();
    for i in (0..facets.len()).filter(|i| near(*i) && lean(*i).abs() < UPRIGHT) {
        upright.insert(surfaces.of(groups.of(i)));
    }
    let mut tallest: HashMap<usize, f64> = HashMap::new();
    for (strip, (_, height)) in &leans {
        let best = tallest.entry(surfaces.of(*strip)).or_default();
        *best = best.max(*height);
    }
    (0..facets.len())
        .map(|i| {
            near(i)
                && (lean(i).abs() < UPRIGHT || {
                    let strip = groups.of(i);
                    let (both, height) = leans[&strip];
                    let surface = surfaces.of(strip);
                    // An edge rounded all over has no wall.
                    !rounded.contains(&surface) || upright.contains(&surface) && both == [true; 2] && height > 0.4 * tallest[&surface]
                })
        })
        .collect()
}

/// Things joined into groups.
struct Groups(Vec<usize>);

impl Groups {
    fn new(count: usize) -> Self {
        Groups((0..count).collect())
    }
    fn of(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a] = b;
    }
}

/// The sloping facets that belong to recesses, and not to chamfers or rounded edges. Going
/// downhill, a chamfer leads off the part, over its edge or into a hole; a recess leads to its own
/// floor or its far wall. Each smooth surface goes one way as a whole.
#[allow(clippy::too_many_arguments)]
fn recessed_slopes(mesh: &Mesh, facets: &[Facet], slopes: &[usize], n: P3, right: P3, up: P3, flat: &[P2], profile: &[Shape], tolerance: f64) -> Vec<usize> {
    if slopes.is_empty() {
        return vec![];
    }
    // Join facets that meet smoothly.
    let mut groups = Groups::new(slopes.len());
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    for (k, i) in slopes.iter().enumerate() {
        let t = mesh.triangles[*i];
        for e in 0..3 {
            let (a, b) = (t[e], t[(e + 1) % 3]);
            if let Some(other) = edges.insert((a.min(b), a.max(b)), k)
                && dot(facets[slopes[other]].normal, facets[*i].normal) > SMOOTH
            {
                groups.join(k, other);
            }
        }
    }
    let mut surfaces: HashMap<usize, Vec<usize>> = HashMap::new();
    for (k, i) in slopes.iter().enumerate() {
        surfaces.entry(groups.of(k)).or_default().push(*i);
    }

    let triangles: Vec<Contour> = slopes
        .iter()
        .map(|i| {
            let mut t: Contour = mesh.triangles[*i].iter().map(|p| flat[*p]).collect();
            if contour_area(&t) < 0.0 {
                t.reverse();
            }
            t
        })
        .collect();
    let region = union(&triangles);
    let step = (1.5 * tolerance).max(0.02);
    let leaves_part = |i: usize| {
        let t = mesh.triangles[i].map(|p| flat[p]);
        let p = [(t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0];
        let d = [dot(facets[i].normal, right), dot(facets[i].normal, up)];
        let size = d[0].hypot(d[1]).max(1e-12);
        let d = [d[0] / size, d[1] / size];
        // Where the way down first leaves the sloping region.
        let mut exit = f64::MAX;
        for c in region.iter().flatten() {
            for j in 0..c.len() {
                let (a, b) = (c[j], c[(j + 1) % c.len()]);
                let e = [b[0] - a[0], b[1] - a[1]];
                let det = e[0] * d[1] - e[1] * d[0];
                if det.abs() < 1e-15 {
                    continue;
                }
                let q = [a[0] - p[0], a[1] - p[1]];
                let (along, at) = ((e[0] * q[1] - e[1] * q[0]) / det, (d[0] * q[1] - d[1] * q[0]) / det);
                if along > 1e-9 && (0.0..=1.0).contains(&at) {
                    exit = exit.min(along);
                }
            }
        }
        exit < f64::MAX && !inside(profile, [p[0] + d[0] * (exit + step), p[1] + d[1] * (exit + step)])
    };
    let mut found = vec![];
    for mut surface in surfaces.into_values() {
        let size = |i: &usize| facets[*i].area * dot(facets[*i].normal, n);
        surface.sort_by(|a, b| size(b).total_cmp(&size(a)).then(a.cmp(b)));
        // The largest facets decide.
        let vote: f64 = surface.iter().take(60).map(|i| if leaves_part(*i) { -size(i) } else { size(i) }).sum();
        if vote > 0.0 {
            found.extend(surface);
        }
    }
    found
}

/// Without slivers, either on their own or as holes.
fn clean(shapes: Vec<Shape>) -> Vec<Shape> {
    // The floor is for specks, whose area is only rounding error.
    let real = |area: f64, length: f64| area > SLIVER * length.max(0.01);
    shapes
        .into_iter()
        .filter(|s| real(shape_area(s), length(std::slice::from_ref(s))))
        .map(|s| s.into_iter().filter(|c| real(contour_area(c).abs(), perimeter(c))).collect())
        .collect()
}

/// Redraw a contour through the wall points it passes. The two edges of a curved wall are often
/// broken at different points, so their combined outline has corners where facets cross, slightly
/// off the curve, and a rounded edge can show through between them. The walls' own points are always on it.
fn through_points(contour: &[P2], wall: &[P2], tolerance: f64) -> Contour {
    let known: HashSet<[i64; 2]> = wall.iter().map(|p| grid(*p)).collect();
    let on_wall = |p: P2| {
        let [x, y] = grid(p);
        (-1..=1).any(|i| (-1..=1).any(|j| known.contains(&[x + i, y + j])))
    };
    if contour.iter().all(|p| on_wall(*p)) {
        return without_midpoints(contour.to_vec());
    }
    let near = tolerance * 1.05 + 0.005;
    let n = contour.len();
    let (low, high) = contour.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(l, h), p| ([l[0].min(p[0]), l[1].min(p[1])], [h[0].max(p[0]), h[1].max(p[1])]));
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
    let Some(first) = along.iter().position(|p| p.2) else { return without_midpoints(contour.to_vec()) };
    along.rotate_left(first);
    let mut out: Contour = vec![];
    for i in 0..along.len() {
        let (_, p, real) = along[i];
        let next = along.iter().cycle().skip(i + 1).take(along.len()).find(|q| q.2).map_or(p, |q| q.1);
        if real || from_line(p, out.last().copied().unwrap_or(p), next) > near {
            out.push(p);
        }
    }
    out.dedup_by(|a, b| distance(*a, *b) < 1e-4);
    without_midpoints(out)
}

/// Without points in the middle of straight edges, or at the tips of hairline spikes.
fn without_midpoints(mut out: Contour) -> Contour {
    let mut i = 0;
    while out.len() > 3 && i < out.len() {
        let m = out.len();
        let (before, p, after) = (out[(i + m - 1) % m], out[i], out[(i + 1) % m]);
        let spike = from_line(before, p, after).min(from_line(after, p, before)) < 1e-3 && (p[0] - before[0]) * (after[0] - p[0]) + (p[1] - before[1]) * (after[1] - p[1]) < 0.0;
        if spike || from_line(p, before, after) < 1e-5 {
            out.remove(i);
            // What came before it may now be a midpoint or a tip too.
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
    out
}

/// The distance from a point to the segment between two others.
fn from_line(p: P2, a: P2, b: P2) -> f64 {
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
pub fn distance(a: P2, b: P2) -> f64 {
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

/// Turn a part drawn at an angle square to the sheet.
fn turn_square(part: &mut FlatPart) {
    let angle = skew(&part.cut);
    if angle == 0.0 {
        return;
    }
    let (sin, cos) = (-angle).sin_cos();
    let shapes = part.cut.iter_mut().chain(&mut part.engrave).chain(&mut part.sloped).chain(part.floors.iter_mut().flatten());
    for p in shapes.flatten().flatten() {
        *p = [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos];
    }
}

/// How far the longest straight edge is from horizontal or vertical, within 45 degrees. 0 when an
/// edge about as long is already square, or when no edge is long enough to go by.
fn skew(cut: &[Shape]) -> f64 {
    let (low, high) = cut.iter().flatten().flatten().fold(([f64::MAX; 2], [f64::MIN; 2]), |(low, high), p| {
        ([low[0].min(p[0]), low[1].min(p[1])], [high[0].max(p[0]), high[1].max(p[1])])
    });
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
    // The facets of a round part are no guide.
    if square || longest < 0.2 * distance(low, high) { 0.0 } else { angle }
}
