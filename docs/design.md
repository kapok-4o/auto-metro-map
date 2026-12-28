# Design

A person who draws a metro map by hand settles the big shapes first and the
details last. This library works in the same order. Each stage is one function
in `crates/auto-metro-map/src`, takes the result of the stage before, and can be
used on its own.

| Stage | Module | Decides |
|---|---|---|
| Graph | `graph` | which tracks are shared, where lines cross without a station |
| Shape | `shape` | rings, straight trunk lines, a wider centre |
| Route | `route` | the grid position of every station and the course of every track |
| Space | `space` | how long each track is, so that names fit and stations are evenly spaced |
| Order | `order` | which line runs left of which on shared track |
| Labels | `label` | where every name goes |
| Drawing | `svg` | colours, corners, station markers |

`quality` measures the result. It is how two versions of a stage are compared.

## What a good map looks like

### Hard rules

Use the input network and its graph to check the finished map. Each failure
in `Report::hard_errors` adds one to `hard_violations` and costs 1,000 points.
One defect can cause several failures.

1. Each physical station occurs once, with a finite position and the correct set
   of stopping lines. Resolve the map's line indices by line ID. Reordering
   the line table and updating its references preserves the result.
2. Every physical hop occurs once and carries exactly the expected services.
   Repeated trips and shared track use the same physical hop.
3. Tracks are horizontal, vertical or diagonal at 45 degrees. A change in
   heading greater than 90 degrees is a hard error. The cyclic order of
   incident tracks at a station must agree with the network.
4. Tracks do not overlap, touch unrelated corners or hit markers of stations
   they bypass. An express lane can pass beside a platform in its own bundle.
   A geographic crossing explains one through crossing between the two
   courses. Any additional crossing needs a separate justification.
5. A drawn name must match its station's main name or one of its translations.
   Row breaks may consume whitespace. Names must clear tracks, markers and
   other names. A different station closer to the text or an intervening
   track or marker makes the label ambiguous.

A path ends at its terminus. Two paths A–B and B–A have no turn between
them. In a single path A–B–A the reversal at B is an interior turn and
counts once. Do not add another turn at A when the last leg retraces the
first. A ring returning by a different leg does have a corner at its start.
`bends_over_90` describes the same turns as `acute_angles` and carries no
separate sharpness penalty.

### Soft measures

Among drawings with zero hard errors, prefer few bends, especially at
transfers, and short detours. Avoid hooks and unnecessary loops. Aim for
regular octagons or rounded rectangles on long rings. Even out stop
spacing by opening up dense centres and shortening long outer branches.
Preserve geographic bearings. Show every name, favour horizontal text
and keep names on the same side along straight track. Missing names
reduce coverage. A wrong name violates the hard rules. Keep lane order
stable and walking transfers short.

Two diagnostics leave the score unchanged. `short_bends` counts each
corner once if either straight arm measures less than half a grid cell
along the track. Arms end at the next bend or station. A vertex inserted
on a straight segment does not shorten an arm. `near_parallel` sums
the common length of parallel physical segments less than one cell apart
whose strokes do not touch. This includes a line doubling back alongside
itself. Lines sharing one stroke do not multiply the length.

Placement, measurement and rendering use `text::text_width` for each row and `text::LEADING`
for the distance between baselines (1.15 times the text size). The rectangle
extends 0.8 text sizes above the baseline and 0.2 below it. These are
estimates in grid cells. Each station name row in the SVG has a
`textLength` matching that width, rounded to a hundredth of a pixel.
Glyph outlines still depend on the installed font.

### Layout results and previews

`lay_out` returns a `Result<Map, Error>`. An empty service, a repeated
station or line ID or a reference to an unknown stop returns `Error::Empty`,
`Error::DuplicateId` or `Error::UnknownStation` respectively.
If routing fails or every candidate breaks a hard rule, the result is
`Error::NoLayout`. Use `lay_out_detailed` to inspect the best rejected
candidate's report. On success it returns the map, the report and the
indices of input stations and lines in the map. Nearby platforms merged
by the graph share a station index. All network measurements apply that
same mapping to station IDs and service paths.
Use `measure_network` with the matching graph at the default size, or
`measure_with_text_size` with the actual text size. The graph-only
`measure` lacks the original names, station IDs and service paths.

For a preview, give `measure_preview` the expanded network, the original
graph, the drawing, the text size and the IDs of the added services.
An empty ID list applies the full checks. The legacy `measure_network`
preview convention supplies the original graph and appends both stations
and lines to the network. Only lines beyond the original graph's last
line that serve an appended stop qualify under that convention.

