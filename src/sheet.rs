//! Arranges flat parts side by side and writes the SVG.

use crate::geometry::{FlatPart, P2, Shape, contour_area};
use crate::label::Label;
use crate::path::{Curves, Path, number, trace, undrawn};
use crate::record::Record;
use std::fmt::Write;

/// Blank border, in mm, so no line sits on the edge of the page.
const MARGIN: f64 = 1.0;
/// The least space, in mm, between the parts and the label.
const ABOVE_LABEL: f64 = 5.0;

/// One part ready to draw.
pub struct Drawing {
    title: String,
    cuts: Vec<Path>,
    fills: Vec<Path>,
    scores: Vec<Path>,
    low: P2,
    high: P2,
}

impl Drawing {
    /// `outline` engraves along the edges of the recesses instead of filling them.
    pub fn new(part: &FlatPart, curves: &Curves, outline: bool) -> Self {
        let mut cut: Vec<_> = contours(&part.cut).collect();
        // Smallest first, so holes are cut while the part is still held by the sheet.
        cut.sort_by(|a, b| contour_area(a).abs().total_cmp(&contour_area(b).abs()));
        let closed = |c: &Vec<P2>| trace(c, true, curves);
        let cuts: Vec<Path> = cut.iter().map(|c| closed(c)).collect();
        let (mut fills, mut scores) = (vec![], vec![]);
        if outline {
            // Around each recess, then where one floor steps to another inside it. Each line once.
            let mut drawn = cut;
            let mut add = |shapes: &[Shape], drawn: &[&Vec<P2>]| {
                for c in contours(shapes) {
                    scores.extend(undrawn(c, drawn, curves.tolerance).iter().map(|(points, closed)| trace(points, *closed, curves)));
                }
            };
            add(&part.engrave, &drawn);
            drawn.extend(contours(&part.engrave));
            drawn.extend(contours(&part.sloped));
            for floor in &part.floors {
                add(floor, &drawn);
                drawn.extend(contours(floor));
            }
        } else {
            fills = contours(&part.engrave).map(closed).collect();
        }
        let (low, high) = cuts.iter().map(Path::bounds).fold(([f64::MAX; 2], [f64::MIN; 2]), |(l, h), (low, high)| {
            ([l[0].min(low[0]), l[1].min(low[1])], [h[0].max(high[0]), h[1].max(high[1])])
        });
        Drawing { title: format!("{} mm", number((part.thickness * 1e3).round() / 1e3)), cuts, fills, scores, low, high }
    }
    fn size(&self) -> (f64, f64) {
        (self.high[0] - self.low[0], self.high[1] - self.low[1])
    }
}

/// The top left corner of each size, in rows that make a roughly square block, and the block's
/// size. Tall parts go first so that rows waste less.
pub fn arrange(sizes: &[(f64, f64)], gap: f64) -> (Vec<(f64, f64)>, (f64, f64)) {
    let widest = sizes.iter().map(|s| s.0).fold(0.0, f64::max);
    let total: f64 = sizes.iter().map(|(w, h)| (w + gap) * (h + gap)).sum();
    let limit = widest.max(total.sqrt() * 1.15);
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|a, b| sizes[*b].1.total_cmp(&sizes[*a].1));

    let mut places = vec![(0.0, 0.0); sizes.len()];
    let (mut x, mut y, mut row, mut width) = (0.0, 0.0, 0.0f64, 0.0f64);
    for i in order {
        let (w, h) = sizes[i];
        if x > 0.0 && x + w > limit + 1e-9 {
            (x, y, row) = (0.0, y + row + gap, 0.0);
        }
        places[i] = (x, y);
        width = width.max(x + w);
        row = row.max(h);
        x += w + gap;
    }
    (places, (width, y + row))
}

pub fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c => c.to_string(),
        })
        .collect()
}

/// The SVG for parts with their names. The record goes in as metadata, and below the parts if `labelled`.
pub fn svg(items: &[(&str, &Drawing)], gap: f64, record: &Record, labelled: bool) -> String {
    let sizes: Vec<_> = items.iter().map(|(_, d)| d.size()).collect();
    let (places, (mut width, mut height)) = arrange(&sizes, gap);
    let mut below = None;
    if labelled {
        let label = Label::new(&record.label(), width);
        let (wide, tall) = label.size();
        let top = height + gap.max(ABOVE_LABEL);
        (width, height) = (width.max(wide), top + tall);
        below = Some(label.data(MARGIN, MARGIN + top));
    }
    let (w, h) = (number(width + 2.0 * MARGIN), number(height + 2.0 * MARGIN));
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\n"
    );
    out += &record.metadata();
    for ((name, part), (x, y)) in items.iter().zip(places) {
        let to_page = |p: P2| [MARGIN + x + p[0] - part.low[0], MARGIN + y + part.high[1] - p[1]];
        let data = |paths: &[Path]| paths.iter().map(|p| p.data(&to_page)).collect::<String>();
        writeln!(out, "<g>\n<title>{} ({})</title>", escape(name), part.title).unwrap();
        if !part.fills.is_empty() {
            writeln!(out, "<path class=\"engrave\" fill=\"#000000\" fill-rule=\"evenodd\" stroke=\"none\" d=\"{}\"/>", data(&part.fills)).unwrap();
        }
        if !part.scores.is_empty() {
            writeln!(out, "<path class=\"score\" fill=\"none\" stroke=\"#0000ff\" stroke-width=\"0.1\" d=\"{}\"/>", data(&part.scores)).unwrap();
        }
        for cut in &part.cuts {
            writeln!(out, "<path class=\"cut\" fill=\"none\" stroke=\"#ff0000\" stroke-width=\"0.1\" d=\"{}\"/>", cut.data(&to_page)).unwrap();
        }
        out += "</g>\n";
    }
    if let Some(data) = below {
        // The color of LightBurn's tool layer T2, which it never sends to the laser. One path, so
        // that it is one thing to switch off in xTool Studio.
        writeln!(out, "<g>\n<title>Label, not for the laser</title>\n<path class=\"label\" fill=\"none\" stroke=\"#0c96d9\" stroke-width=\"0.1\" d=\"{data}\"/>\n</g>").unwrap();
    }
    out + "</svg>\n"
}

fn contours(shapes: &[Shape]) -> impl Iterator<Item = &Vec<P2>> {
    shapes.iter().flatten().filter(|c| c.len() >= 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fill_a_block_tallest_first() {
        let (places, size) = arrange(&[(10.0, 5.0), (10.0, 20.0), (10.0, 5.0), (10.0, 5.0)], 2.0);
        assert_eq!(places, [(12.0, 0.0), (0.0, 0.0), (0.0, 22.0), (12.0, 22.0)]);
        assert_eq!(size, (22.0, 27.0));
    }

    #[test]
    fn names_are_escaped() {
        assert_eq!(escape("A<B> & \"C\"\u{7}"), "A&lt;B&gt; &amp; &quot;C&quot;");
    }
}
