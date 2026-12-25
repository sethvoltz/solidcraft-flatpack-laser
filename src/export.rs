//! Reads the chosen bodies from the open design and exports them.

use crate::geometry::{FlatPart, Mesh, Problem, flatten};
use crate::sheet::{Item, svg};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;

/// How far a line may stray from the curve it stands for, in mm.
const FINE: f64 = 0.01;
const COARSE: f64 = 0.1;
/// The most `model.mesh` returns. Asking for more stops the whole export, even if the error is
/// caught, so a detailed body is counted, then read coarsely, first.
const MAX_VERTICES: f64 = 8192.0;
const MAX_TRIANGLES: f64 = 16384.0;

#[derive(Debug)]
pub enum Failure<E> {
    /// The app refused a command.
    Host(E),
    /// Something to tell the user.
    Message(String),
}

#[derive(Deserialize)]
struct Options {
    parts: Vec<Pick>,
    #[serde(default = "five")]
    gap: f64,
    #[serde(default = "one")]
    copies: usize,
    #[serde(default)]
    engraving: Engraving,
    #[serde(default)]
    ignore_back: bool,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Engraving {
    #[default]
    Fill,
    Outline,
}
fn five() -> f64 {
    5.0
}
fn one() -> usize {
    1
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
    faces: f64,
    #[serde(default)]
    face_types: HashMap<String, f64>,
}
impl Size {
    /// A closed mesh has two triangles for each corner of the body, and SolidCraft adds about 2.4
    /// for each curved face even at its coarsest (measured on engraved text).
    fn fewest_triangles(&self) -> f64 {
        let flat = self.face_types.get("plane").copied().unwrap_or(self.faces);
        2.0 * self.vertices + 2.4 * (self.faces - flat)
    }
}

fn parse<T: DeserializeOwned, E>(text: &str) -> Result<T, Failure<E>> {
    serde_json::from_str(text).map_err(|e| Failure::Message(format!("SolidCraft sent something this plugin can't read ({e})")))
}

/// The tolerance to ask for, given the size of the coarse mesh. A curve needs √10 times the points
/// for a tenth of the tolerance.
fn best_tolerance(vertices: usize, triangles: usize) -> f64 {
    let room = (MAX_VERTICES / vertices as f64).min(MAX_TRIANGLES / triangles as f64) / 1.1;
    (COARSE / (room * room)).clamp(FINE, COARSE)
}

pub fn export<E>(options: &str, run: &mut dyn FnMut(&str, Value) -> Result<String, E>) -> Result<String, Failure<E>> {
    let options: Options = parse(options)?;
    let mut call = |command: &str, args: Value| run(command, args).map_err(Failure::Host);

    // A body in a second copy of its component has a name of its own, "Lid (Box:2)", but only the
    // original can be read.
    let bodies: Bodies = parse(&call("inspect.measure", json!({"names_only": true}))?)?;
    let definitions: HashMap<_, _> = bodies.bodies.into_iter().map(|b| (b.name, b.definition)).collect();

    let known: Vec<_> = options.parts.iter().map(|p| &p.name).filter(|n| definitions.contains_key(*n)).collect();
    let sizes = if known.is_empty() { Sizes { bodies: vec![] } } else { parse(&call("inspect.measure", json!({"bodies": known}))?)? };

    let mut flat: HashMap<String, Option<(FlatPart, f64)>> = HashMap::new();
    let mut placed: Vec<(String, String)> = vec![];
    let mut problems: Vec<String> = vec![];
    for pick in &options.parts {
        let Some(body) = definitions.get(&pick.name) else {
            problems.push(format!("“{}” is no longer in the design.", pick.name));
            continue;
        };
        placed.push((pick.name.clone(), body.clone()));
        if flat.contains_key(body) {
            continue;
        }
        if sizes.bodies.iter().any(|s| s.name == pick.name && s.fewest_triangles() > MAX_TRIANGLES) {
            problems.push(format!(
                "“{}” has more detail than SolidCraft lets a plugin read from one body: about 160 characters of engraved text. Use less engraving on it, or split it into two bodies.",
                pick.name
            ));
            continue;
        }
        let mut read = |tolerance: f64| -> Result<Mesh, Failure<E>> {
            let reply: MeshReply = parse(&call("model.mesh", json!({"body": body, "tolerance": tolerance}))?)?;
            Ok(Mesh { positions: reply.positions, triangles: reply.triangles })
        };
        let mut mesh = read(COARSE)?;
        let mut tolerance = best_tolerance(mesh.positions.len(), mesh.triangles.len());
        if tolerance < 0.8 * COARSE {
            mesh = read(tolerance)?;
        } else {
            // Not worth reading again.
            tolerance = COARSE;
        }
        let part = match flatten(&mesh, tolerance, options.ignore_back) {
            Ok(part) => Some((part, tolerance)),
            Err(Problem::NotFlat) => {
                problems.push(format!("“{}” isn't a flat part.", pick.name));
                None
            }
            Err(Problem::EngravedOnBothSides) => {
                problems.push(format!(
                    "“{}” has recesses on both sides, and a laser reaches only one. Turn on “Ignore recesses on the back” to engrave the side with more.",
                    pick.name
                ));
                None
            }
        };
        flat.insert(body.clone(), part);
    }
    if !problems.is_empty() {
        return Err(Failure::Message(problems.join(" ")));
    }

    let mut items = vec![];
    for (name, body) in &placed {
        if let Some(Some((part, tolerance))) = flat.get(body) {
            for _ in 0..options.copies {
                items.push(Item { name: name.clone(), part, tolerance: *tolerance });
            }
        }
    }
    Ok(svg(&items, options.gap, matches!(options.engraving, Engraving::Outline)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for SolidCraft with one 10 x 10 x 2 box, and records the commands it gets.
    fn run(options: Value, log: &mut Vec<String>) -> Result<String, Failure<String>> {
        export(&options.to_string(), &mut |command, args| {
            log.push(format!("{command} {args}"));
            Ok(match command {
                "inspect.measure" if args.get("names_only").is_some() => r#"{"bodies":[{"name":"Lid","definition":"Lid"},{"name":"Lid (Box:2)","definition":"Lid"}]}"#.into(),
                "inspect.measure" => r#"{"bodies":[{"name":"Lid","vertices":8,"faces":6,"face_types":{"plane":6}}]}"#.to_string(),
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
        let svg = run(json!({"parts": [{"name": "Lid"}, {"name": "Lid (Box:2)"}]}), &mut log).unwrap();
        assert_eq!(
            log,
            [
                r#"inspect.measure {"names_only":true}"#,
                r#"inspect.measure {"bodies":["Lid","Lid (Box:2)"]}"#,
                r#"model.mesh {"body":"Lid","tolerance":0.1}"#,
                r#"model.mesh {"body":"Lid","tolerance":0.01}"#,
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
    fn detailed_bodies_get_the_finest_tolerance_that_fits() {
        assert_eq!(best_tolerance(500, 1000), FINE);
        assert_eq!(best_tolerance(8000, 15900), COARSE);
        let middle = best_tolerance(3000, 6000);
        assert!((0.016..0.017).contains(&middle), "{middle}");
    }
}
