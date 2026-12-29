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

The report's `label_fill` is the sum of the station name box areas divided
by the SVG viewBox area, as a fraction. A name box has the width of its
longest row and the height reserved by the label placer (1.1 text sizes
plus the baseline gaps between rows). Rotating a box leaves its area
unchanged. The measurement uses the painted names, including any wrapping
needed at walking transfers, and includes the legend and margins in the
page area. Continuations, terminal badges, and river names contribute only
to the page area.

### Paper and station names

`space` can shorten a finished drawing with a smaller stop pitch and
another label pass. This gives long names on horizontal tracks a chance
to use a consistent diagonal angle. The reduction keeps every name,
the physical clearance, and the ring shape.
When a cut shortens the jog into a crossing to less than one cell, the
spacing solver opens that jog again with the ring geometry held in place.

The local pass looks for room along the horizontal, vertical and diagonal
axes. A segment that crosses the direction of motion carries both ends
together. A segment along the direction can give up part of its length.
Track, marker and name projections limit the relative motion of nearby
objects. A tight corridor can hold its width while another corridor moves.
Station intervals below the typical pitch keep their space during the cut.
Ordinary stops on a straight run can then spread evenly between fixed
endpoints. On a requested sheet, the horizontal and vertical reductions
share the space available on both axes.

`Options::target_aspect_ratio` is the requested width divided by height.
The natural drawing provides a reference for geometry and spacing. Paper
layouts try new projected station targets before choosing bearings on the
45-degree lattice. When narrowing the drawing for portrait paper, the
projection gives the interchange district more room and compacts
single-service branches beyond it. The graph keeps its crossings and the
order of its incident tracks. Further candidates use the measured
proportions to refine the projection and the spacing solve. A diagonal
terminal run can turn to follow a tall page edge. A sparse branch can
also pivot at a stop and keep its internal station spacing. A quarter
turn of the whole drawing is tried when the proportions favor it,
with new label placement.

The sheet first tries shortening its long side. For a final correction,
axial track can lengthen while diagonal pieces translate. Each affected
stop interval has a budget based on 1.5 times its
service median. A split at a bend or crossing shares that budget, and a
shared track uses the most restrictive service. Cycles and close parallel
tracks move together, and reflections share the correction on both sides.

The painted bounds include placed labels, continuation signs and the
legend. The legend can move to another side of the page. A small margin
adjustment can absorb the remaining difference from typesetting near
the requested proportions. The
optional `Map::aspect` gives the target, actual SVG ratio and signed
relative error. A rigid layout can fall short. Use the layout's base
`text_size` in the rendering theme when measuring the fitted page.

Paper layouts keep the walking transfers visible in the natural drawing.
`Options::important_links` can protect additional pairs from `Network::links`.
They favor preserving terminal badges and can give a badge a short leader.
`Map::paper_omissions` lists the terminal badges and protected transfers
that could not be placed.

The detailed report includes two paper measurements. The long-hop ratio
is the mean of the longest tenth of distinct adjacent-station courses
divided by the median. The centre area is the fraction of the painted
page inside the convex hull of the stops in the densest geographic
interchange cluster. The same stops define the cluster across layouts.
A portrait candidate is limited to a 20 percent increase in the long-hop
ratio and a 20 percent decrease in centre area relative to the natural
layout. `quality::measure_paper` also measures a natural drawing.

`Options::label_scales` specifies font multipliers for one, two, and more
stopping lines. For example, `[1.0, 1.15, 1.3]` gives three sizes, with
the final tier applying to stops on three or more lines. Multipliers
must be positive, finite and nondecreasing. An empty list gives all
stations the base text size. A configured tier must render between 1 and
256 pixels at the default grid scale. `Map::label_coverage` records placed
and total station name counts when coverage is incomplete.

### Transit drawing

The web editor opens with the transit style. Pass `Options::transit()` or
`--style transit` to request it elsewhere. Missing style fields mean
`classic` in both requests and saved maps. Set `--style classic` or choose
Classic in the editor to get the original drawing for the same input.

Keep the route search independent of the pen. Choose the sheet and the
compact layout first. Typeset the winning geometry a second time, keeping
a place for every name during the search. An interchange has priority,
including both ends of a walking transfer. Try horizontal type first,
on one line or two. For a short name, try sliding the single line before
accepting a break. Split at a word boundary or a familiar suffix where
possible. An unbroken name of four or more Han characters can also split
near the middle. Try all permitted sizes horizontally before tilting a
name. Revisit tilted interchanges once their neighbours have moved.
Ordinary stops keep the original preference for their side and angle.
Explicit user scales take precedence over the standard type sizes.

One unit **u** is the requested text size, normally 0.30 grid cells or
12 pixels at 40 pixels per cell. The lane pitch **p** is 2u/3, limited to
0.16–0.24 cells at the extremes of the text slider. At a tight bend all
lanes narrow together so the inside radius stays positive.

| Feature | Size |
| --- | --- |
| Single line | p |
| Parallel lanes | 0.82p ink and 0.18p clear between lanes |
| Crossing | Paper-coloured backing extends 0.24p past the bundle on each side |
| Through stop | Outer radius 0.64p |
| Terminus | Outer radius 0.90p and a route badge |
| Interchange | Outer radius p, or a capsule spanning the stopping lanes |
| Ordinary name | 1.20u regular |
| Interchange name | 1.44u bold |
| Tight space | Step down through the ordinary size to 0.90u, retaining weight |
| Walking connection | 0.40p dotted line over a 0.82p strip of paper |
| Water | 2.60p under the network |

A single shared symbol means a change in the same station. A dotted walk
joins distinct platforms. A through service splits the white platform
into islands so its coloured lane remains visible. At a crossing the
upper course paints its clearance before its colour. Only stopping lanes
get a marker. Test names against the outside lanes and curved corners,
including the sag between the chords used to bound each arc.

