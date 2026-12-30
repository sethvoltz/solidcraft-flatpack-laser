//! Reads the design's named selections, which hold the parts for a repeatable export.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The most choices SolidCraft takes for a field.
const MAX_CHOICES: usize = 256;

#[derive(Deserialize)]
pub struct Sets {
    selections: Vec<Set>,
}
#[derive(Deserialize)]
struct Set {
    name: String,
    items: Vec<Item>,
}
#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    name: String,
    /// The feature that made the body.
    made_by: Option<u64>,
    #[serde(default)]
    gone: bool,
    /// For a component, the placements from the top of the design down to it.
    #[serde(default)]
    path: Vec<u64>,
}
impl Item {
    fn is_part(&self) -> bool {
        self.kind == "body" || self.kind == "occurrence"
    }
}

/// A body in the design as shown, from `document.inspect`.
#[derive(Deserialize)]
pub struct Shown {
    name: String,
    feature: Option<u64>,
}

#[derive(Deserialize)]
pub struct Components {
    components: Vec<Component>,
}
#[derive(Deserialize)]
struct Component {
    id: u64,
    #[serde(default)]
    bodies: Vec<String>,
    /// The placements inside it.
    #[serde(default)]
    children: Vec<u64>,
    #[serde(default)]
    occurrences: Vec<Placement>,
}
#[derive(Deserialize)]
struct Placement {
    id: u64,
    name: String,
}

impl Components {
    fn placed(&self, id: u64) -> Option<(&Component, &str)> {
        self.components.iter().find_map(|c| c.occurrences.iter().find(|o| o.id == id).map(|o| (c, o.name.as_str())))
    }

    /// The bodies in a placed component and the components inside it, by the names SolidCraft shows.
    fn bodies(&self, path: &[u64], shown: &HashMap<&str, Option<u64>>, found: &mut Vec<String>) -> Option<()> {
        let names: Vec<&str> = path.iter().map(|id| self.placed(*id).map(|p| p.1)).collect::<Option<_>>()?;
        // The placements must still be inside one another.
        let mut parent = self.components.iter().find(|c| c.id == 0)?;
        for id in path {
            if !parent.children.contains(id) {
                return None;
            }
            parent = self.placed(*id)?.0;
        }
        for body in &parent.bodies {
            // Only the first placement's bodies go by their plain names.
            let full = format!("{body} ({})", names.join("/"));
            found.push(if shown.contains_key(full.as_str()) { full } else { body.clone() });
        }
        for child in &parent.children {
            self.bodies(&[path, &[*child]].concat(), shown, found)?;
        }
        Some(())
    }
}

impl Sets {
    /// Whether a set has a component in it, so that `parts` needs the components.
    pub fn has_components(&self, set: &str) -> bool {
        self.selections.iter().any(|s| s.name == set && s.items.iter().any(|i| i.kind == "occurrence"))
    }

    /// The names of the bodies in a set, or what is wrong with it.
    pub fn parts(&self, set: &str, shown: &[Shown], components: Option<&Components>) -> Result<Vec<String>, String> {
        let Some(set) = self.selections.iter().find(|s| s.name == set) else {
            return Err(format!("There is no named selection “{set}” in the design."));
        };
        let shown: HashMap<_, _> = shown.iter().map(|b| (b.name.as_str(), b.feature)).collect();
        let (mut parts, mut problems) = (vec![], vec![]);
        for item in set.items.iter().filter(|i| i.is_part()) {
            if item.kind == "occurrence" {
                if components.and_then(|c| c.bodies(&item.path, &shown, &mut parts)).is_none() {
                    problems.push("A component is no longer in the design.".into());
                }
                continue;
            }
            // Another body may have taken the name of one that was deleted.
            let same = shown.get(item.name.as_str()).is_some_and(|feature| item.made_by.is_none() || item.made_by == *feature);
            if same && !item.gone {
                parts.push(item.name.clone());
            } else {
                problems.push(format!("“{}” is no longer in the design.", item.name));
            }
        }
        if !problems.is_empty() {
            return Err(format!("{} Update the named selection “{}”.", problems.join(" "), set.name));
        }
        if parts.is_empty() {
            return Err(format!("The named selection “{}” has no bodies in it.", set.name));
        }
        Ok(parts)
    }

    /// What the export dialog's hook answers: the sets to choose from.
    pub fn choices(&self) -> Value {
        // A name SolidCraft can't show would make it ignore every choice.
        let usable = |s: &&Set| s.items.iter().any(Item::is_part) && !s.name.is_empty() && !s.name.chars().any(char::is_control);
        let sets = self.selections.iter().filter(usable).take(MAX_CHOICES - 1).map(|s| json!({"const": s.name, "title": s.name}));
        let choices: Vec<Value> = std::iter::once(json!({"const": "", "title": "Pick now"})).chain(sets).collect();
        let hint = if choices.len() == 1 { "To export the same parts again later, select them in the Browser, right-click one and choose Save Named Selection." } else { "" };
        let mut field = json!({"choices": choices});
        if !hint.is_empty() {
            field["hint"] = hint.into();
        }
        json!({"set": field})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_selections_with_parts_are_offered() {
        let sets: Sets = serde_json::from_value(json!({"selections": [
            {"name": "Ply", "items": [{"type": "body", "name": "A"}, {"type": "face", "body": "A", "name": "f1"}]},
            {"name": "Faces", "items": [{"type": "face", "body": "A"}]},
            {"name": "Legs", "items": [{"type": "occurrence", "path": [2]}]},
        ]}))
        .unwrap();
        assert_eq!(
            sets.choices(),
            json!({"set": {"choices": [{"const": "", "title": "Pick now"}, {"const": "Ply", "title": "Ply"}, {"const": "Legs", "title": "Legs"}]}})
        );
        let none: Sets = serde_json::from_value(json!({"selections": []})).unwrap();
        assert_eq!(none.choices()["set"]["choices"], json!([{"const": "", "title": "Pick now"}]));
        assert_eq!(none.choices()["set"]["hint"], "To export the same parts again later, select them in the Browser, right-click one and choose Save Named Selection.");
    }

    #[test]
    fn no_more_choices_than_solidcraft_takes() {
        let many: Vec<Value> = (0..300).map(|i| json!({"name": format!("S{i}"), "items": [{"type": "body", "name": "A"}]})).collect();
        let sets: Sets = serde_json::from_value(json!({"selections": many})).unwrap();
        assert_eq!(sets.choices()["set"]["choices"].as_array().unwrap().len(), 256);
    }
}
