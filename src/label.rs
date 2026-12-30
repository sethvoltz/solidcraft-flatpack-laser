//! Draws text as single lines. xTool Studio leaves SVG text out, so the label is made of paths.

use crate::path::number;
use std::fmt::Write;

/// Millimetres for each step of the grid the letters are drawn on. Capitals are 6 steps tall.
const STEP: f64 = 0.5;
/// Steps from one letter to the next, and from one line to the next.
const ADVANCE: usize = 6;
const LINE: usize = 11;
/// The highest and lowest any letter reaches, in steps from the bottom of the grid.
const TOP: usize = 9;
/// Lines wrap to the parts' width, but not to less than this many letters.
const LEAST_LETTERS: usize = 24;
/// Longer entries are cut short. The metadata has them whole.
const LONGEST_ENTRY: usize = 60;
const BETWEEN: &str = " · ";

/// Text laid out in lines.
pub struct Label {
    lines: Vec<String>,
}

impl Label {
    /// Each group starts a line, and wraps between entries to fit `width` mm.
    pub fn new(groups: &[Vec<String>], width: f64) -> Self {
        let most = ((width / STEP / ADVANCE as f64) as usize).max(LEAST_LETTERS);
        let mut lines = vec![];
        for group in groups {
            let mut line = String::new();
            for entry in group.iter().map(|e| shorten(e)).filter(|e| !e.is_empty()) {
                if line.is_empty() {
                    line = entry;
                } else if line.chars().count() + BETWEEN.chars().count() + entry.chars().count() <= most {
                    line = line + BETWEEN + &entry;
                } else {
                    lines.push(std::mem::replace(&mut line, entry));
                }
            }
            if !line.is_empty() {
                lines.push(line);
            }
        }
        Label { lines }
    }

    /// Width and height in mm.
    pub fn size(&self) -> (f64, f64) {
        let longest = self.lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        ((longest * ADVANCE).saturating_sub(2) as f64 * STEP, (self.lines.len() * LINE).saturating_sub(LINE - TOP) as f64 * STEP)
    }

    /// Path data with the label's top left corner at `x`, `y`.
    pub fn data(&self, x: f64, y: f64) -> String {
        let mut out = String::new();
        for (row, line) in self.lines.iter().enumerate() {
            for (column, letter) in line.chars().enumerate() {
                for stroke in strokes(letter).split(' ').filter(|s| !s.is_empty()) {
                    for (i, point) in stroke.as_bytes().as_chunks::<2>().0.iter().enumerate() {
                        let [right, up] = point.map(|digit| usize::from(digit - b'0'));
                        let px = x + (column * ADVANCE + right) as f64 * STEP;
                        let py = y + (row * LINE + TOP - up) as f64 * STEP;
                        write!(out, "{}{} {}", if i == 0 { 'M' } else { 'L' }, number(px), number(py)).unwrap();
                    }
                }
            }
        }
        out
    }
}

fn shorten(entry: &str) -> String {
    let words: Vec<_> = entry.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    let text = words.join(" ");
    if text.chars().count() <= LONGEST_ENTRY { text } else { text.chars().take(LONGEST_ENTRY - 3).chain("...".chars()).collect() }
}

