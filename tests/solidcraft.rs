//! Builds designs with the installed SolidCraft, exports them with the packaged plugin and
//! measures the SVG. Run ./build.sh first: these test dist/laser-svg.zip.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const TOLERANCE: f64 = 0.001;

fn cli(args: &[&str]) -> Result<String, String> {
    let program = std::env::var("SOLIDCRAFT_CLI").unwrap_or("/Applications/SolidCraft.app/Contents/MacOS/solidcraft-cli".into());
    let out = Command::new(program).args(args).output().expect("SolidCraft is installed");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    if out.status.success() { Ok(text(&out.stdout)) } else { Err(text(&out.stderr) + &text(&out.stdout)) }
}

fn scratch() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
}

fn plugins() -> &'static str {
    static DIR: OnceLock<String> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = scratch().join("plugins");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.to_str().unwrap().to_owned();
        let zip = Path::new(env!("CARGO_MANIFEST_DIR")).join("dist/laser-svg.zip");
        let params = json!({"path": zip, "replace": true, "approve": {}}).to_string();
        cli(&["--keep-plugin-approvals", "--plugins-dir", &dir, "exec", "plugin.install", &params]).expect("dist/laser-svg.zip installs");
        dir
    })
}

fn export(test: &str, commands: Value, parts: &[&str], mut options: Value) -> Result<Vec<Part>, String> {
    let file = |extension: &str| scratch().join(format!("{test}.{extension}")).to_str().unwrap().to_owned();
    let (script, design, svg) = (file("json"), file("sc"), file("svg"));
    for f in [&design, &svg] {
        let _ = std::fs::remove_file(f);
    }
    std::fs::write(&script, json!({"commands": commands}).to_string()).unwrap();
    cli(&["run", &script, "--save", &design, "--quiet", "--param-check", "strict"]).expect("the test design builds");
    options["parts"] = parts.iter().map(|p| json!({"type": "body", "name": p})).collect();
    let params = json!({"path": svg, "format": "laser-svg.svg", "options": options}).to_string();
    match cli(&["--keep-plugin-approvals", "--plugins-dir", plugins(), "exec", "--in", &design, "file.export", &params]) {
        Ok(_) => Ok(read(&std::fs::read_to_string(&svg).unwrap())),
        Err(error) => {
            assert!(!Path::new(&svg).exists(), "a failed export leaves no file");
            Err(error)
        }
    }
}

/// A closed contour, with arcs sampled finely.
struct Contour {
    points: Vec<[f64; 2]>,
    lines: usize,
    radii: Vec<f64>,
}
struct Part {
    title: String,
    cuts: Vec<Contour>,
    engraving: Vec<Contour>,
    scores: Vec<Contour>,
}

impl Contour {
    /// left, top, width, height
    fn bounds(&self) -> [f64; 4] {
        let (mut l, mut t, mut r, mut b) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for p in &self.points {
            (l, t, r, b) = (l.min(p[0]), t.min(p[1]), r.max(p[0]), b.max(p[1]));
        }
        [l, t, r - l, b - t]
    }
    fn is_circle(&self, radius: f64) -> bool {
        self.lines == 0 && self.radii == [radius, radius]
    }
}
impl Part {
    fn outline(&self) -> &Contour {
        self.cuts.last().unwrap()
    }
    /// A contour's bounds measured from the top left of the part.
    fn inside(&self, c: &Contour) -> [f64; 4] {
        let ([l, t, ..], [x, y, w, h]) = (self.outline().bounds(), c.bounds());
        [x - l, y - t, w, h]
    }
}

#[track_caller]
fn near(actual: [f64; 4], expected: [f64; 4]) {
    assert!(actual.iter().zip(expected).all(|(a, e)| (a - e).abs() < TOLERANCE), "{actual:?} is not {expected:?}");
}

