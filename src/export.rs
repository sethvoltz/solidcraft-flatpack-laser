//! Reads the chosen bodies from the open design and exports them.

use crate::geometry::{BothSides, Choices, Mesh, Problem, flatten, is_plain_sheet};
use crate::path::{Curves, number};
use crate::record::{Design, Parameters, Record};
use crate::sets::{Components, Sets, Shown};
use crate::sheet::{Drawing, svg};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// How far a line may stray from the curve it stands for, in mm, coarsest first. Between one and
/// the next SolidCraft at most doubles the points along a curve. Circles come out exact at any.
const TOLERANCES: [f64; 3] = [0.1, 0.035, 0.01];
/// The most `model.mesh` returns. Asking for more ends the whole export, even if the error is
/// caught, so each finer mesh is only asked for when it is sure to fit.
const MAX_TRIANGLES: f64 = 16384.0;
/// A reply over 1 MiB ends the export too. A circular edge takes about 250 bytes.
const MAX_CIRCULAR: f64 = 2000.0;

#[derive(Debug)]
pub enum Failure<E> {
    /// The app refused a command.
    Host(E),
    /// Something to tell the user.
    Message(String),
}

#[derive(Deserialize)]
struct Options {
    /// The named selection to export, or empty for the bodies in `parts`.
    #[serde(default)]
    set: String,
    #[serde(default)]
    parts: Vec<Pick>,
    #[serde(default = "five")]
    gap: f64,
    /// JSON may write a whole number as 2.0.
    #[serde(default = "one")]
    copies: f64,
    #[serde(default)]
    engraving: Engraving,
    #[serde(default)]
    both_sides: SideOption,
    #[serde(default)]
    allow_unmakeable: bool,
    #[serde(default = "yes")]
    label: bool,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Engraving {
    #[default]
    Fill,
    Outline,
}
#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum SideOption {
    #[default]
    Stop,
    Top,
    Bottom,
}
fn five() -> f64 {
    5.0
}
fn one() -> f64 {
    1.0
}
fn yes() -> bool {
    true
}
#[derive(Deserialize)]
struct Pick {
    name: String,
}

#[derive(Deserialize)]
struct MeshReply {
    positions: Vec<[f64; 3]>,
    triangles: Vec<[usize; 3]>,
}
#[derive(Deserialize)]
struct Bodies {
    bodies: Vec<Body>,
}
#[derive(Deserialize)]
struct Body {
    name: String,
    definition: String,
}

#[derive(Deserialize)]
struct Sizes {
    bodies: Vec<Size>,
}
#[derive(Deserialize)]
struct Size {
    name: String,
    #[serde(default)]
    vertices: f64,
    #[serde(default)]
    face_types: HashMap<String, f64>,
}
impl Size {
    fn faces(&self, kinds: &[&str]) -> f64 {
        kinds.iter().filter_map(|k| self.face_types.get(*k)).sum()
    }
    /// About the fewest triangles in the coarsest mesh. A closed mesh has two for each corner, and
    /// SolidCraft adds about 2.4 for each free-form face and at least this many along circles.
    fn fewest_triangles(&self, circular: &[f64]) -> f64 {
        let sides = |length: &f64| {
            let radius = length / std::f64::consts::TAU;
            let least = std::f64::consts::PI / (1.0 - (TOLERANCES[0] / radius).min(1.0)).acos();
            [4.0, 8.0, 16.0, 24.0, 32.0, 48.0, 64.0].into_iter().find(|s| *s >= least).unwrap_or(64.0)
        };
        2.0 * self.vertices + 2.4 * self.faces(&["other", "spline"]) + 2.0 * circular.iter().map(|l| sides(l) - 1.0).sum::<f64>() + 4.0 * self.faces(&["cylinder"])
    }
}

#[derive(Deserialize)]
struct Edges {
    matches: Vec<Edge>,
}
#[derive(Deserialize)]
struct Edge {
    length: f64,
}

fn parse<T: DeserializeOwned, E>(text: &str) -> Result<T, Failure<E>> {
    serde_json::from_str(text).map_err(|e| Failure::Message(format!("SolidCraft sent something this plugin can't read ({e})")))
}

fn explain(name: &str, problem: Problem) -> String {
    match problem {
        Problem::NotFlat => format!("“{name}” isn't a flat part."),
        Problem::EngravedOnBothSides => format!("“{name}” has recesses on both sides, and a laser reaches only one. Choose one under Recesses on both sides."),
        Problem::Hidden => {
            format!("“{name}” has something a laser can't cut from above, such as a hole in its edge, an angled hole or a hollow. Turn on Allow what a laser can't make to export only what shows from above.")
        }
        Problem::Raised => format!("“{name}” has raised details, which a laser can't make. Turn on Allow what a laser can't make to leave them out."),
        Problem::Deep(depth, thickness) => format!(
            "“{name}” isn't a flat part: it is {} mm thick with a recess {} mm deep. Turn on Allow what a laser can't make to engrave the recess anyway.",
            round(thickness),
            round(depth)
        ),
    }
}
fn round(v: f64) -> String {
    number((v * 100.0).round() / 100.0)
}