/// The strokes of a letter, apart from each other. Each two digits are a point: steps right (0 to
/// 4) and steps up, where 2 is the line the letters stand on, 6 the top of an x and 8 of an X.
fn strokes(letter: char) -> &'static str {
    match plain(letter) {
        ' ' => "",
        'A' => "0206284642 0545",
        'B' => "02083847463505 3544433202",
        'C' => "4738180703123243",
        'D' => "02082846442202",
        'E' => "48080242 0535",
        'F' => "480802 0535",
        'G' => "47381807031232434525",
        'H' => "0208 4248 0545",
        'I' => "1838 2822 1232",
        'J' => "4843321203",
        'K' => "0208 4804 1542",
        'L' => "080242",
        'M' => "0208254842",
        'N' => "02084248",
        'O' => "183847433212030718",
        'P' => "02083847463505",
        'Q' => "183847433212030718 2442",
        'R' => "02083847463505 2542",
        'S' => "473818070615354443321203",
        'T' => "0848 2822",
        'U' => "080312324348",
        'V' => "082248",
        'W' => "0812253248",
        'X' => "0248 0842",
        'Y' => "082548 2522",
        'Z' => "08480242",
        '0' => "183847433212030718 0347",
        '1' => "072822 1232",
        '2' => "07183847460242",
        '3' => "0718384746354443321203 1535",
        '4' => "32380444",
        '5' => "480805354443321203",
        '6' => "38180703123243443505",
        '7' => "084812",
        '8' => "183847463515060718 1504031232434435",
        '9' => "12324347381807061545",
        'a' => "16364542 441403123243",
        'b' => "0802 0516364543321203",
        'c' => "4536160503123243",
        'd' => "4842 4536160503123243",
        'e' => "04444536160503123243",
        'f' => "38281712 0636",
        'g' => "4536160503123243 4641301001",
        'h' => "0802 0516364542",
        'i' => "2622 2728",
        'j' => "36312010 3738",
        'k' => "0802 3603 1432",
        'l' => "282332",
        'm' => "0206 05162522 25364542",
        'n' => "0206 0516364542",
        'o' => "163645433212030516",
        'p' => "0006 0516364543321203",
        'q' => "4046 4536160503123243",
        'r' => "0206 05163645",
        's' => "45361605143443321203",
        't' => "18132232 0636",
        'u' => "0603123243 4642",
        'v' => "062246",
        'w' => "0612243246",
        'x' => "0246 0642",
        'y' => "0622 4610",
        'z' => "06460242",
        '!' => "2824 2322",
        '"' => "1816 3836",
        '#' => "1318 3338 0444 0646",
        '$' => "473818070615354443321203 2921",
        '%' => "0248 0708181707 3233434232",
        '&' => "42161728373604031222 2244",
        '\'' => "2826",
        '(' => "38272332",
        ')' => "18272312",
        '*' => "2327 1436 1634",
        '+' => "2327 0545",
        ',' => "2311",
        '-' => "1535",
        '.' => "2223",
        '/' => "0248",
        ':' => "2223 2526",
        ';' => "2311 2526",
        '<' => "470543",
        '=' => "0646 0444",
        '>' => "074503",
        '?' => "07183847462524 2322",
        '@' => "4332120307183847443436161434",
        '[' => "38181232",
        '\\' => "0842",
        ']' => "18383212",
        '^' => "062846",
        '_' => "0141",
        '`' => "1827",
        '{' => "38272615242332",
        '|' => "2820",
        '}' => "18272635242312",
        '~' => "05163445",
        '·' => "2425",
        '×' => "1436 1634",
        '°' => "1728372617",
        'µ' => "0006 03123243 4642",
        'Ø' => "183847433212030718 0248",
        'ø' => "163645433212030516 0246",
        // A letter with no strokes is a box, so it shows that something is there.
        _ => "0208484202",
    }
}

/// Accents are left off, and typographic marks become the ones on a keyboard.
fn plain(letter: char) -> char {
    match letter {
        'À'..='Å' => 'A',
        'Ç' => 'C',
        'È'..='Ë' => 'E',
        'Ì'..='Ï' => 'I',
        'Ñ' => 'N',
        'Ò'..='Ö' => 'O',
        'Ù'..='Ü' => 'U',
        'Ý' => 'Y',
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        'ý' | 'ÿ' => 'y',
        '‐'..='―' | '−' => '-',
        '‘' | '’' => '\'',
        '“' | '”' | '″' => '"',
        '⌀' => 'Ø',
        'μ' => 'µ',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(groups: &[&[&str]], width: f64) -> Label {
        Label::new(&groups.iter().map(|g| g.iter().map(|e| e.to_string()).collect()).collect::<Vec<_>>(), width)
    }

    #[test]
    fn every_keyboard_letter_has_its_own_strokes_on_the_grid() {
        let letters: Vec<char> = ('!'..='~').collect();
        for (i, a) in letters.iter().enumerate() {
            let drawn = strokes(*a);
            assert_ne!(drawn, strokes('漢'), "{a} is a box");
            assert!(letters[..i].iter().all(|b| strokes(*b) != drawn), "{a} looks like another letter");
            for stroke in drawn.split(' ') {
                assert!(stroke.len() >= 4 && stroke.len() % 2 == 0, "{a}: {stroke}");
                assert!(stroke.as_bytes().chunks(2).all(|p| (b'0'..=b'4').contains(&p[0]) && p[1].is_ascii_digit()), "{a}: {stroke}");
            }
        }
    }

    #[test]
    fn lines_wrap_between_entries_and_groups_start_a_line() {
        // 90 mm holds 30 letters.
        assert_eq!(label(&[&["twelve chars", "", "15 letters long", "x"], &["next"]], 90.0).lines, ["twelve chars · 15 letters long", "x", "next"]);
        assert_eq!(label(&[&["twelve chars", "15 letters long"]], 87.0).lines, ["twelve chars", "15 letters long"]);
        assert_eq!(label(&[&["tiny", "part"]], 5.0).lines, ["tiny · part"]);
        let long = label(&[&[&"é".repeat(61)]], 5.0).lines;
        assert_eq!(long, ["é".repeat(57) + "..."]);
        assert_eq!(label(&[&["two\nlines\t here"]], 90.0).lines, ["two lines here"]);
    }

    #[test]
    fn letters_are_three_millimetres_tall_and_fill_the_stated_size() {
        let two = label(&[&["LL"], &["L"]], 90.0);
        assert_eq!(two.size(), (5.0, 10.0));
        assert_eq!(two.data(10.0, 20.0), "M10 20.5L10 23.5L12 23.5M13 20.5L13 23.5L15 23.5M10 26L10 29L12 29");
        assert_eq!(label(&[], 90.0).size(), (0.0, 0.0));
    }
}
