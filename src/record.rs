//! What an export says about itself: where it came from and when.

use crate::path::number;
use crate::sheet::escape;
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt::Write;

/// Flatpack's version, which build.sh sets.
const VERSION: &str = match option_env!("VERSION") {
    Some(version) => version,
    None => "0.0.0",
};

/// The parts of `document.inspect` used here.
#[derive(Deserialize, Default)]
pub struct Design {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    metadata: HashMap<String, serde_json::Value>,
}
#[derive(Deserialize)]
pub struct Parameters {
    parameters: Vec<Parameter>,
}
#[derive(Deserialize)]
struct Parameter {
    name: String,
    #[serde(default)]
    unit: String,
    display_value: Option<f64>,
    text: Option<String>,
}
impl Parameter {
    /// Its value and unit. One that can't be worked out has a question mark.
    fn value(&self) -> (String, &str) {
        match (&self.text, self.display_value) {
            (Some(text), _) => (text.clone(), ""),
            (None, Some(value)) => (number(value), &self.unit),
            (None, None) => ("?".into(), ""),
        }
    }
}

pub struct Record {
    pub design: Design,
    pub parameters: Parameters,
    /// The named selection exported, or empty.
    pub set: String,
    /// Seconds since 1970, or 0 if the time isn't known.
    pub now: u64,
}

impl Record {
    fn property(&self, key: &str) -> &str {
        self.design.metadata.get(key).and_then(|v| v.as_str()).unwrap_or_default().trim()
    }

    /// The label's entries, in groups that each start a line.
    pub fn label(&self) -> Vec<Vec<String>> {
        let time = date(self.now).map(|[y, m, d, h, min, _]| format!("{y}-{m:02}-{d:02} {h:02}:{min:02} UTC"));
        let mut details = vec![time.unwrap_or_default(), self.property("part_number").into()];
        details.extend(self.parameters.parameters.iter().map(|p| {
            let (value, unit) = p.value();
            format!("{} {value} {unit}", p.name)
        }));
        vec![vec![self.design.name.clone(), self.set.clone()], details]
    }

    /// The SVG's metadata element.
    pub fn metadata(&self) -> String {
        let time = date(self.now).map(|[y, m, d, h, min, s]| format!("{y}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}Z"));
        let mut out = format!("<metadata>\n<export xmlns=\"https://github.com/sethvoltz/solidcraft-flatpack-laser\" flatpack=\"{VERSION}\"");
        let entries = [
            ("date", time.unwrap_or_default()),
            ("design", self.design.name.clone()),
            ("set", self.set.clone()),
            ("part-number", self.property("part_number").into()),
            ("author", self.property("author").into()),
            ("material", self.property("material").into()),
        ];
        for (name, value) in entries.iter().filter(|(_, value)| !value.is_empty()) {
            write!(out, " {name}=\"{}\"", escape(value)).unwrap();
        }
        out += ">\n";
        for parameter in &self.parameters.parameters {
            let (value, unit) = parameter.value();
            write!(out, "<parameter name=\"{}\" value=\"{}\"", escape(&parameter.name), escape(&value)).unwrap();
            if !unit.is_empty() {
                write!(out, " unit=\"{}\"", escape(unit)).unwrap();
            }
            out += "/>\n";
        }
        out + "</export>\n</metadata>\n"
    }
}

/// Year, month, day, hour, minute and second in UTC. Plugins aren't told the time zone.
fn date(now: u64) -> Option<[u64; 6]> {
    if now == 0 {
        return None;
    }
    // Counting from 1 March 0000 puts the leap day last. 146,097 days are 400 years.
    let days = now / 86400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (d, m) = (day - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    Some([era * 400 + year + u64::from(m <= 2), m, d, now / 3600 % 24, now / 60 % 60, now % 60])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right_across_leap_days_and_year_ends() {
        assert_eq!(date(0), None);
        assert_eq!(date(951_782_400), Some([2000, 2, 29, 0, 0, 0]));
        assert_eq!(date(1_798_761_599), Some([2026, 12, 31, 23, 59, 59]));
        assert_eq!(date(1_798_761_600), Some([2027, 1, 1, 0, 0, 0]));
        assert_eq!(date(4_107_542_400), Some([2100, 3, 1, 0, 0, 0]));
    }

    #[test]
    fn what_is_not_known_is_left_out() {
        let record = |metadata, parameters| Record {
            design: serde_json::from_str(metadata).unwrap(),
            parameters: serde_json::from_str(parameters).unwrap(),
            set: String::new(),
            now: 0,
        };
        let empty = record(r#"{"name":"Box","metadata":{"author":7}}"#, r#"{"parameters":[]}"#);
        assert_eq!(empty.label(), [vec!["Box", ""], vec!["", ""]]);
        assert!(empty.metadata().contains(" design=\"Box\">\n</export>"), "{}", empty.metadata());
        let broken = record("{}", r#"{"parameters":[{"name":"wall","unit":"mm","display_value":null}]}"#);
        assert_eq!(broken.label()[1][2], "wall ? ");
        assert!(broken.metadata().contains("<parameter name=\"wall\" value=\"?\"/>"));
    }
}