/// The export dialog's changes to its own fields.
pub fn dialog<E>(run: &mut dyn FnMut(&str, Value) -> Result<String, E>) -> Result<String, Failure<E>> {
    let sets: Sets = parse(&run("named_selection.list", json!({})).map_err(Failure::Host)?)?;
    Ok(sets.choices().to_string())
}

/// `now` is in seconds since 1970, or 0 if it isn't known.
pub fn export<E>(options: &str, now: u64, run: &mut dyn FnMut(&str, Value) -> Result<String, E>) -> Result<String, Failure<E>> {
    let options: Options = serde_json::from_str(options).map_err(|e| Failure::Message(format!("The export options aren't valid: {e}.")))?;
    let mut call = |command: &str, args: Value| run(command, args).map_err(Failure::Host);
    let choices = Choices {
        both_sides: match options.both_sides {
            SideOption::Stop => BothSides::Stop,
            SideOption::Top => BothSides::Top,
            SideOption::Bottom => BothSides::Bottom,
        },
        allow_unmakeable: options.allow_unmakeable,
    };

    let picks: Vec<String> = if options.set.is_empty() {
        options.parts.into_iter().map(|p| p.name).collect()
    } else {
        #[derive(Deserialize)]
        struct Inspected {
            bodies: Vec<Shown>,
        }
        let sets: Sets = parse(&call("named_selection.list", json!({}))?)?;
        let inspected: Inspected = parse(&call("document.inspect", json!({"timeline": false, "sketches": false}))?)?;
        let components: Option<Components> =
            if sets.has_components(&options.set) { Some(parse(&call("component.list", json!({"compact": true, "bodies": true}))?)?) } else { None };
        sets.parts(&options.set, &inspected.bodies, components.as_ref()).map_err(Failure::Message)?
    };

    // A body in a second copy of its component has a name of its own, "Lid (Box:2)", but only the
    // original can be read.
    let bodies: Bodies = parse(&call("inspect.measure", json!({"names_only": true}))?)?;
    let definitions: HashMap<_, _> = bodies.bodies.into_iter().map(|b| (b.name, b.definition)).collect();
    let mut seen = HashSet::new();
    let picked: Vec<&String> = picks.iter().filter(|n| seen.insert(*n)).collect();
    let mut problems: Vec<String> = picked.iter().filter(|n| !definitions.contains_key(**n)).map(|n| format!("“{n}” is no longer in the design.")).collect();
    let known: Vec<&String> = picked.into_iter().filter(|n| definitions.contains_key(*n)).collect();
    let sizes = if known.is_empty() { Sizes { bodies: vec![] } } else { parse(&call("inspect.measure", json!({"bodies": known}))?)? };

    let mut drawings: HashMap<&String, Option<Drawing>> = HashMap::new();
    for name in &known {
        let body = &definitions[*name];
        if drawings.contains_key(body) {
            continue;
        }
        drawings.insert(body, None);
        let size = sizes.bodies.iter().find(|s| s.name == **name);

        let mut circular = None;
        // An imported mesh has no edges to list, only facets.
        if size.is_none_or(|s| s.faces(&["mesh"]) == 0.0 && 4.0 * s.faces(&["cylinder", "cone", "sphere", "torus"]) < MAX_CIRCULAR) {
            let edges: Edges = parse(&call("model.select", json!({"kind": "edge", "body": body, "type": "circle"}))?)?;
            circular = Some(edges.matches.into_iter().map(|e| e.length).collect::<Vec<f64>>());
        }
        // Real meshes run a few percent over this estimate.
        if size.is_some_and(|s| 1.05 * s.fewest_triangles(circular.as_deref().unwrap_or_default()) > MAX_TRIANGLES) {
            problems.push(format!(
                "“{name}” has more detail than SolidCraft lets a plugin read from one body: about 160 characters of engraved text, or 220 holes. Split it into two bodies or simplify it."
            ));
            continue;
        }
        let mut read = |tolerance: f64| -> Result<Mesh, Failure<E>> {
            let reply: MeshReply = parse(&call("model.mesh", json!({"body": body, "tolerance": tolerance}))?)?;
            Ok(Mesh { positions: reply.positions, triangles: reply.triangles })
        };
        let mut tolerance = TOLERANCES[0];
        let mut mesh = read(tolerance)?;
        // Twice the points along each curve is twice the triangles, or four times on a surface
        // that curves both ways, with some to spare.
        let growth = if is_plain_sheet(&mesh) { 2.3 } else { 4.5 };
        for finer in &TOLERANCES[1..] {
            if mesh.triangles.len() as f64 * growth > MAX_TRIANGLES {
                break;
            }
            tolerance = *finer;
            mesh = read(tolerance)?;
        }
        match flatten(&mesh, tolerance, choices) {
            Ok(part) => {
                let curves = Curves { tolerance, circular: circular.as_deref() };
                drawings.insert(body, Some(Drawing::new(&part, &curves, matches!(options.engraving, Engraving::Outline))));
            }
            Err(problem) => problems.push(explain(name, problem)),
        }
    }
    if !problems.is_empty() {
        return Err(Failure::Message(problems.join(" ")));
    }

    let mut items = vec![];
    for name in known {
        if let Some(Some(drawing)) = drawings.get(&definitions[name]) {
            items.extend((0..options.copies as usize).map(|_| (name.as_str(), drawing)));
        }
    }
    let design: Design = parse(&call("document.inspect", json!({"timeline": false, "sketches": false, "bodies": false}))?)?;
    let parameters: Parameters = parse(&call("parameters.list", json!({"favorites": true}))?)?;
    Ok(svg(&items, options.gap, &Record { design, parameters, set: options.set, now }, options.label))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for SolidCraft with one 10 x 10 x 2 box, and records the commands it gets.
    fn run(options: Value, log: &mut Vec<String>) -> Result<String, Failure<String>> {
        export(&options.to_string(), 1_798_761_599, &mut |command, args| {
            log.push(format!("{command} {args}"));
            Ok(match command {
                "inspect.measure" if args.get("names_only").is_some() => r#"{"bodies":[{"name":"Lid","definition":"Lid"},{"name":"Lid (Box:2)","definition":"Lid"}]}"#.into(),
                "inspect.measure" => r#"{"bodies":[{"name":"Lid","vertices":8,"face_types":{"plane":6}}]}"#.to_string(),
                "model.select" => r#"{"matches":[]}"#.into(),
                "document.inspect" => r#"{"name":"Box"}"#.into(),
                "parameters.list" => r#"{"parameters":[]}"#.into(),
                _ => json!({
                    "positions": [[0,0,0],[10,0,0],[10,10,0],[0,10,0],[0,0,2],[10,0,2],[10,10,2],[0,10,2]],
                    "triangles": [[0,2,1],[0,3,2],[4,5,6],[4,6,7],[0,1,5],[0,5,4],[1,2,6],[1,6,5],[2,3,7],[2,7,6],[3,0,4],[3,4,7]]
                })
                .to_string(),
            })
        })
    }

    #[test]
    fn a_body_placed_twice_is_read_once_and_cut_twice() {
        let mut log = vec![];
        let svg = run(json!({"parts": [{"name": "Lid"}, {"name": "Lid (Box:2)"}], "label": false}), &mut log).unwrap();
        assert_eq!(
            log,
            [
                r#"inspect.measure {"names_only":true}"#,
                r#"inspect.measure {"bodies":["Lid","Lid (Box:2)"]}"#,
                r#"model.select {"body":"Lid","kind":"edge","type":"circle"}"#,
                r#"model.mesh {"body":"Lid","tolerance":0.1}"#,
                r#"model.mesh {"body":"Lid","tolerance":0.035}"#,
                r#"model.mesh {"body":"Lid","tolerance":0.01}"#,
                r#"document.inspect {"bodies":false,"sketches":false,"timeline":false}"#,
                r#"parameters.list {"favorites":true}"#,
            ]
        );
        assert_eq!(svg.matches("class=\"cut\"").count(), 2);
        assert!(svg.contains(r#"width="12mm" height="27mm" viewBox="0 0 12 27""#), "{svg}");
    }

    #[test]
    fn a_body_deleted_since_it_was_picked_is_named() {
        match run(json!({"parts": [{"name": "Gone"}]}), &mut vec![]) {
            Err(Failure::Message(text)) => assert_eq!(text, "“Gone” is no longer in the design."),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_body_picked_twice_is_cut_once_and_whole_numbers_may_have_a_point() {
        let svg = run(json!({"parts": [{"name": "Lid"}, {"name": "Lid"}], "copies": 2.0}), &mut vec![]).unwrap();
        assert_eq!(svg.matches("class=\"cut\"").count(), 2);
    }

    #[test]
    fn detail_is_estimated_close_to_what_solidcraft_makes() {
        // 210 holes of 4 mm mesh to 15,344 triangles, which fits, and 225 to 16,394, which doesn't.
        let plate = |holes: f64| {
            let size = Size { name: String::new(), vertices: 8.0 + 2.0 * holes, face_types: [("plane".into(), 6.0), ("cylinder".into(), holes)].into() };
            1.05 * size.fewest_triangles(&vec![12.566; 2 * holes as usize])
        };
        assert!(plate(210.0) < MAX_TRIANGLES && plate(240.0) > MAX_TRIANGLES, "{} {}", plate(210.0), plate(240.0));
    }
}