The map's `added` flags have no authority. A through crossing between
distinct services involving a preview-only course is reported under
`added_crossings`. Original tracks, including bundles that carry an
original service, still need a real crossing with each other. Self-crossings,
tangencies and overlaps retain their usual checks. Adding a line should
leave the original drawing in place. `grow::add_line_with_report` returns
the preview level and blockages. Level 5 can include conflicts.

### Checking changes

The native and browser tests compare the complete serialized map and
the default SVG for the seven reference cities, including water and
walking links. Repeated and concurrent layouts must produce identical
bytes. Determinism is checked across runs, outside the single-map score.

`report` records spread, text size and language. Only matching settings
enter the regression ranking. A missing setting remains unknown, including
defaults that an older draw executable does not report. `jitter` ranks
failed layouts worse than every measured value. If either middle sample
failed, the median reads `failed`. A completed drawing with hard errors
keeps its measurements. Either kind of failure gives a nonzero exit status.

## Speed

London, 13 lines and 344 stations, takes about a quarter of a second natively
on a laptop and roughly twice that in a browser. Adding a line to a finished map
takes a few milliseconds.

## Data

Networks are plain JSON, see `Network` in `model.rs`. The real networks in
`examples` start from OpenStreetMap. `tools/osm.py` fetches the raw data and
applies the corrections in `tools/fixes`, each of which names its source, so the
result can be rebuilt and checked. `tools/check.py` compares the counts with the
operator's.

## Water

An optional `water` array on a network describes named features. Each entry
has a local `name`, translations in `names`, and one of two geometries.
A `river` has `kind: "river"` and a centre line in `points`. An `area` has
`kind: "area"` and a list of `rings` with even-odd fill. Input points are
[longitude, latitude] in degrees. Map points are in grid cells. Empty water
is omitted from JSON and SVG.

After the last label pass, `water::place` blends nearby station displacements
to make a guide for each reach. Comparing crossings of each graph edge in
metres and on the drawing gives a set of parity differences. Sliding a river
past a station toggles all its incident edges. Propagating those changes
along a spanning tree fixes the relative banks. A difference remaining on
a cycle means an endpoint must move to another face of the track graph.
To choose between the two possible bank assignments, cast rays north for
an east-west reach or west for a north-south reach. This test applies to
stations between the ends in both drawings. Beyond an open end, use the
track constraints. A ring uses point containment at every node instead.

The guide with these corrections is a reference curve. A shortcut with
zero or one octilinear bend can replace a stretch if the closed region
between the curves contains every node an even number of times. A shortest
path through those choices trades length and bends against deviation and
station clearance. A channel leaving and rejoining a nearby river can
follow a parallel offset, narrowing where stops leave little space.
A final check rejects a reach if its banks or edge parities disagree.
The map never moves a station, track or label to accommodate water.

Supply main rivers first. Up to six reaches or rings are drawn. A known
`width_m` below eight metres, short reaches and small slivers are filtered.
River names use the station language and are placed on straight runs clear
of track, stops, signs and station names. The SVG background layer uses
rounded corners and a stroke 2.6 times the line width. The search considers
the first 32 features, at most 12 rings per area and up to 512 input points
per line or ring. Simplify longer surveys before layout.

Run `cargo test --release -p auto-metro-map --lib water::tests::city_report -- --ignored --nocapture`
to check the example water layers, including any local copies in
`tools/cache/water-test`. This compares station banks and service hops,
checks the unchanged foreground and reports seven timings for placement
alone. The SVG renderer chooses the name positions using the final theme.

Run `python3 tools/osm.py --water london vienna chengdu` to update only
the rivers on the existing examples. The centre lines come from named
OpenStreetMap river and canal ways via Overpass. Shared node ids join
the ways. Simplification uses a 45 metre tolerance, retaining bends that
would change a station's bank. Raw responses are cached in `tools/cache`.
Use `--output-dir tools/cache/water-test` to try another selection locally.
Water data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright),
[Open Database License 1.0](https://opendatacommons.org/licenses/odbl/1-0/).

## Reading

The problem is well studied. Good starting points:

- H.-Y. Wu, B. Niedermann, S. Takahashi, M. J. Roberts, M. Nöllenburg: A Survey on
  Transit Map Layout – from Design, Machine, and Human Perspectives (2020)
- H. Bast, P. Brosi, S. Storandt: Metro Maps on Octilinear Grid Graphs (2020)
- M. Nöllenburg, A. Wolff: Drawing and Labeling High-Quality Metro Maps by
  Mixed-Integer Programming (2011)
- J. M. Stott, P. Rodgers, J. C. Martínez-Ovando, S. G. Walker: Automatic Metro Map
  Layout Using Multicriteria Optimization (2011)
- Y.-S. Wang, M.-T. Chi: Focus+Context Metro Maps (2011)