fn read(svg: &str) -> Vec<Part> {
    let attribute = |line: &str, name: &str| line.split(&format!(" {name}=\"")).nth(1).map(|s| s.split('"').next().unwrap().to_owned());
    // The page must be real size: millimetres, one unit each.
    let head = svg.lines().nth(1).unwrap();
    let (w, h) = (attribute(head, "width").unwrap(), attribute(head, "height").unwrap());
    assert_eq!(attribute(head, "viewBox").unwrap(), format!("0 0 {} {}", w.strip_suffix("mm").unwrap(), h.strip_suffix("mm").unwrap()));
    let page = [w, h].map(|v| v.trim_end_matches("mm").parse::<f64>().unwrap());

    let mut parts: Vec<Part> = vec![];
    for line in svg.lines() {
        if let Some(title) = line.strip_prefix("<title>") {
            parts.push(Part { title: title.trim_end_matches("</title>").into(), cuts: vec![], engraving: vec![], scores: vec![] });
        }
        let Some(d) = attribute(line, "d") else { continue };
        let contours: Vec<Contour> = d.split('M').skip(1).map(|c| contour(&format!("M{}", c.trim_end_matches('Z')))).collect();
        for p in contours.iter().flat_map(|c| &c.points) {
            assert!((0..2).all(|k| p[k] >= 0.99 && p[k] <= page[k] - 0.99), "{p:?} is off the page");
        }
        let part = parts.last_mut().unwrap();
        match attribute(line, "class").unwrap().as_str() {
            "cut" => {
                assert_eq!((attribute(line, "fill").unwrap(), attribute(line, "stroke").unwrap()), ("none".into(), "#ff0000".into()));
                part.cuts.extend(contours);
            }
            "engrave" => {
                assert_eq!((attribute(line, "fill").unwrap(), attribute(line, "stroke").unwrap()), ("#000000".into(), "none".into()));
                part.engraving.extend(contours);
            }
            "score" => {
                assert_eq!((attribute(line, "fill").unwrap(), attribute(line, "stroke").unwrap()), ("none".into(), "#0000ff".into()));
                part.scores.extend(contours);
            }
            other => panic!("unknown class {other}"),
        }
    }
    parts
}

fn contour(d: &str) -> Contour {
    let mut out = Contour { points: vec![], lines: 0, radii: vec![] };
    let spaced = d.replace('M', " M ").replace('L', " L ").replace('A', " A ");
    let mut words = spaced.split_whitespace();
    while let Some(command) = words.next() {
        let mut number = || words.next().unwrap().parse::<f64>().unwrap();
        match command {
            "M" => out.points.push([number(), number()]),
            "L" => {
                out.points.push([number(), number()]);
                out.lines += 1;
            }
            "A" => {
                let [r, _, _, large, sweep, x, y] = std::array::from_fn(|_| number());
                assert_eq!(large, 0.0);
                let a = *out.points.last().unwrap();
                let (dx, dy) = (x - a[0], y - a[1]);
                let chord = dx.hypot(dy);
                let height = (r * r - chord * chord / 4.0).max(0.0).sqrt() * if sweep == 1.0 { 1.0 } else { -1.0 };
                let c = [(a[0] + x) / 2.0 - dy / chord * height, (a[1] + y) / 2.0 + dx / chord * height];
                let start = (a[1] - c[1]).atan2(a[0] - c[0]);
                let turn = 2.0 * (chord / 2.0 / r).min(1.0).asin() * if sweep == 1.0 { 1.0 } else { -1.0 };
                out.points.extend((1..=720).map(|i| {
                    let t = start + turn * f64::from(i) / 720.0;
                    [c[0] + r * t.cos(), c[1] + r * t.sin()]
                }));
                out.radii.push(r);
            }
            other => panic!("unexpected path command {other}"),
        }
    }
    out
}

fn cube(name: &str, corner: [f64; 3], size: [f64; 3]) -> Value {
    json!({"command": "solid.box", "params": {"length": size[0], "width": size[1], "height": size[2], "corner": corner, "body_name": name}})
}
fn hole(body: &str, base: [f64; 3], axis: [f64; 3], radius: f64, depth: f64) -> Value {
    json!({"command": "solid.cylinder", "params": {"base": base, "axis": axis, "radius": radius, "height": depth, "operation": "cut", "targets": [body]}})
}
fn pocket(body: &str, corner: [f64; 3], size: [f64; 3]) -> Value {
    json!({"command": "solid.box", "params": {"length": size[0], "width": size[1], "height": size[2], "corner": corner, "operation": "cut", "targets": [body]}})
}
const UP: [f64; 3] = [0.0, 0.0, 1.0];

