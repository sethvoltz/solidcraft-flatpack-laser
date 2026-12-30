//! Builds designs with the installed SolidCraft, exports them with the packaged plugin and
//! measures the SVG. Run ./build.sh first: these test dist/flatpack.zip.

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
        let zip = Path::new(env!("CARGO_MANIFEST_DIR")).join("dist/flatpack.zip");
        let params = json!({"path": zip, "replace": true, "approve": {}}).to_string();
        cli(&["--keep-plugin-approvals", "--plugins-dir", &dir, "exec", "plugin.install", &params]).expect("dist/flatpack.zip installs");
        dir
    })
}

fn file(test: &str, extension: &str) -> String {
    let path = scratch().join(format!("{test}.{extension}")).to_str().unwrap().to_owned();
    let _ = std::fs::remove_file(&path);
    path
}

/// Build a design and export it.
fn export(test: &str, commands: Value, parts: &[&str], options: Value) -> Result<Vec<Part>, String> {
    let (script, design) = (file(test, "json"), file(test, "sc"));
    std::fs::write(&script, json!({"commands": commands}).to_string()).unwrap();
    cli(&["run", &script, "--save", &design, "--quiet", "--param-check", "strict"]).expect("the test design builds");
    export_design(test, &design, parts, options)
}

fn export_design(test: &str, design: &str, parts: &[&str], mut options: Value) -> Result<Vec<Part>, String> {
    let svg = file(test, "svg");
    options["parts"] = parts.iter().map(|p| json!({"type": "body", "name": p})).collect();
    let params = json!({"path": svg, "format": "flatpack.svg", "options": options}).to_string();
    match cli(&["--keep-plugin-approvals", "--plugins-dir", plugins(), "exec", "--in", design, "file.export", &params]) {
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
        self.lines == 0 && self.radii == [radius; 4]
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
        if line == "<title>Label, not for the laser</title>" {
            continue;
        }
        if let Some(title) = line.strip_prefix("<title>") {
            parts.push(Part { title: title.trim_end_matches("</title>").into(), cuts: vec![], engraving: vec![], scores: vec![] });
        }
        let Some(d) = attribute(line, "d") else { continue };
        let contours: Vec<Contour> = d.split('M').skip(1).map(|c| contour(&format!("M{c}"))).collect();
        for p in contours.iter().flat_map(|c| &c.points) {
            assert!((0..2).all(|k| p[k] >= 0.99 && p[k] <= page[k] - 0.99), "{p:?} is off the page");
        }
        if line.contains("class=\"label\"") {
            assert_eq!((attribute(line, "fill").unwrap(), attribute(line, "stroke").unwrap()), ("none".into(), "#0c96d9".into()));
            let lowest = parts.iter().map(|p| p.outline().bounds()).map(|[_, t, _, h]| t + h).fold(0.0, f64::max);
            assert!(contours.iter().all(|c| c.bounds()[1] >= lowest + 5.0 - TOLERANCE), "the label is clear of the parts");
            continue;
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
    let spaced = d.replace('M', " M ").replace('L', " L ").replace('A', " A ").replace('Z', " Z");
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
            // Closes with a line, unless it's back at the start already.
            "Z" => {
                let (a, b) = (out.points[0], *out.points.last().unwrap());
                if (a[0] - b[0]).hypot(a[1] - b[1]) > 1e-3 {
                    out.lines += 1;
                }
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
/// A closed outline on a plane `offset` along its axis, extruded.
fn outline(plane: &str, offset: f64, points: &[[f64; 2]], extrude: Value) -> Vec<Value> {
    vec![
        json!({"command": "sketch.create", "params": {"plane": plane, "offset": offset.to_string()}}),
        json!({"command": "sketch.line", "params": {"points": points, "closed": true}}),
        json!({"command": "sketch.finish", "params": {}}),
        json!({"command": "solid.extrude", "params": extrude}),
    ]
}
fn disc(radius: f64) -> Value {
    json!({"command": "solid.cylinder", "params": {"base": [0, 0, 0], "radius": radius, "height": 3, "operation": "new", "body_name": "Disc"}})
}
/// A plate with `count` squared holes of 2 mm radius, 6 mm apart, to make its mesh a big one.
fn holed_plate(count: i32) -> Vec<Value> {
    let size = f64::from(count) * 6.0 + 6.0;
    let mut first = hole("Plate", [6.0, 6.0, -1.0], UP, 2.0, 9.0);
    first["params"]["name"] = json!("Hole");
    vec![
        cube("Plate", [0.0, 0.0, 0.0], [size, size, 3.0]),
        first,
        json!({"command": "solid.pattern.rectangular", "params": {"features": ["Hole"], "dir1": [1, 0, 0], "count1": count, "spacing1": 6, "dir2": [0, 1, 0], "count2": count, "spacing2": 6}}),
    ]
}
/// The message for a design that must not export with the usual options.
#[track_caller]
fn refused(test: &str, commands: Value, parts: &[&str]) -> String {
    export(test, commands, parts, json!({})).err().expect("this must not export")
}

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
    assert_eq!((side.outline().radii.as_slice(), side.outline().lines), ([8.0, 8.0].as_slice(), 4));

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
    assert!((38.0..41.0).contains(&x) && (y - 20.0).abs() < 0.005 && (h - 10.0).abs() < 0.005 && w < 9.0, "{:?}", [x, y, w, h]);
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
    assert_eq!((plate.outline().radii.as_slice(), plate.outline().lines), ([10.0; 4].as_slice(), 4));
    assert_eq!(plate.cuts.len(), 2);
    assert!(plate.cuts[0].is_circle(8.0), "{:?}", plate.cuts[0].radii);
    assert_eq!(plate.engraving.len(), 0);
    let round = &parts[1];
    near(round.inside(round.outline()), [0.0, 0.0, 30.0, 30.0]);
    assert_eq!((round.cuts.len(), round.outline().lines, round.engraving.len()), (1, 4, 0));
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
fn recesses_on_both_sides_are_refused_until_a_side_is_chosen() {
    let design = || {
        json!([
            cube("Lid", [0.0, 0.0, 0.0], [80.0, 50.0, 3.0]),
            pocket("Lid", [5.0, 5.0, 2.5], [20.0, 10.0, 5.0]),
            pocket("Lid", [50.0, 30.0, -1.0], [4.0, 4.0, 1.5]),
        ])
    };
    let error = refused("both", design(), &["Lid"]);
    assert!(error.contains("“Lid” has recesses on both sides, and a laser reaches only one."), "{error}");
    let engraved = |side: &str| {
        let parts = export(&format!("both_{side}"), design(), &["Lid"], json!({"both_sides": side})).unwrap();
        assert_eq!(parts[0].engraving.len(), 1);
        parts[0].inside(&parts[0].engraving[0])
    };
    near(engraved("top"), [5.0, 35.0, 20.0, 10.0]);
    // Turned over left to right: x = 50..54 becomes 26..30.
    near(engraved("bottom"), [26.0, 16.0, 4.0, 4.0]);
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
    assert_eq!(parts[0].outline().lines, 4);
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

fn plaque(rows: i32, height: f64) -> Value {
    let mut commands = vec![cube("Plaque", [0.0, 0.0, 0.0], [250.0, 120.0, 3.0]), json!({"command": "sketch.create", "params": {"plane": {"face": [100, 40, 3]}, "name": "Eng"}})];
    for row in 0..rows {
        commands.push(json!({"command": "sketch.text", "params": {"text": "SBG8 6 lines, of i.j: curvy goods & 3", "at": [8, 8 + row * 11], "height": height}}));
    }
    commands.push(json!({"command": "sketch.finish", "params": {}}));
    commands.push(json!({"command": "solid.emboss", "params": {"sketch": "Eng", "depth": 0.2, "mode": "deboss", "face": [1, 1, 3], "targets": ["Plaque"]}}));
    Value::Array(commands)
}

#[test]
fn small_text_engraves_every_letter_however_much_there_is() {
    // One row is read finely and four coarsely. Each must have the same contours four times over.
    for height in [1.5, 6.0] {
        let count = |rows: i32| {
            let parts = export(&format!("text_{rows}_{height}"), plaque(rows, height), &["Plaque"], json!({})).unwrap();
            near(parts[0].inside(parts[0].outline()), [0.0, 0.0, 250.0, 120.0]);
            parts[0].engraving.len()
        };
        assert_eq!((count(1), count(4)), (46, 184), "{height} mm");
    }
}

#[test]
fn more_detail_than_solidcraft_hands_over_is_explained() {
    for (test, design, name) in [("dense_text", plaque(8, 6.0), "Plaque"), ("dense_holes", Value::Array(holed_plate(16)), "Plate")] {
        let error = refused(test, design, &[name]);
        assert!(error.contains(&format!("“{name}” has more detail than SolidCraft lets a plugin read from one body")), "{error}");
    }
}

#[test]
fn fine_grooves_and_polygons_survive_on_a_part_full_of_holes() {
    let mut design = holed_plate(14);
    design.push(pocket("Plate", [9.0, 3.0, 2.5], [40.0, 0.2, 1.0]));
    // Among the holes, a hexagon as small as the coarse circles SolidCraft makes.
    let hexagon: Vec<[f64; 2]> = (0..6).map(|i| f64::from(i) * 60f64.to_radians()).map(|a| [9.0 + 0.9 * a.cos(), 9.0 + 0.9 * a.sin()]).collect();
    design.extend(outline("XY", 0.0, &hexagon, json!({"distance": 3, "operation": "cut", "targets": ["Plate"]})));
    let parts = export("grooves", Value::Array(design), &["Plate"], json!({})).unwrap();
    let plate = &parts[0];
    assert_eq!(plate.engraving.len(), 1);
    near(plate.inside(&plate.engraving[0]), [9.0, 86.8, 40.0, 0.2]);
    assert_eq!(plate.cuts.len(), 14 * 14 + 2);
    assert_eq!(plate.cuts.iter().filter(|c| c.is_circle(2.0)).count(), 14 * 14);
    let hexagons: Vec<_> = plate.cuts.iter().filter(|c| c.lines == 6 && c.radii.is_empty()).collect();
    assert_eq!(hexagons.len(), 1);
    near(plate.inside(hexagons[0]), [8.1, 81.0 - 0.9 * 60f64.to_radians().sin(), 1.8, 1.8 * 60f64.to_radians().sin()]);
}

#[test]
fn a_bar_lies_on_its_thinnest_side_unless_only_another_way_keeps_its_hole() {
    let bar = cube("Bar", [0.0, 0.0, 0.0], [100.0, 10.0, 12.0]);
    let parts = export("bar_plain", json!([bar]), &["Bar"], json!({})).unwrap();
    assert_eq!((parts[0].title.as_str(), parts[0].cuts.len()), ("Bar (10 mm)", 1));
    let parts = export("bar_hole", json!([bar, hole("Bar", [20.0, 5.0, -1.0], UP, 2.5, 20.0)]), &["Bar"], json!({})).unwrap();
    assert_eq!((parts[0].title.as_str(), parts[0].cuts.len()), ("Bar (12 mm)", 2));
    assert!(parts[0].cuts[0].is_circle(2.5));
    near(parts[0].inside(parts[0].outline()), [0.0, 0.0, 100.0, 10.0]);
}

#[test]
fn shapes_that_are_not_sheets_are_refused() {
    let shapes = [
        ("bracket", json!([cube("P", [0.0, 0.0, 0.0], [100.0, 50.0, 60.0]), pocket("P", [-1.0, 3.0, 3.0], [200.0, 100.0, 100.0])]), "isn't a flat part."),
        ("tray", json!([cube("P", [0.0, 0.0, 0.0], [100.0, 60.0, 30.0]), pocket("P", [3.0, 3.0, 3.0], [94.0, 54.0, 100.0])]), "isn't a flat part: it is 30 mm thick with a recess 27 mm deep."),
        (
            "cone",
            json!([{"command": "solid.cone", "params": {"base": [0, 0, 0], "radius": 40, "top_radius": 5, "height": 60, "operation": "new", "body_name": "P"}}]),
            "isn't a flat part.",
        ),
    ];
    for (test, design, message) in shapes {
        let error = refused(test, design, &["P"]);
        assert!(error.contains(&format!("“P” {message}")), "{test}: {error}");
    }
}

#[test]
fn what_a_laser_cannot_make_is_refused_unless_allowed() {
    let plate = || cube("P", [0.0, 0.0, 0.0], [100.0, 60.0, 12.0]);
    let hidden = "has something a laser can't cut from above";
    let raised = "has raised details, which a laser can't make";
    let boss = json!({"command": "solid.cylinder", "params": {"base": [50, 30, 12], "radius": 4, "height": 0.5, "operation": "join", "targets": ["P"]}});
    let designs = [
        ("edge_hole", json!([plate(), hole("P", [50.0, -1.0, 6.0], [0.0, 1.0, 0.0], 3.0, 30.0)]), hidden),
        ("angled_hole", json!([plate(), hole("P", [40.0, 30.0, -5.0], [0.5, 0.0, 0.866], 3.0, 40.0)]), hidden),
        ("steep_hole", json!([plate(), hole("P", [20.0, 30.0, -5.0], [0.8, 0.0, 0.6], 3.0, 60.0)]), hidden),
        ("hollow", json!([plate(), pocket("P", [20.0, 15.0, 4.0], [50.0, 30.0, 4.0])]), hidden),
        ("boss", json!([plate(), boss]), raised),
    ];
    for (test, design, message) in designs {
        let error = refused(test, design.clone(), &["P"]);
        assert!(error.contains(&format!("“P” {message}")), "{test}: {error}");
        // An angled hole opens on both sides.
        let parts = export(test, design, &["P"], json!({"allow_unmakeable": true, "both_sides": "top"})).unwrap_or_else(|e| panic!("{test}: {e}"));
        near(parts[0].inside(parts[0].outline()), [0.0, 0.0, 100.0, 60.0]);
        // The raised boss is left out, not engraved around.
        if test == "boss" {
            assert_eq!((parts[0].cuts.len(), parts[0].engraving.len()), (1, 0));
        }
    }
}

fn v_groove(body: &str, from: f64, to: f64) -> Vec<Value> {
    outline("YZ", from, &[[-1.0, 3.001], [1.0, 3.001], [0.0, 2.0]], json!({"distance": to - from, "operation": "cut", "targets": [body]}))
}

#[test]
fn grooves_are_engraved_wherever_they_run_off_the_part() {
    let mut design = vec![disc(45.0)];
    design.extend(v_groove("Disc", -60.0, 60.0));
    let parts = export("v_disc", Value::Array(design), &["Disc"], json!({})).unwrap();
    assert_eq!((parts[0].cuts.len(), parts[0].engraving.len()), (1, 1));
    assert!(parts[0].cuts[0].is_circle(45.0));
    let [_, y, w, h] = parts[0].inside(&parts[0].engraving[0]);
    assert!((y - 44.0).abs() < 0.01 && (w - 90.0).abs() < 0.01 && (h - 2.0).abs() < 0.01, "{y} {w} {h}");

    let mut design = vec![cube("P", [-50.0, -30.0, 0.0], [100.0, 60.0, 3.0]), hole("P", [0.0, 0.0, -1.0], UP, 5.0, 9.0)];
    design.extend(v_groove("P", -20.0, 20.0));
    let parts = export("v_hole", Value::Array(design), &["P"], json!({})).unwrap();
    // One on each side of the hole.
    assert_eq!((parts[0].cuts.len(), parts[0].engraving.len()), (2, 2));
    assert!(parts[0].cuts[0].is_circle(5.0));

    let ball = json!([cube("P", [0.0, 0.0, 0.0], [100.0, 60.0, 6.0]), hole("P", [-10.0, 2.0, 7.0], [1.0, 0.0, 0.0], 2.0, 200.0)]);
    let parts = export("ball_groove", ball, &["P"], json!({})).unwrap();
    assert_eq!(parts[0].engraving.len(), 1);
    near(parts[0].inside(&parts[0].engraving[0]), [0.0, 58.0 - 3f64.sqrt(), 100.0, 2.0 * 3f64.sqrt()]);
}

#[test]
fn a_bevel_along_part_of_an_edge_is_not_engraved() {
    let mut design = vec![cube("P", [0.0, 0.0, 0.0], [100.0, 60.0, 6.0])];
    design.extend(outline("YZ", 40.0, &[[-1.0, 2.0], [8.0, 7.0], [-1.0, 7.0]], json!({"distance": 20, "operation": "cut", "targets": ["P"]})));
    let parts = export("thumb", Value::Array(design), &["P"], json!({})).unwrap();
    assert_eq!((parts[0].cuts.len(), parts[0].engraving.len()), (1, 0));
    near(parts[0].inside(parts[0].outline()), [0.0, 0.0, 100.0, 60.0]);
}

#[test]
fn curves_stay_arcs_beside_grooves_countersinks_and_rounded_edges() {
    let slot = json!([disc(45.0), pocket("Disc", [-60.0, -2.0, 2.5], [120.0, 4.0, 3.0])]);
    let parts = export("slot", slot, &["Disc"], json!({})).unwrap();
    assert!(parts[0].outline().is_circle(45.0), "{:?}", parts[0].outline().radii);

    let sink = json!([cube("P", [0.0, 0.0, 0.0], [100.0, 60.0, 6.0]), {"command": "solid.hole", "params": {"position": [50, 30, 6], "diameter": 4, "type": "countersink", "cs_diameter": 8}}]);
    let parts = export("sink", sink, &["P"], json!({})).unwrap();
    assert_eq!((parts[0].cuts.len(), parts[0].engraving.len()), (2, 0));
    assert!(parts[0].cuts[0].is_circle(2.0), "{:?}", parts[0].cuts[0].radii);

    let edges = json!([[50, 0, 6], [50, 0, 0], [30, 30, 6], [55, 30, 6], [80, 30, 6], [30, 30, 0], [55, 30, 0], [80, 30, 0]]);
    for radius in [1.0, 2.0] {
        // Turned in space too, so nothing lines up with the axes.
        let design = json!([
            cube("P", [0.0, 0.0, 0.0], [100.0, 60.0, 6.0]),
            {"command": "solid.fillet", "params": {"edges": [[0, 0, 3], [100, 0, 3], [0, 60, 3], [100, 60, 3]], "radius": 8}},
            hole("P", [25.0, 30.0, -1.0], UP, 5.0, 9.0),
            hole("P", [50.0, 30.0, -1.0], UP, 5.0, 9.0),
            hole("P", [75.0, 30.0, -1.0], UP, 5.0, 9.0),
            {"command": "solid.fillet", "params": {"edges": edges, "radius": radius}},
            {"command": "solid.move", "params": {"bodies": ["P"], "axis": [0.3, 0.9, 0.5], "angle": "71 deg", "translate": [5, 6, 7]}},
        ]);
        let parts = export(&format!("rounded_{radius}"), design, &["P"], json!({})).unwrap();
        assert_eq!((parts[0].cuts.len(), parts[0].engraving.len()), (4, 0));
        let round = parts[0].cuts.iter().filter(|c| c.is_circle(5.0)).count();
        assert_eq!((round, parts[0].outline().radii.as_slice(), parts[0].outline().lines), (3, [8.0; 4].as_slice(), 4));
        let [_, _, w, h] = parts[0].outline().bounds();
        assert!((w.max(h) - 100.0).abs() < TOLERANCE && (w.min(h) - 60.0).abs() < TOLERANCE, "{w} {h}");
    }
}

#[test]
fn a_score_line_is_drawn_only_where_no_cut_runs_along_it() {
    let tab = |name: &str, x: f64| cube(name, [x, -8.0, 0.0], [10.0, 9.0, 6.0]);
    let design = json!([
        cube("P", [0.0, 0.0, 0.0], [100.0, 60.0, 6.0]),
        tab("T1", 20.0),
        tab("T2", 60.0),
        {"command": "solid.combine", "params": {"target": "P", "tools": ["T1", "T2"], "operation": "join"}},
        pocket("P", [-1.0, 0.0, 5.5], [102.0, 20.0, 5.0]),
    ]);
    let parts = export("tabs", design, &["P"], json!({"engraving": "outline"})).unwrap();
    let mut lines: Vec<_> = parts[0].scores.iter().map(|c| parts[0].inside(c)).collect();
    lines.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));
    // The far edge of the recess, then the two stretches across the tabs' roots.
    assert_eq!(lines.len(), 3);
    near(lines[0], [0.0, 40.0, 100.0, 0.0]);
    near(lines[1], [20.0, 60.0, 10.0, 0.0]);
    near(lines[2], [60.0, 60.0, 10.0, 0.0]);

    let design = json!([
        cube("P", [0.0, 0.0, 0.0], [100.0, 60.0, 6.0]),
        pocket("P", [-1.0, -1.0, -1.0], [31.0, 21.0, 9.0]),
        pocket("P", [-1.0, 20.0, 5.5], [102.0, 10.0, 5.0]),
    ]);
    let parts = export("notch", design, &["P"], json!({"engraving": "outline"})).unwrap();
    let mut lines: Vec<_> = parts[0].scores.iter().map(|c| parts[0].inside(c)).collect();
    lines.sort_by(|a, b| a[1].total_cmp(&b[1]));
    assert_eq!(lines.len(), 2);
    near(lines[0], [0.0, 30.0, 100.0, 0.0]);
    near(lines[1], [30.0, 40.0, 70.0, 0.0]);
}

#[test]
fn outlines_show_the_steps_inside_a_recess() {
    let plate = || cube("P", [0.0, 0.0, 0.0], [100.0, 60.0, 6.0]);
    let island = json!({"command": "solid.box", "params": {"length": 10, "width": 10, "height": 0.8, "corner": [20, 15, 5], "operation": "join", "targets": ["P"]}});
    let designs = [
        ("deeper", json!([plate(), pocket("P", [10.0, 10.0, 5.5], [50.0, 30.0, 5.0]), pocket("P", [20.0, 15.0, 5.0], [20.0, 10.0, 5.0])]), [20.0, 35.0, 20.0, 10.0]),
        ("island", json!([plate(), pocket("P", [10.0, 10.0, 5.0], [50.0, 30.0, 5.0]), island]), [20.0, 35.0, 10.0, 10.0]),
    ];
    for (test, design, inner) in designs {
        let parts = export(test, design, &["P"], json!({"engraving": "outline"})).unwrap();
        let mut found: Vec<_> = parts[0].scores.iter().map(|c| parts[0].inside(c)).collect();
        found.sort_by(|a, b| b[2].total_cmp(&a[2]));
        assert_eq!(found.len(), 2, "{test}");
        near(found[0], [10.0, 20.0, 50.0, 30.0]);
        near(found[1], inner);
    }
}

#[test]
fn parts_may_touch_when_the_gap_is_zero() {
    let parts = export("touching", json!([cube("A", [0.0, 0.0, 0.0], [20.0, 20.0, 3.0])]), &["A"], json!({"copies": 4, "gap": 0})).unwrap();
    let mut corners: Vec<_> = parts.iter().map(|p| p.outline().bounds()).collect();
    corners.sort_by(|a, b| a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0])));
    assert_eq!(corners.len(), 4);
    for (corner, place) in corners.iter().zip([[1.0, 1.0], [21.0, 1.0], [1.0, 21.0], [21.0, 21.0]]) {
        near(*corner, [place[0], place[1], 20.0, 20.0]);
    }
}

