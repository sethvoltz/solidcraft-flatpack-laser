//! Arranges flat parts side by side and writes the SVG.

use crate::geometry::{FlatPart, Shape, contour_area};
use crate::path::{data, number, score};
use std::fmt::Write;

/// Blank border, in mm, so no line sits on the edge of the page.
const MARGIN: f64 = 1.0;

pub struct Item<'a> {
    pub name: String,
    pub part: &'a FlatPart,
    pub tolerance: f64,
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

fn escape(text: &str) -> String {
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

/// `outline` engraves along the edges of the recesses instead of filling them.
pub fn svg(items: &[Item], gap: f64, outline: bool) -> String {
    let sizes: Vec<_> = items.iter().map(|i| (i.part.width, i.part.height)).collect();
    let (places, (width, height)) = arrange(&sizes, gap);
    let (w, h) = (number(width + 2.0 * MARGIN), number(height + 2.0 * MARGIN));
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\n"
    );
    for (item, (x, y)) in items.iter().zip(places) {
        let part = item.part;
        let to_page = |p: [f64; 2]| [MARGIN + x + p[0], MARGIN + y + part.height - p[1]];
        writeln!(out, "<g>\n<title>{} ({} mm)</title>", escape(&item.name), number((part.thickness * 1e3).round() / 1e3)).unwrap();
        let mut cuts: Vec<_> = contours(&part.cut).collect();
        if outline {
            let d: String = contours(&part.engrave).map(|c| score(c, &cuts, item.tolerance, &to_page)).collect();
            if !d.is_empty() {
                writeln!(out, "<path class=\"score\" fill=\"none\" stroke=\"#0000ff\" stroke-width=\"0.1\" d=\"{d}\"/>").unwrap();
            }
        } else if !part.engrave.is_empty() {
            let d: String = contours(&part.engrave).map(|c| data(c, item.tolerance, &to_page)).collect();
            writeln!(out, "<path class=\"engrave\" fill=\"#000000\" fill-rule=\"evenodd\" stroke=\"none\" d=\"{d}\"/>").unwrap();
        }
        // Smallest first, so holes are cut while the part is still held by the sheet.
        cuts.sort_by(|a, b| contour_area(a).abs().total_cmp(&contour_area(b).abs()));
        for c in cuts {
            let d = data(c, item.tolerance, &to_page);
            writeln!(out, "<path class=\"cut\" fill=\"none\" stroke=\"#ff0000\" stroke-width=\"0.1\" d=\"{d}\"/>").unwrap();
        }
        out += "</g>\n";
    }
    out + "</svg>\n"
}

fn contours(shapes: &[Shape]) -> impl Iterator<Item = &Vec<[f64; 2]>> {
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