#[test]
fn finished_part_with_fillets_pattern_mirror_chamfer_and_debossed_text() {
    let parts = export(
        "finished",
        json!([
            cube("Side", [-50.0, 0.0, 0.0], [100.0, 3.0, 60.0]),
            cube("NotPicked", [100.0, 0.0, 0.0], [20.0, 60.0, 5.0]),
            {"command": "solid.fillet", "params": {"edges": [[-50, 1.5, 60], [50, 1.5, 60]], "radius": 8}},
            {"command": "solid.cylinder", "params": {"base": [-40, -1, 10], "axis": [0, 1, 0], "radius": 2, "height": 10, "operation": "cut", "targets": ["Side"], "name": "Hole"}},
            {"command": "solid.pattern.rectangular", "params": {"features": ["Hole"], "dir1": [0, 0, 1], "count1": 3, "spacing1": 12}},
            {"command": "solid.cylinder", "params": {"base": [-25, -1, 10], "axis": [0, 1, 0], "radius": 3, "height": 10, "operation": "cut", "targets": ["Side"], "name": "Big"}},
            {"command": "solid.mirror", "params": {"features": ["Big"], "plane": "YZ"}},
            {"command": "solid.chamfer", "params": {"edges": [[0, 0, 0]], "distance": 0.5}},
            {"command": "sketch.create", "params": {"plane": {"face": [0, 0, 45]}, "name": "Eng"}},
            {"command": "sketch.text", "params": {"text": "BO8", "at": [-12, 30], "height": 10}},
            {"command": "sketch.finish", "params": {}},
            {"command": "solid.emboss", "params": {"sketch": "Eng", "depth": 0.3, "mode": "deboss", "face": [0, 0, 50], "targets": ["Side"]}},
        ]),
        &["Side"],
        json!({}),
    )
    .unwrap();
    assert_eq!(parts.len(), 1);
    let side = &parts[0];
    assert_eq!(side.title, "Side (3 mm)");

    near(side.inside(side.outline()), [0.0, 0.0, 100.0, 60.0]);
    assert_eq!((side.outline().radii.as_slice(), side.outline().lines), ([8.0, 8.0].as_slice(), 3));

    let mut holes: Vec<_> = side.cuts[..side.cuts.len() - 1].iter().map(|c| side.inside(c)).collect();
    holes.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    assert_eq!(holes.len(), 5);
    near(holes[0], [8.0, 24.0, 4.0, 4.0]);
    near(holes[1], [8.0, 36.0, 4.0, 4.0]);
    near(holes[2], [8.0, 48.0, 4.0, 4.0]);
    near(holes[3], [22.0, 47.0, 6.0, 6.0]);
    near(holes[4], [72.0, 47.0, 6.0, 6.0]);

    // B, O and 8 with their five holes, none of them mirrored: the B is on the left.
    assert_eq!(side.engraving.len(), 3 + 5);
    let left = side.engraving.iter().min_by(|a, b| a.bounds()[0].total_cmp(&b.bounds()[0])).unwrap();
    let [x, y, w, h] = side.inside(left);
    assert!((38.0..41.0).contains(&x) && (y - 20.0).abs() < TOLERANCE && (h - 10.0).abs() < TOLERANCE && w < 9.0, "{:?}", [x, y, w, h]);
    let stem = left.points.iter().filter(|p| (p[0] - left.bounds()[0]).abs() < TOLERANCE).count();
    assert!(stem >= 2, "the B's straight stem is on its left");
}

