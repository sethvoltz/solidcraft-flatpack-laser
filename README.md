# Flatpack

A SolidCraft plugin that lays finished parts flat and exports a real-size SVG for a laser cutter.
It reads the solid, not its sketches, so mirrors, patterns, fillets and chamfers all count.

![A finger-jointed box in SolidCraft, and the sheet Flatpack exports for it](docs/cover.png)

## Install

In SolidCraft 0.68 or later on the desktop, open **Preferences > Plugins > Install from URL…** and enter
`sethvoltz/solidcraft-flatpack-laser`. New versions are offered in the same place.

GitHub signs a record of how each release from 1.0.0 on was built. To check a zip you downloaded:

    gh attestation verify flatpack.zip -R sethvoltz/solidcraft-flatpack-laser

Flatpack isn't related to Flatpak, the Linux app format.

## Use

1. Select the bodies to cut.
2. **File > Export > Export Flatpack Laser SVG (.svg)…**, set the gap and copies, and save.

- **Red lines** are cuts, at zero kerf. **Black fills** are engraving.
- Set **Engraving** to **Outlines** to trace the edges of recesses in **blue** instead of filling them.
  Where a recess meets a cut, that stretch is left out. Text comes out as hollow letters.
- **To engrave**, recess it into the part: sketch text or artwork on a face, then **Emboss** with
  mode deboss, about 0.2 mm deep. The depth only marks it; the laser's settings decide the real one.
- Any recess counts as engraving, including a counterbore, a V-groove or a dish. Chamfers, rounded
  edges and countersinks don't: they are cut square at the part's widest outline. The test is where
  the slope leads. Down and off the part, over an edge or into a hole, is a bevel, so a dish that
  breaks through an edge isn't engraved.
- Parts are placed engraved side up in a simple block. Part names and thicknesses are in the SVG.
- A part lies on its thinnest side, unless that would lose something, such as a hole through its
  edge, and another way up would lose nothing.

### Export the same parts again

Before exporting, select the parts in the Browser, bodies or whole components, then right-click one
and choose **Save Named Selection**. Rename it in the Browser's **Named Selections** folder with F2.
It is kept in the design, and Flatpack lists it under **Parts from**. Make one for each material, such as
"3 mm ply" and "5 mm acrylic", and export each to its own file. Renamed parts are followed. If a part
has been deleted, the export stops and names it. The other settings aren't saved with it.

### Label and metadata

**Add a visible label** writes the design, the named selection, the date in UTC, the part number and
your favorite parameters below the parts, as light blue lines. Set the part number in SolidCraft's
design properties, and mark a parameter as a favorite to include it. An SVG can't say that something
isn't for the laser, so **turn the label off in your laser's software**, or it will be marked beside
the parts:

- **xTool Studio**: click the light blue layer in the color bar at the bottom, which selects only the
  label, and turn off **Output**. Do this before setting up the cuts: until then the settings overview
  lists the label in the same row as the cuts, and settings given to both would cut it too.
- **LightBurn**: its color is that of tool layer T2, which is never sent to the laser. Check that it
  landed there. If not, turn on **Allow Importing to Tool Layers** in the settings.

The same details are always in the SVG's `<metadata>`, along with the author, the material and
Flatpack's version, even without the label. Keep that in mind when you share a file.

## Limits

The export stops, names the part and writes nothing when it would have to guess or leave something
out. These have an option:

- **Recesses on both sides**: choose which side to engrave.
- **Allow what a laser can't make**: raised details, holes in the edges, angled holes, hollows and
  recesses over 3 mm that go most of the way through. It exports what shows from above.

Other limits:

- SolidCraft limits how much of a body a plugin can read: about 160 characters of engraved text, or
  220 holes. Close to that limit, curves other than arcs can be up to 0.1 mm off instead of 0.01 mm.
- The dialog picks bodies, not components. A named selection can hold both.

## Develop

Needs `brew install rustup wasm-tools`. `rust-toolchain.toml` pins the compiler.

    ./build.sh     # makes dist/flatpack.zip
    cargo test     # needs SolidCraft installed; tests the zip, so build first

`src/geometry.rs` flattens a mesh, `src/path.rs` restores arcs, `src/sheet.rs` lays out and writes
the SVG, and `src/export.rs` reads the design. `src/sets.rs` reads named selections, `src/record.rs`
writes the metadata, and `src/label.rs` draws the label. `wit/plugin.wit` is SolidCraft 0.68.0's.

### Releases

Pull requests are rebased onto `main`, and each merge makes at most one release, sized by its largest
change. `fix:`, `perf:` and `revert:` commits are a patch, `feat:` is a minor version, and `!`, as in
`feat!:`, is a major one. Other types release nothing. Only the first line of a commit counts, not a
`BREAKING CHANGE:` footer.

A pull request that releases something also sets the new `version` in `solidcraft-workshop.json`, since
the SolidCraft Workshop needs it on `main` before the release is tagged. The check fails if it's wrong
and says what it should be. Renovate sets it on its own pull requests. The Workshop lists each new
release by itself within about 30 minutes.

A change that could break someone's workflow, such as different line colors or a renamed option,
needs a `!`.

## License

[MIT](LICENSE), except `wit/plugin.wit`, which comes from SolidCraft and is Apache-2.0.
