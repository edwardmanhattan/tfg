# ADR-0029: A custom ground is an image and four corners

The console's map has always been somebody else's chart: an openfreemap style
over Web Mercator. An exercise is often run on a chart the operator already
has — a printed nautical chart, a planning sketch, a scan — and the operator's
first act with it is to read their own picture. There was no way to put one
under the fixes.

This ADR adds one: a **custom ground**, which is a local image plus the four
corners that place it on the earth. Nothing about it is sent to Minos; §2 says
why, and it is not a shortcut.

## Status

Accepted. Slices 1–5 are built (geometry, storage and import, the map thread's
swap, the GROUND card, and the camera's ground clamp). One capture is owed; see
Verified.

## Context

- Minos stores and moves hulls in **latitude and longitude only**, and computes
  their legs with a rhumb-line formula in metres (`docs/movement-formula.md` in
  the Minos source). There is **no map, chart or projection anywhere in the
  backend**, and no route that takes one — checked against the whole API list
  and `internal/models`.
- The console's camera is Web Mercator, and every screen-space fact derives
  from it in `src/map_geometry.rs`: `project_mercator`, `unproject_mercator`,
  `meters_per_pixel`, `place_frame`. Markers, hit tests, click-to-place and the
  true-scale hull footprint all go through those.
- The map is a MapLibre Native scene on its own thread, rebuilt when the pixel
  size changes (`src/map_render.rs::LiveMap`, `src/shell_threads.rs`). The
  vendored crate can load a style from JSON and can be given a `FileSource` for
  the `asset://` scheme — registered once per process, **before the first
  renderer is built**.
- The console has `image` and one EXIF-aware decoder; it has no file dialog and
  no dialog crate, but GPUI delivers operating-system file drops as a drag
  whose payload is `ExternalPaths`.

## Decision

### The camera stays Mercator; only the picture under it changes

A custom ground is a runtime **style JSON**: a `background` layer in the
console's night under one `raster` layer over an **`image` source** whose
`coordinates` are the four corners as `[lon, lat]`. The camera, the gestures,
the hit tests, the LOD ladder and the control plane's camera are untouched. A
second geometry engine would be a second truth about where a hull is.

The image is served from memory: an `asset://` `FileSource` registered at the
top of the map thread answers whatever the current chart's bytes are. A swap
replaces the **bytes** and then loads the new style, so no style can ask for a
picture that is not there.

### The card shows the chart

A georeference is read OFF the picture, so the GROUND card draws it: the
binary decodes the stored PNG, scales it to a card's width and answers on the
ground feed as RGBA, and the card puts it beside the corner fields. Without it
the operator would be typing coordinates about something the card covers — the
map behind the modal is dimmed, and an uncalibrated chart is not on the map at
all. The two columns fold to one when the window is too narrow for both.

### The desk's own file chooser

Import asks the DESKTOP for the file: `rfd` speaks to the XDG desktop portal
(`xdg-portal`, pure Rust through `ashpd` — no GTK linkage), so the chooser is
the one the operator already knows. It runs on its own thread because a portal
dialog blocks until answered, and the order loop has other commands to carry
while it is open. A machine with no portal answers a sentence and the typed
path stays: the dialog is a way of NAMING a path, never a second import.

### Tracing: the chart is laid on the map

Typed corners are one way to georeference a chart; **fitting it to the map** is
the other, and the honest one when the chart has a graticule and the map has
coastlines. `TRACE ON MAP` draws the picture over the map at 51 % alpha with
its own cyan edge, and the operator drags it onto its water; `shift+wheel` (or
the bar's `−`/`+`) sizes it; `APPLY` writes the four corners the placement
implies and puts the chart on the map.

The placement is a **point and two scales in world pixels at zoom 0**, not in
screen pixels — so the chart stays glued to the ground while the operator zooms
and pans the map under it, which is how one aligns a coastline at one zoom and
checks it at another. Two scales and not one, because the renderer already
stretches a picture onto its quad: a chart with a distorted aspect is a real
chart, and a single scale could not reproduce its corners. The overlay is
painted by a canvas (the seam that paints at arbitrary rectangles here) BELOW
the markers, so the hulls being checked against the chart stay visible.

A chart that is already calibrated traces from its own corners, so the mode is
also how a placed chart is nudged; a turned chart has no point-and-scale
placement at all, and the card asks for corners rather than silently
straightening it. Rotation is not offered — a north-up scan is the case this
serves, and a turned one can be straightened in any editor.

### Four corners, in image order, typed

`top-left`, `top-right`, `bottom-right`, `bottom-left` — the same order the
style takes and the order the form asks for, so a corner is never named one
thing on screen and another on the wire. Each is a latitude and a longitude in
decimal degrees, read off the chart's own graticule.

**Typed, not dragged.** The console's record of absolutely-positioned overlays
(`map_chrome`'s disabled state) says an overlay that paints its children is a
separate fight; a drag-handle editor is a follow-up once that is settled.

### The corners are checked, and the check is arithmetic

A `parallelogram` in Mercator x/y places the picture **exactly** — any
axis-aligned or rotated rectangle is one — because an image source draws its
quad as a textured mesh. A keystoned set (a chart photographed at an angle) is
approximate, and the console says by how much, in metres at the centre, rather
than pretending. Refused outright: a value out of range, a quad that encloses
no ground, a quad whose corners cross, and one that spans the antimeridian.

### The camera is held on the chart

`move_camera` is the one funnel every camera change passes through — a pan, a
wheel, a step, a jump, a remote command — so the ground's floor and bounds are
enforced once: the zoom cannot go below the one that covers the frame, and the
centre cannot leave the chart's bounding box. Opening a chart, and USEing one,
go to the **cover zoom centred on the chart**: a 2-degree chart at the
console's own z11 is three grid lines and no picture.

### A ground is this machine's, and it lives here

`data_dir/maps/grounds/<slug>/` holds `image.png` and `ground.json`;
`settings.json` names the one in force. The panel imports a picture (chosen, dropped or
typed), reads its own orientation, holds it to the caps (24 MB, 16 MP, long edge
4096 — a longer scan is downscaled, not refused), re-encodes PNG, and writes an
**uncalibrated** record: a picture with no corners is a real state, and it is
not drawable.

**The caps are measured, not guessed.** `examples/ground_caps.rs` imports a
chart at the ceiling and drives the renderer with it. At the first ceiling
(40 MB / 40 MP / 8192 px) an 8192 x 4880 chart cost a **160 MB texture upload,
1109 MB peak resident and 578 MB steady**, and 86–95 ms a frame while drawn
(debug build, RTX 2050). The console is one program on a watch officer's
machine and it is not the one that should hold a gigabyte for a picture.

The yardstick is the pipeline it sits beside: a screenful of the standard chart
at the working zoom is about 3000 x 2000 px of raster, so 4096 on the long edge
already carries more detail than the console can put on a screen — a 2° chart
at 4096 px is 54 m/px against the tiles' 76 m/px at z11 — and a 16 MP import
peaks near 150 MB with a 40 MB texture. Anything longer is downscaled rather
than refused, because a panoramic strip of coast is a real chart.

### A turned scan is turned at import, not by the placement

The placement is a point and two scales in world pixels; it has no angle, and
giving it one would mean a rotated quad in the camera's arithmetic and in every
hit test that reads a pixel back to a position. So a chart that arrives turned
is **turned once, at import**: quarter turns (0/90/180/270) applied to the
picture itself, which is an exact pixel permutation — no resampling, no loss,
and the record's width and height swap with it. An arbitrary angle is refused
with the sentence that says to straighten it in any editor: a scan at 3° off is
a scan somebody should re-make, and resampling a chart to fit an angle blurs
the very coastline the operator is checking.

The quarter-turn control is a UI slice not yet built; the decision is recorded
here so that whoever builds it does not add an angle to the placement.

### The wall keeps the standard chart

A command center on another machine has no chart in its store, and publishing
one over the control plane is a separate decision (the projection carries state
and pictures, not cartography). Recorded as a follow-up.

## Consequences

- **An operator can run an exercise on their own chart**, and the hulls, the
  symbols, the true-scale footprints and the click-to-place all land on it.
- **Distances are unchanged**: they are computed in lat/lon, never from pixels.
  The corners change where a fix is DRAWN and what lat/lon a click produces —
  which is exactly why they have to be right.
- **A custom ground needs no tiles, no network and no style URL.** The seeded
  tile cache stays for the standard chart; a chart-only console never touches
  it.
- **A keystoned chart is warned about, never hidden** — and a picture that is
  not the world says so in the band, beside the zoom.
- **One process-wide asset slot.** Two grounds cannot be drawn at once (there is
  one map), and the slot is what makes a swap a byte-copy rather than a
  re-registration MapLibre would ignore.
- **The panel's text fields are typed coordinates**: a half-typed corner is a
  sentence on SAVE, never a zero at the Gulf of Guinea.

## Verified

- `cargo test --lib ground::` — the geometry: an exact rectangle and a turned
  one, a keystoned quad with its error in metres, the four refusals, the
  pixel/latlon round trip, the extent and image resolution, the cover zoom and
  the centre clamp, the style's corner order, the store's round trip, and an
  import that writes an uncalibrated record and skips a file that is not an
  image.
- **The spike** (`cargo run --example ground_spike`), which settles the two bets
  the design rests on: MapLibre draws a picture served from memory, and **its
  warp agrees with `project_mercator` to 0.60 px** — a dot painted at a known
  image pixel lands within two thirds of a pixel of where the console projects
  its latitude and longitude, and all four quadrant colours are exact. It also
  proves the **live swap**: standard chart → custom ground → standard chart, in
  one scene, with the camera kept.
- **Captured** with the harness against a seeded fixture chart
  (`TFG_GROUND=fixtures/grounds/jakarta-bay`): the chart drawn whole at its
  cover zoom with the band reading `JAKARTA BAY`, and the GROUND card with the
  record's corners, its extent (221.2 km × 147.9 km), its resolution
  (216.0 / 192.6 m/px), `EXACT`, and the chart's own picture beside them.
- **Captured**: the GROUND card with the chart preselected, its picture, the
  four corners, `EXACT` and the `SAVE / TRACE ON MAP / USE THIS GROUND` row;
  and the LIGHTBOX, tracing that chart over the standard map at its cover zoom
  with the map's own labels reading through the faded picture.
- **Not captured, and not driven:** the import path through the card's own
  controls (BROWSE or type a path, LOAD, read the row appear) — the picture,
  the record, the preview, the swap and the trace's arithmetic are each
  proven, but nobody has clicked that sequence in one session yet; a swap
  driven through USE; and a trace dragged and sized by hand (the seed opens
  the state, it does not perform the gesture). All three are owed a drive.

Two tests in this tree failed and were untouched by this change:
`map_render::tests::quad_bow_follows_the_compass` (a float tolerance) and
`sim::tests::order_move_applies_then_higher_overrides_loudly` (sim authority
ordering).

**2026-11-25:** both are fixed. The compass test compared bearings across the
0/360 wrap, and the sim test asserted literal ranks instead of
`Authority`'s values. The library and binary suites are green and CI runs
them on every pull request.