#[test]
fn chamfers_and_rounds_cut_at_the_widest_outline_and_are_not_engraved() {
    let parts = export(
        "edges",
        json!([
            cube("Plate", [0.0, 0.0, 0.0], [80.0, 50.0, 6.0]),
            {"command": "solid.fillet", "params": {"edges": [[0, 0, 3], [80, 0, 3], [0, 50, 3], [80, 50, 3]], "radius": 10}},
            hole("Plate", [40.0, 25.0, -1.0], UP, 8.0, 10.0),
            {"command": "solid.chamfer", "params": {"edges": [[40, 0, 6], [40, 0, 0], [48, 25, 6]], "distance": 1}},
            cube("Round", [100.0, 0.0, 0.0], [30.0, 30.0, 6.0]),
            {"command": "solid.fillet", "params": {"edges": [[115, 0, 6], [100, 15, 6], [130, 15, 6], [115, 30, 6]], "radius": 2}},
        ]),
        &["Plate", "Round"],
        json!({}),
    )
    .unwrap();
    let plate = &parts[0];
    near(plate.inside(plate.outline()), [0.0, 0.0, 80.0, 50.0]);
    assert_eq!((plate.outline().radii.as_slice(), plate.outline().lines), ([10.0; 4].as_slice(), 3));
    assert_eq!(plate.cuts.len(), 2);
    assert!(plate.cuts[0].is_circle(8.0), "{:?}", plate.cuts[0].radii);
    assert_eq!(plate.engraving.len(), 0);
    let round = &parts[1];
    near(round.inside(round.outline()), [0.0, 0.0, 30.0, 30.0]);
    assert_eq!((round.cuts.len(), round.outline().lines, round.engraving.len()), (1, 3, 0));
}

#[test]
fn recess_underneath_is_engraved_as_seen_from_below() {
    let parts = export(
        "underneath",
        json!([cube("Plate", [0.0, 0.0, 0.0], [80.0, 50.0, 3.0]), pocket("Plate", [5.0, 5.0, -1.0], [20.0, 10.0, 1.5]), hole("Plate", [60.0, 35.0, -1.0], UP, 5.0, 1.4)]),
        &["Plate"],
        json!({}),
    )
    .unwrap();
    let plate = &parts[0];
    assert_eq!((plate.cuts.len(), plate.engraving.len()), (1, 2));
    // Turned over left to right: x = 5..25 becomes 55..75. Y still points up, so 5..15 is at the bottom.
    let rectangle = plate.engraving.iter().find(|c| c.radii.is_empty()).unwrap();
    near(plate.inside(rectangle), [55.0, 35.0, 20.0, 10.0]);
    let round = plate.engraving.iter().find(|c| c.is_circle(5.0)).expect("the round recess is a true circle");
    near(plate.inside(round), [15.0, 10.0, 10.0, 10.0]);
}

#[test]
fn a_curved_recess_and_a_rounded_pocket_are_engraved_to_their_rims() {
    let parts = export(
        "dimple",
        json!([
            cube("Plate", [0.0, 0.0, 0.0], [80.0, 50.0, 6.0]),
            {"command": "solid.sphere", "params": {"center": [20, 25, 9], "radius": 5, "operation": "cut", "targets": ["Plate"]}},
            pocket("Plate", [50.0, 15.0, 5.0], [20.0, 20.0, 5.0]),
            {"command": "solid.chamfer", "params": {"edges": [[60, 15, 6], [60, 35, 6], [50, 25, 6], [70, 25, 6]], "distance": 0.5}},
        ]),
        &["Plate"],
        json!({}),
    )
    .unwrap();
    let plate = &parts[0];
    assert_eq!((plate.cuts.len(), plate.engraving.len()), (1, 2));
    // The ball's centre is 3 above the plate, so its rim is a 4 mm radius.
    let dimple = plate.engraving.iter().find(|c| c.is_circle(4.0)).expect("a true circle");
    near(plate.inside(dimple), [16.0, 21.0, 8.0, 8.0]);
    let rounded = plate.engraving.iter().find(|c| c.radii.is_empty()).unwrap();
    near(plate.inside(rounded), [49.5, 14.5, 21.0, 21.0]);
}