#[test]
fn an_imported_mesh_exports() {
    let (script, design, stl, imported) = (file("source", "json"), file("source", "sc"), file("source", "stl"), file("imported", "sc"));
    let commands = json!([cube("P", [0.0, 0.0, 0.0], [80.0, 50.0, 3.0]), hole("P", [20.0, 20.0, -1.0], UP, 5.0, 9.0), pocket("P", [40.0, 10.0, 2.5], [20.0, 10.0, 5.0])]);
    std::fs::write(&script, json!({"commands": commands}).to_string()).unwrap();
    cli(&["run", &script, "--save", &design, "--quiet", "--param-check", "strict"]).unwrap();
    cli(&["run", "--in", &design, "--out", &stl, "--quiet"]).unwrap();
    cli(&["run", "--in", &stl, "--save", &imported, "--quiet"]).unwrap();
    let names: Value = serde_json::from_str(&cli(&["exec", "--in", &imported, "inspect.measure", r#"{"names_only":true}"#]).unwrap()).unwrap();
    let name = names["bodies"][0]["name"].as_str().unwrap();
    let parts = export_design("imported", &imported, &[name], json!({})).unwrap();
    assert_eq!((parts[0].cuts.len(), parts[0].engraving.len()), (2, 1));
    near(parts[0].inside(parts[0].outline()), [0.0, 0.0, 80.0, 50.0]);
    near(parts[0].inside(&parts[0].engraving[0]), [40.0, 30.0, 20.0, 10.0]);
}

fn save_set(name: &str, items: Value) -> Value {
    json!({"command": "named_selection.save", "params": {"name": name, "items": items}})
}
fn titles(parts: &[Part]) -> Vec<&str> {
    parts.iter().map(|p| p.title.as_str()).collect()
}

#[test]
fn a_named_selection_exports_its_bodies_and_components_even_once_renamed() {
    let test = "set";
    let parts = export(
        test,
        json!([
            cube("Base", [0.0, 0.0, 0.0], [60.0, 40.0, 3.0]),
            cube("Lid", [0.0, 60.0, 0.0], [50.0, 30.0, 3.0]),
            cube("Other", [0.0, 120.0, 0.0], [10.0, 10.0, 3.0]),
            {"command": "component.create", "params": {"name": "Leg"}},
            cube("Panel", [200.0, 0.0, 0.0], [20.0, 10.0, 5.0]),
            {"command": "component.create", "params": {"name": "Inner"}},
            cube("Nested", [300.0, 0.0, 0.0], [12.0, 12.0, 5.0]),
            {"command": "component.activate", "params": {"component": 0}},
            {"command": "occurrence.copy", "params": {"component": "Leg", "translate": [0, 100, 0]}},
            {"command": "select.set", "params": {"items": [{"type": "body", "name": "Base"}, {"type": "body", "name": "Lid"}]}},
            {"command": "named_selection.save", "params": {"name": "3 mm ply"}},
            {"command": "body.rename", "params": {"body": "Lid", "name": "Cover"}},
        ]),
        &[],
        json!({"set": "3 mm ply"}),
    )
    .unwrap();
    assert_eq!(titles(&parts), ["Base (3 mm)", "Cover (3 mm)"]);
    near(parts[1].inside(parts[1].outline()), [0.0, 0.0, 50.0, 30.0]);

    // The placements' ids are SolidCraft's to choose, so read them from the design.
    let design = scratch().join("set.sc").to_str().unwrap().to_owned();
    let list: Value = serde_json::from_str(&cli(&["exec", "--in", &design, "component.list", "{}"]).unwrap()).unwrap();
    let placed = |name: &str| {
        let all = list["components"].as_array().unwrap().iter().flat_map(|c| c["children"].as_array().unwrap());
        all.into_iter().find(|o| o["name"] == name).unwrap_or_else(|| panic!("{list}"))["id"].clone()
    };
    let (first, second, inner) = (placed("Leg:1"), placed("Leg:2"), placed("Inner:1"));
    let (script, with_sets) = (file("set_components", "json"), file("set_components", "sc"));
    let commands = [
        // The panel is in the component and picked by itself too, but is one part.
        save_set("One leg", json!([{"type": "occurrence", "path": [second]}, {"type": "body", "name": "Panel (Leg:2)"}])),
        save_set("Inside", json!([{"type": "occurrence", "path": [first, inner]}])),
    ];
    std::fs::write(&script, json!({"commands": commands}).to_string()).unwrap();
    cli(&["run", &script, "--in", &design, "--save", &with_sets, "--quiet", "--param-check", "strict"]).unwrap();
    let parts = export_design("set_leg", &with_sets, &[], json!({"set": "One leg"})).unwrap();
    assert_eq!(titles(&parts), ["Panel (Leg:2) (5 mm)", "Nested (Leg:2/Inner:1) (5 mm)"]);
    let parts = export_design("set_inside", &with_sets, &[], json!({"set": "Inside"})).unwrap();
    assert_eq!(titles(&parts), ["Nested (5 mm)"]);
}

#[test]
fn a_named_selection_that_lost_a_part_is_refused_even_if_its_name_was_taken() {
    let lid = json!([{"type": "body", "name": "Base"}, {"type": "body", "name": "Lid"}]);
    let mut design = vec![
        cube("Base", [0.0, 0.0, 0.0], [60.0, 40.0, 3.0]),
        cube("Lid", [60.0, 0.0, 0.0], [50.0, 40.0, 3.0]),
        save_set("Ply", lid),
        json!({"command": "solid.combine", "params": {"target": "Base", "tools": ["Lid"], "operation": "join"}}),
    ];
    let message = "“Lid” is no longer in the design. Update the named selection “Ply”.";
    let error = export("set_lost", Value::Array(design.clone()), &[], json!({"set": "Ply"})).err().unwrap();
    assert!(error.contains(message), "{error}");
    design.push(cube("Lid", [0.0, 100.0, 0.0], [5.0, 5.0, 3.0]));
    let error = export("set_taken", Value::Array(design), &[], json!({"set": "Ply"})).err().unwrap();
    assert!(error.contains(message), "{error}");
}

#[test]
fn a_named_selection_that_does_not_exist_or_has_no_bodies_is_refused() {
    let design = json!([cube("Base", [0.0, 0.0, 0.0], [60.0, 40.0, 3.0]), save_set("Face", json!([{"type": "face", "body": "Base", "index": 0}]))]);
    for set in ["Gone", "Face"] {
        let error = export(&format!("set_{set}"), design.clone(), &[], json!({"set": set})).err().unwrap();
        assert!(error.contains("`set` is outside the dialog hook's available choices"), "{error}");
    }
    let error = export("set_none", design, &[], json!({})).err().unwrap();
    assert!(error.contains("has too few items"), "{error}");
}

#[test]
fn the_svg_says_where_and_when_it_came_from() {
    let parameter = |name: &str, expression: &str, unit: &str, favorite: bool| json!({"command": "parameters.add", "params": {"name": name, "expression": expression, "unit": unit, "favorite": favorite}});
    let design = json!([
        cube("Base", [0.0, 0.0, 0.0], [60.0, 40.0, 3.0]),
        {"command": "document.metadata.set", "params": {"values": {"part_number": "PN-7", "revision": "C", "author": "A & B", "material": "Birch"}}},
        parameter("serial", "S/N \"42\"", "text", true),
        parameter("wall", "3", "mm", true),
        parameter("count", "7", "", true),
        parameter("secret", "9", "mm", false),
        save_set("Ply <3>", json!([{"type": "body", "name": "Base"}])),
    ]);
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let before = now();
    export("record", design.clone(), &[], json!({"set": "Ply <3>"})).unwrap();
    let after = now();
    let svg = std::fs::read_to_string(scratch().join("record.svg")).unwrap();
    let element = svg.lines().find(|l| l.starts_with("<export ")).unwrap();

    let stamp = element.split(" date=\"").nth(1).unwrap().split('"').next().unwrap();
    let seconds = |now: u64| format!("{:02}:{:02}:{:02}Z", now / 3600 % 24, now / 60 % 60, now % 60);
    assert!((before..=after).any(|t| stamp.ends_with(&seconds(t))) && stamp.len() == "2026-12-30T00:00:00Z".len(), "{stamp}");
    let version = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("dist/flatpack/plugin.json")).unwrap();
    let version = serde_json::from_str::<Value>(&version).unwrap()["version"].as_str().unwrap().to_owned();
    assert_eq!(
        element,
        format!(
            "<export xmlns=\"https://github.com/sethvoltz/solidcraft-flatpack-laser\" flatpack=\"{version}\" date=\"{stamp}\" design=\"record\" set=\"Ply &lt;3&gt;\" part-number=\"PN-7\" author=\"A &amp; B\" material=\"Birch\">"
        )
    );
    let parameters: Vec<_> = svg.lines().filter(|l| l.starts_with("<parameter ")).collect();
    assert_eq!(
        parameters,
        [
            "<parameter name=\"wall\" value=\"3\" unit=\"mm\"/>",
            "<parameter name=\"count\" value=\"7\"/>",
            "<parameter name=\"serial\" value=\"S/N &quot;42&quot;\"/>",
        ]
    );
    assert_eq!(svg.matches("class=\"label\"").count(), 1);

    // Without the label the page is only as big as the part, and the metadata stays.
    export("record_plain", design, &[], json!({"set": "Ply <3>", "label": false})).unwrap();
    let plain = std::fs::read_to_string(scratch().join("record_plain.svg")).unwrap();
    assert!(plain.contains("width=\"62mm\" height=\"42mm\""), "{plain}");
    assert_eq!((plain.matches("class=\"label\"").count(), plain.matches("<export ").count()), (0, 1));
}
