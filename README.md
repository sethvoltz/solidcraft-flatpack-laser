# Laser SVG

A SolidCraft plugin that lays finished parts flat and exports a real-size SVG for a laser cutter.
It reads the solid, not its sketches, so mirrors, patterns, fillets and chamfers all count.

## Use

1. Select the bodies to cut.
2. **File > Export > Export Laser SVG (.svg)…**, set the gap and copies, and save.

- **Red lines** are cuts, at zero kerf. **Black fills** are engraving.
- Set **Engraving** to **Outlines** to trace the edges of recesses in **blue** instead of filling them.
  Where a recess meets a cut, that stretch is left out. Text comes out as hollow letters.
- **To engrave**, recess it into the part: sketch text or artwork on a face, then **Emboss** with
  mode deboss, about 0.2 mm deep. The depth only marks it; the laser's settings decide the real one.
- Any flat recess counts as engraving, including a counterbore. Chamfers and rounded edges don't:
  they are cut square at the part's widest outline.
- Parts are placed engraved side up in a simple block. Part names and thicknesses are in the SVG.

## Limits

- A part with recesses on both sides is refused, unless **Ignore recesses on the back** is on.
- SolidCraft limits how much of a body a plugin can read: about 160 characters of engraved text.
  Close to that limit, curves other than arcs can be up to 0.1 mm off instead of 0.01 mm.
- The dialog picks bodies, not components.

## Develop

Needs `brew install rustup wasm-tools`, `rustup default stable` and
`rustup target add wasm32-unknown-unknown`.

    ./build.sh     # makes dist/laser-svg.zip
    cargo test     # needs SolidCraft installed; tests the zip, so build first

`src/geometry.rs` flattens a mesh, `src/path.rs` restores arcs, `src/sheet.rs` lays out and writes
the SVG, and `src/export.rs` reads the design. `wit/plugin.wit` is SolidCraft 0.68.0's.