#[test]
fn outlined_engraving_traces_recesses_but_never_a_cut_line() {
    let parts = export(
        "outline",
        json!([
            cube("Plate", [0.0, 0.0, 0.0], [80.0, 50.0, 6.0]),
            pocket("Plate", [30.0, 5.0, 5.0], [20.0, 10.0, 5.0]),
            hole("Plate", [60.0, 35.0, -1.0], UP, 3.0, 10.0),
            hole("Plate", [60.0, 35.0, 4.0], UP, 6.0, 10.0),
            pocket("Plate", [-1.0, -1.0, 5.0], [6.0, 60.0, 5.0]),
        ]),
        &["Plate"],
        json!({"engraving": "outline"}),
    )
    .unwrap();
    let plate = &parts[0];
    assert_eq!((plate.cuts.len(), plate.engraving.len(), plate.scores.len()), (2, 0, 3));
    assert!(plate.cuts[0].is_circle(3.0));
    // The counterbore's rim, without the through hole inside it.
    near(plate.inside(plate.scores.iter().find(|c| c.is_circle(6.0)).unwrap()), [54.0, 9.0, 12.0, 12.0]);
    // The step along the left edge, as the one line across the part.
    near(plate.inside(plate.scores.iter().find(|c| c.lines == 1).unwrap()), [5.0, 0.0, 0.0, 50.0]);
    near(plate.inside(plate.scores.iter().find(|c| c.lines == 4).unwrap()), [30.0, 35.0, 20.0, 10.0]);
}

#[test]
fn recesses_on_both_sides_are_refused_unless_the_back_is_ignored() {
    let design = || {
        json!([
            cube("Lid", [0.0, 0.0, 0.0], [80.0, 50.0, 3.0]),
            pocket("Lid", [5.0, 5.0, 2.5], [20.0, 10.0, 5.0]),
            pocket("Lid", [50.0, 30.0, -1.0], [4.0, 4.0, 1.5]),
        ])
    };
    let error = export("both", design(), &["Lid"], json!({})).err().unwrap();
    assert!(error.contains("“Lid” has recesses on both sides"), "{error}");
    let parts = export("both", design(), &["Lid"], json!({"ignore_back": true})).unwrap();
    assert_eq!(parts[0].engraving.len(), 1);
    near(parts[0].inside(&parts[0].engraving[0]), [5.0, 35.0, 20.0, 10.0]);
}

#[test]
fn every_part_that_is_not_flat_is_named_and_nothing_is_written() {
    let ball = |name: &str, x: i32| json!({"command": "solid.sphere", "params": {"center": [x, 0, 0], "radius": 10, "body_name": name}});
    let error = export("ball", json!([ball("Knob", 0), ball("Foot", 50), cube("Plate", [100.0, 0.0, 0.0], [9.0, 9.0, 2.0])]), &["Knob", "Plate", "Foot"], json!({}))
        .err()
        .unwrap();
    assert!(error.contains("“Knob” isn't a flat part. “Foot” isn't a flat part."), "{error}");
    assert!(!error.contains("Plate"), "{error}");
}