Follow each service along the painted lane. Try a repeat badge about
every 54u, or 74u for names longer than three characters. Slide along a
straight or use its other side. Leave out a repeat if the available
space is occupied. Reserve the terminus badges first, including a
side position for a branch ending in a crowded interchange. These
checks use the rotated rows of the names. A repeat cannot enlarge
the sheet.

Group the title, sorted route key and attribution in one panel. Use the
corner with the greatest clearance, then a free interior rectangle if
all corners are busy. On a fixed sheet, slide the panel at the edge to
use the available margin. The key size is the longer network extent
divided by 137, clamped between u and 1.95u. The title is 2.25 times
that size and the credit is 0.88 times it. Short codes without long
descriptions can share a row.

Use the network's optional `names` dictionary for the title. The main
station names and the first row of a bilingual label use `names.local`.
A selected translation uses the matching language key, such as
`names.zh-Hans`. An absent or blank entry falls back to the network's
`name`. This choice comes after the route search.

In both themes the lane, every route badge and the key use the same
input hex colour. Choose black or white badge text by the luminance of
that colour. Below 3:1 contrast against the paper, draw a fine edge
inside the lane. Mix the original colour towards black on light paper
or white on dark paper in sixteenths, stopping at the first shade that
meets 3:1. Each edge takes 1/16 of the lane width. The middle 7/8 keeps
the original colour and the gap between parallel lanes stays at 0.18p.

With the extended fixtures installed, check both themes by service ID
in the rendered SVG with
`METRO_FIXTURES="$PWD/world" cargo test --locked -p auto-metro-map --lib route_colors_match_171_inputs -- --ignored`.
The test uses the eight original examples and 163 additional networks,
including the New York example with water in place of its dry copy.

Single-language labels remain the default. With `bilingual` enabled, a
Chinese station with an English translation uses the main name over
`names.en`. The English size is 67% of the main size, in regular weight.
The second baseline is 1.15 main em below the first. Give long translations
first choice of a free side. On uncut sheets 1.75 times the station spacing
keeps the same track angles, station order and junctions. Very narrow
gaps can take a vertical pair after horizontal and diagonal placement
fail. Both the layout and the renderer measure each row at its own size.

### Service continuations

Each entry in `Options::cuts` names a `line`, a retained `station`, and
an omitted terminus `toward`, using input IDs. Matching paths keep the
retained station and omit the calls between it and that terminus. A
path can be cut at both ends. Other paths and services can still use
the same tracks and stations. A cut that matches no boundary returns
`Error::InvalidCut`.

The visible network is routed and checked as usual. The arrow and its
destination use a clear space near the retained station, with the arrow
tail visibly closer to that station than to neighboring stops. Name
placement reserves that space. The destination uses the selected language.
An originally unserved station remains subject to validation. A
retained stop can have only a continuation if the network still has
drawable tracks elsewhere.
`lay_out_detailed` measures the visible network and returns `None` in
`station_of` for omitted stations.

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
New names use their configured tiers. The growth report lists existing
stations in `pending_label_tiers` when their font changes at the next
full layout.

### Checking changes

The native and browser tests compare the complete serialized map and
the SVG in both styles for the seven reference cities and New York, including water and
walking links. Repeated and concurrent layouts must produce identical
bytes, as must reordering the station, line, path and walking-link
lists. The sequence of stops within each path is significant.

A position change within the same quantization cell leaves the drawing
unchanged. Across cell boundaries the drawing may change. The survey
noise regressions perturb each coordinate by at most 10⁻⁷ degrees and
limit changes in score, bend count and painted aspect ratio to 5% of the
unperturbed result. The tolerance for bends uses one as the denominator
for a drawing with zero bends.

Run `cargo test --release --locked -p auto-metro-map --test determinism paper_layouts -- --ignored --nocapture`
for the paper matrix. It measures layout and SVG rendering, and checks
the serialized map and SVG after small coordinate changes, input
reordering and concurrent layout. The boundary cases for the extended
city fixtures run in the ignored `rounding_boundary_quality` test with
`METRO_FIXTURES` pointing to their directory.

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
of track, stops, signs and station names. On long reaches the transit
style also checks the gaps between the first nine candidate positions.
The SVG background layer uses
rounded corners and a stroke 2.6 times the line width. It keeps the bends
between approaches to stations while the river stays inside the foreground
margin. Remote ends and reaches that detour outside that margin can be
clipped. The search considers
the first 32 features, at most 12 rings per area and up to 512 input points
per line or ring. Simplify longer surveys before layout.

Run `cargo test --release -p auto-metro-map --lib water::tests::city_report -- --ignored --nocapture`
to check the example water layers, including any local copies in
`tools/cache/water-test`. This compares station banks and service hops,
checks the unchanged foreground and reports seven timings for placement
alone. The SVG renderer chooses the name positions using the final theme.

The Thames in London and the Danube, New Danube and Donaukanal in
Vienna use the existing OpenStreetMap surveys. Guangzhou uses the
[front](https://www.openstreetmap.org/way/51813974) and
[back](https://www.openstreetmap.org/way/51813977) channels of the Pearl
River. New York uses the Hudson, East and Harlem rivers. The East River
includes tidal channels named West Channel and Hell Gate connected by
shared OpenStreetMap nodes. The last two cities use Overpass extracts
retrieved on 29 December 2026. Lakes and coastal water need closed
`area` rings. The renderer never invents a shoreline from an empty input.

Run `python3 tools/osm.py --water london vienna chengdu guangzhou newyork` to update only
the rivers on the existing examples. The centre lines come from named
OpenStreetMap river, canal and tidal channel ways via Overpass. Shared node ids join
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