#[test]
fn placements_of_one_component_each_get_a_part_however_they_are_turned() {
    let parts = export(
        "placements",
        json!([
            {"command": "component.create", "params": {"name": "Leg"}},
            cube("Panel", [10.0, 20.0, 30.0], [40.0, 20.0, 3.0]),
            pocket("Panel", [12.0, 22.0, 32.5], [6.0, 4.0, 5.0]),
            {"command": "component.activate", "params": {"component": 0}},
            {"command": "occurrence.copy", "params": {"component": "Leg", "translate": [100, 0, 0]}},
            {"command": "occurrence.move", "params": {"occurrence": "Leg:2", "axis": [1, 0.5, 0], "angle": "37 deg"}},
        ]),
        &["Panel", "Panel (Leg:2)"],
        json!({}),
    )
    .unwrap();
    assert_eq!(parts.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Panel (3 mm)", "Panel (Leg:2) (3 mm)"]);
    // The second placement really is tilted.
    let design = scratch().join("placements.sc");
    let measured = cli(&["exec", "--in", design.to_str().unwrap(), "inspect.measure", r#"{"bodies":["Panel (Leg:2)"]}"#]).unwrap();
    let measured: Value = serde_json::from_str(&measured).unwrap();
    let z = |end: &str| measured["bodies"][0]["bbox"][end][2].as_f64().unwrap();
    assert!(z("max") - z("min") > 10.0, "{measured}");
    for part in &parts {
        near(part.inside(part.outline()), [0.0, 0.0, 40.0, 20.0]);
        near(part.inside(&part.engraving[0]), [2.0, 14.0, 6.0, 4.0]);
    }
}

#[test]
fn part_drawn_at_an_angle_is_turned_square() {
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let corners: Vec<[f64; 2]> = [[0.0, 0.0], [60.0, 0.0], [60.0, 20.0], [0.0, 20.0]].iter().map(|[x, y]| [x * cos - y * sin, x * sin + y * cos]).collect();
    let parts = export(
        "angled",
        json!([
            {"command": "sketch.create", "params": {"plane": "XY", "name": "S"}},
            {"command": "sketch.line", "params": {"points": corners, "closed": true}},
            {"command": "sketch.finish", "params": {}},
            {"command": "solid.extrude", "params": {"distance": 3, "body_name": "Slat"}},
        ]),
        &["Slat"],
        json!({}),
    )
    .unwrap();
    near(parts[0].inside(parts[0].outline()), [0.0, 0.0, 60.0, 20.0]);
    assert_eq!(parts[0].outline().lines, 3);
}

#[test]
fn thick_narrow_frame_lies_on_its_face_not_its_side() {
    let parts = export(
        "frame",
        json!([cube("Frame", [0.0, 0.0, 0.0], [100.0, 100.0, 12.0]), pocket("Frame", [3.0, 3.0, -1.0], [94.0, 94.0, 20.0])]),
        &["Frame"],
        json!({}),
    )
    .unwrap();
    assert_eq!((parts[0].title.as_str(), parts[0].cuts.len()), ("Frame (12 mm)", 2));
    near(parts[0].inside(&parts[0].cuts[0]), [3.0, 3.0, 94.0, 94.0]);
}

#[test]
fn copies_are_laid_out_with_the_gap_and_never_overlap() {
    let parts = export(
        "copies",
        json!([cube("A", [0.0, 0.0, 0.0], [70.0, 20.0, 3.0]), cube("B", [0.0, 50.0, 0.0], [30.0, 45.0, 3.0])]),
        &["A", "B"],
        json!({"copies": 5, "gap": 7}),
    )
    .unwrap();
    assert_eq!(parts.iter().filter(|p| p.title == "A (3 mm)").count(), 5);
    assert_eq!(parts.iter().filter(|p| p.title == "B (3 mm)").count(), 5);
    let boxes: Vec<_> = parts.iter().map(|p| p.outline().bounds()).collect();
    let mut closest = f64::MAX;
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            let apart = |k: usize| (a[k] - b[k] - b[k + 2]).max(b[k] - a[k] - a[k + 2]);
            closest = closest.min(apart(0).max(apart(1)));
        }
    }
    assert!((closest - 7.0).abs() < TOLERANCE, "{closest}");
}

fn plaque(rows: i32) -> Value {
    let mut commands = vec![cube("Plaque", [0.0, 0.0, 0.0], [200.0, 80.0, 3.0]), json!({"command": "sketch.create", "params": {"plane": {"face": [100, 40, 3]}, "name": "Eng"}})];
    for row in 0..rows {
        commands.push(json!({"command": "sketch.text", "params": {"text": "SBG8 6 lines of curvy goods & 3", "at": [8, 8 + row * 11], "height": 6}}));
    }
    commands.push(json!({"command": "sketch.finish", "params": {}}));
    commands.push(json!({"command": "solid.emboss", "params": {"sketch": "Eng", "depth": 0.2, "mode": "deboss", "face": [1, 1, 3], "targets": ["Plaque"]}}));
    Value::Array(commands)
}

#[test]
fn a_hundred_characters_of_small_text_export() {
    let parts = export("text", plaque(4), &["Plaque"], json!({})).unwrap();
    near(parts[0].inside(parts[0].outline()), [0.0, 0.0, 200.0, 80.0]);
    // The rows are the same, so each has a quarter of the contours: over 24 characters, and their holes.
    assert_eq!(parts[0].engraving.len() % 4, 0);
    assert!(parts[0].engraving.len() >= 4 * 26, "{}", parts[0].engraving.len());
}

#[test]
fn more_detail_than_solidcraft_hands_over_is_explained() {
    let error = export("dense", plaque(6), &["Plaque"], json!({})).err().unwrap();
    assert!(error.contains("“Plaque” has more detail than SolidCraft lets a plugin read from one body"), "{error}");
}
