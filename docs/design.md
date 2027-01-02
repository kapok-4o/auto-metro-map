# Design

A person who draws a metro map by hand settles the big shapes first and the
details last. The modules in `crates/auto-metro-map/src` work in that order.
Spacing and label placement can run several times as the engine checks
which drawings leave enough room for every name.

| Stage | Module | Decides |
|---|---|---|
| Graph | `graph` | which tracks are shared, where lines cross without a station |
| Shape | `shape` | rings, straight trunk lines, a wider centre |
| Frame | `skeleton`, `route::skeleton` | which transfer corridors to align with the ring and each other |
| Route | `route` | the grid position of every station and the course of every track |
| Space | `space` | how long each track is, so that names fit and stations are evenly spaced |
| Fold | `space::fold` | which long terminal arms can use spare room at the edge of the sheet |
| Order | `order` | which line runs left of which on shared track |
| Labels | `label` | where every name goes |
| Drawing | `svg` | colours, corners, station markers |

`quality` measures the result. It is how two versions of a stage are compared.

The [design test matrix](test-matrix.md) links each rule to its test,
command and assertions. It marks checks that need extra samples and
gaps in coverage. Run `python3 tools/check_matrix.py` from the repository
root to verify the test references offline.

## What a good map looks like

### Hard rules

Use the input network and its graph to check the finished map. Each failure
in `Report::hard_errors` adds one to `hard_violations` and costs 1,000 points.
One defect can cause several failures.

1. Each physical station occurs once, as a single marker or a declared group
   with finite positions and the correct set of stopping lines. Resolve the map's line indices by line ID. Reordering
   the line table and updating its references preserves the result.
2. Every physical hop occurs once and carries exactly the expected services.
   Repeated trips and shared track use the same physical hop.
3. Tracks are horizontal, vertical or diagonal at 45 degrees. A change in
   heading greater than 90 degrees is a hard error. The cyclic order of
   incident tracks at each marker must agree with the network.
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

### Graph and false crossings

The graph connects consecutive stops with straight chords. Two chords
can cross even though the services could leave a shared station in the
opposite order. From a crossing, follow each arm to the next junction,
terminal, walking transfer, change of service or crossing. Two arms
ending at the same point enclose a possible false crossing. An ordinary
stop can carry several services if all of them continue on both tracks.

Divide the enclosed area by the straight distance between the ends.
For different lines, keep the crossing when this mean separation is
100 metres or more. A line crossing itself has no distance limit.
Even without a common junction, try moving an ordinary endpoint of
either self-crossing hop past the other hop.

Try the side with fewer intermediate stops first, then the other side.
Break ties by canonical station order. Project each moving stop onto the
nearest segment of the other branch. For a single straight segment,
try half the old gap on the far side, then the full gap, then 15% of it.
Keep at least 15 metres of separation. On a multi-segment branch try
15 metres first, then half and all of the gap to avoid overshooting a
bend. Only the graph coordinates change.

Keep the original tracks and their services. Split them again and compare
the track IDs at every crossing. Only the crossing under consideration
and, if present, the crossing at the other end may disappear. Reject a
move that introduces a different crossing or makes the default grid
search fail or use the long topological detour. Recheck the branches
after each success. A real loop through other interchanges can force a
self-crossing if removing it would require another crossing elsewhere.

### Parallel track order

Parallel services keep their relative order between stations. Trace both
lines in the same direction, including through bends and unmarked cuts.
A reversed edge in the data must not make the lines swap sides on paper.
At a junction, the order also depends on the branches each service takes.

At a crossing the graph cuts both routes into edges. Each edge lists
services from left to right when looking from its first node to its last.
Two edges pointing into the same cut therefore need opposite stored
lists. Follow equal service sets through unmarked cuts, recording the
direction of each piece. Continue through a local stop if the painter
must carry a bypassing service straight through. A change of membership
or a station serving the whole bundle ends the run.

For a run that reverses, express both ends' exit preferences in one
direction. Give a single branch crossing more weight than all possible
changes of order under the adjacent station markers combined. For up to
eight lines the subset search minimizes that cost exactly. Larger runs
use the existing insertion and adjacent-swap search. Write the chosen
order back in each edge's own direction.

### Additional diagnostics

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
estimates in grid cells. In the default schematic style, station names
run horizontally or rise 45 degrees to the right (SVG rotation −45°).
Leave the glyphs at their natural width. When space is tight, change the
line break, move the name or retry the sheet at a smaller uniform size.
Classic and Transit set each row's `textLength` to the measured width.
Glyph outlines still depend on the installed font.

Provisional wrapping helps the spacing search fit long names. A finishing read
keeps Chinese word groups together and avoids an isolated last word in an
English name. It tries another break or a nearby legal position at the same
size. Transfers use bold type at the same size as ordinary stops. Horizontal rows are checked
after typesetting. Baselines within 60% of the smaller glyph height read as
one row. The gap between neighbouring ink boxes must be at least the width of
the larger character, measured as an em for CJK or an uppercase M otherwise.
If a compact natural drawing still has a tight row, give the entire draft a
slightly smaller common base size and check every name again.

The report's `label_fill` is the sum of the station name box areas divided
by the SVG viewBox area, as a fraction. A name box has the width of its
longest row and the height reserved by the label placer (1.1 text sizes
plus the baseline gaps between rows). Rotating a box leaves its area
unchanged. The measurement uses the painted names, including any wrapping
needed at walking transfers, and includes the legend and margins in the
page area. Continuations, terminal badges, and river names contribute only
to the page area.

### Registering the centre

On a natural sheet with the full network, the layout engine tries a
frame before it places the remaining junctions. The low-level
`route::lay_out` function still exposes the independent lattice search.
Requested aspect ratios and cut lines keep their own fits. The engine
uses only the input network. Run
`cargo test --locked -p auto-metro-map --lib route::skeleton::tests`
to check that fixed sides guide the corridors and spacing preserves
straight trunk segments.

1. Peel terminal branches to find the circuits. The ring fit below gets
   first choice of positions and bearings. Rank the services by the
   number of distinct interchanges, including walking connections. A
   three-way change counts once per service. Break ties by canonical
   line order. Two services with at least three changes each justify a
   trial. Take up to four services beyond those already pinned.
2. Follow each service between forks, trimming the ends beyond the
   outermost transfers. Try spans of three to ten active junctions,
   longest first. Reject reversals and transverse ranges over 34% of the
   axial length. Allow 1.25 cells of transverse spread, or three with
   walks and a weaker pull. Prefer a fixed junction, then an earlier
   guide within 0.45 cells of the median, then the median itself.
   Leave the coordinate along the line free. Port and crossing repairs
   take precedence until the search settles. Finishing moves protect
   settled guides and give priority to straight approaches at transfers.
3. Fit names before accepting the frame. Remember the actual pinned
   edges and the chains on the selected corridors. Discard a competing
   frame if spacing rotated or bent one of their straight hops. When
   coverage ties, require at least 81% of the other sheet's label area
   fraction, at most three percentage points fewer horizontal labels
   and no extra label flips. Count a bend at a transfer twice. Neither
   the combined cost nor the number of turns at transfers may rise.
   Allow at most half a point of score loss
   and two units of additional ring error. Keep the longest walk within
   its previous length or two cells, whichever is greater. Keep the
   number of walks outside the one-to-two-cell band from rising. One of the
   score, total turns or turns at transfers must improve. Identical
   routes need only one fit. Compare the two completed fits, including
   interval adjustments and a common trial pen. Try
   local guides only after the ordinary guide fails, on networks with
   walking links, four eligible services and over 80 stations.
4. On fully labelled maps over 80 stops, find disjoint runs of different
   services at least 4% of the network's short dimension long, with a
   transfer on at least one run. Hold exact agreements and try up to
   six more within a cell. Constrain just the shared x or y coordinate
   in the spacing solver. Keep bearings and ring constraints. Prefer
   retaining pitches and walk vectors, then retry with displacement
   alone. Reject a move over 0.65 cells, a segment shortened by over
   20%, a new crossing fold, a lost protected walk, extra short bends,
   a hard error, or a loss of over 1% of label area fraction or 0.1
   points. Test each new pair together with all accepted pairs.

For nested circuits, take the mean of the inner loop's targets before
moving any junctions. Fit the inner loop first and use the same centre
and aspect for the enclosing frame. Grid rounding, transfer clearances
and name fitting can still move the two centres apart.

For three circuits with two unmarked crossings between the outer pair,
rank by station count minus intervening crossings. Fit the two independent
perimeters first. Try placing the crossing nodes on the upper diagonal
sides of the enclosing octagon, sliding each between its adjacent stops.
Run the remaining service vertically through both crossings. Split its
perimeter at those two fixed points and divide each arc by its own number
of intervals, including intermediate crossings. Extending the top edge
leaves the two vertical sides straight. Reject duplicate cells or a turn
at a shared crossing. The normal port, contact and clearance checks still
apply. Exactly concentric convex octagons cannot have just two transverse
crossings. The crossing loop therefore has an independent vertical extent.

In spacing, prefer a common centre for the independent perimeters.
On each loop, prefer the midpoint of the two extreme projections on
each diagonal to agree with the projection of the bounding-box centre.
These preferences have the same weight as equal lengths on consecutive
straight hops.

A spurred service can lack a closed guide during initial smoothing.
Recover the circuit after peeling terminal branches. If two neighbouring
junctions have both a direct link and a triangular return via a branch
stop, try the direct link for the perimeter. Keep the branch stop in the
routing graph. A fork requiring four right angles can use a rectangular
corner. For a three-hop return from a station to a crossing, leave the
first intermediate stop free so the returning track can clear the ring.

### Measuring ring outlines

The report follows the complete service cycles used by `ring_error`.
Read each track in travel order, including bends between stations and
excluding any approach to the cycle. Use the centre of the axis-aligned
bounding box for both reflections. Slice the filled outline at vertex
heights and integrate the intersection of each interval with the
reflected intervals, including partial strips where two edges cross.
Repeat with the axes exchanged. The lower intersection over union is the
ring's symmetry. This measures the centreline polygon before the renderer
offsets shared lanes and rounds corners.

`ring_symmetry` takes the minimum across cycles (one with no cycles).
`ring_centres` takes the maximum Euclidean centre distance divided by
the narrower width across all pairs (zero without a pair). Small return
loops can set either extreme. For individual comparisons, `ring_shapes`
records the line index, stop count, symmetry, centre and width of each
cycle. Detailed layouts use canonical line order. These observations do
not affect scoring.

### Shape, grid and short turns

On an isolated ring, `shape` takes the harmonic mean of the interval count
on a side and the mean count over all eight sides. It then closes the
octagon and compares corner placements around the original centre. A ring
with outside connections still reserves space by stop count. On a short
network with ordinary stops, the engine keeps geographic proportions when
every node lies within two hops of a terminus. Rings, walking connections
and independent through lines crossing at a junction need the usual centre
adjustment.

The grid also pins the corners of a short standalone circuit. With eight
to fifteen stops, independent rounding can otherwise turn an octagon into
a rectangle. For a single circuit in a network eligible for local
refinement, fewer than two stops per side calls for a square frame.
Round the corner cut to grid cells first, then match each straight side
to the physical length of the diagonal. Multiple circuits retain their
joint layout constraints, and forced corners keep their clearance.

On a large network the lattice revisits the frame before attaching the
other lines. An elongated outline (aspect over 1.55) with junctions at
most a quarter of the waypoints has room for a regular octagon. A circuit
with junctions at half or more of its stops can use the same frame when
no stationless crossing divides a hop. With no enclosing frame and fewer
than two forced corners, these fits round the corner cut first. The phase
search penalizes corners at interchanges, using the larger of extra
services and extra approaches. Port constraints still take priority.
An express chord needs its ends on different sides. A separate line
with a single intermediate stop between fixed sites keeps that stop
free to move inside the ring.

A return with four to seven stops can put the missing corners inside
intervals. Each lattice edge can make one turn, so reject placements
that would cut across two corners. With four stops, all
the available bends are needed. Use alternating corners when there are no
walking links and either a return spur or at most one interchange.
Keep the symmetric grid if equalizing the intervals would spoil the
opposite sides. A full circuit takes priority over short returns when
both are present. Three stops alone cannot supply all eight turns.

For a large fitted octagon with at least eight interchanges, check that
opposite sides match and that the longest side is at most √2 times the
shortest. In that case the spacing solve scales the whole perimeter,
including the intervals between corners. The final name fit can let
through crossings slide between these fixed stops. For other convex frames the
corners still share a scale and the intermediate stops can slide.

The lattice search contracts ordinary chains. A dominant end hop on an
independent line can hide a turn of more than 45 degrees. On chains longer
than eight hops the search can retain that turn as a junction. On shorter
chains it checks the individual bearings after expansion and can pivot a
free end if the new track clears the rest of the drawing.

`Graph::local_refinements` limits retries that scan pairs of stations or
repeatedly check names against the drawing to at most 80 input stations.
The limit covers the sparse retry, paired moves, through-service turns,
transfer alignment, station folds and local interval corrections.
Larger layouts retain the ordinary grid refinement, crossing repair,
page compression and name-based pitch adjustment. Shape planning and
free-end bearing checks apply on both sides of the limit.

### Folding the suburbs

First register the transfer frame and set the lengths of its intervals.
On a natural sheet,
walk inward from each single-service terminus to the first junction or
transfer. Crossings and walking transfers pin the approach. Leave
platform groups, explicit type tiers and continuations alone. A crossing
can anchor a tail, but its bearing starts at the nearest physical stop.

Try one pitch for the entire movable row. Start at half the median
straight interval outside the tails, allowing for marker clearance.
Neighbouring straight parallel rows share the wider minimum. Translate
the names with their markers, then try both sides and progressively
wider pitches if necessary. Check the track strokes, label boxes, row
gaps and ownership. Keep the original drawing if the complete sheet
loses too much score or does not gain name area relative to the page.

The frame encloses all multi-service stations. Allow one interval
outside it and half an interval of slack before trying a fold, with
at most two extra bends per arm. Below 200 stops, keep the total
bend count and leave explicit paper layouts alone. Through 16 stops
also preserve the worst spacing ratio. Keep the better of the compressed
and folded pages, including the legend and walking links. On a natural
sheet, retry larger uniform type on the selected tracks. To
compare two drawings, use the painted transfer bounding box divided by SVG
page area and 1000 times the median station font size divided by the
square root of that area.

Outer arms compete for room by rotating a suffix or redrawing it with one
or two octilinear corners. Its terminus must lie within 60 degrees of its
geographic bearing from the departure station. The folded portion keeps
its east or west bias when geographic horizontal displacement exceeds
21% of its length. The search checks the full arm as well as the folded
portion. It tries an upright row, staggered names above and below the
rail, wider intervals and, when necessary, a consistently slanted row.
The full white strip beside unrelated tracks and names includes room for
the track stroke itself.

Each trial verifies service order, names and clearances. The retained
page must improve the space available to station names. After choosing
an arm, spend the space on type while holding the track positions. The
report includes the number of folded termini, worst bearing deviation,
and pairs of neighbouring names with less than one character of clearance.
Run `python3 tools/check_markers.py *.svg` on default schematic drawings to
count outer radii and symbol styles in the station layer. Every represented
category must have exactly one size and outline. A network with no ordinary
stops has only large circles. In the quality report `between_station_swaps`
counts pairs of services that change places between two stops, and
`station_swaps` counts pairs that change places at a station they both
continue through. The score charges each pair once through
`parallel_crossings`.

Compare the reports from these commands to see how folding changes
the number of folded termini and the area available for labels.

```sh
cargo run --release --locked --example draw -- examples/london.json folded.svg
cargo run --release --locked --example draw -- examples/london.json unfolded.svg --no-fold-tails
```

On a wide sheet the interval solver keeps each signed segment direction
and gives adjacent symbols and names room on their separating axes.
A trial is discarded if it stretches a walking link past both its former
length and two cells. The final type search targets 14 pixels at a page
width of 2600 pixels, allowing some margin for changes in the page bounds.
Trials reuse valid baselines and reconsider conflicting names at the same
size. If a trial fails, the entire sheet keeps the last feasible size.
Some sheets fall short of the target. The `px` measurement from
[`name_stats`](#requested-paper-proportions) reports the resulting size.

Folding is on by default. `draw --no-fold-tails` keeps unfolded geometry.
The search compares envelopes at 4:3, or at `--fold-aspect` when supplied.
An explicit `--aspect` supplies the sheet shape and takes priority.

### Drawing the sheet

Schematic maps use the painted route width as the unit. A small outlined
circle marks an ordinary stop. A large circle marks an interchange, a
terminus, a branch or a walking connection. Where several services stop
side by side, centre one large circle on the stopping lanes. Its size stays
fixed even on a wide bundle. A solid path joins walking transfers beneath
the circles.

In Classic, services use one pen size, including rings. Parallel colour strokes keep
that pen size and touch along the straight runs. Ordinary stops use a
circle. Interchanges have a paper-filled circle with a dark outline. A
round-ended bar of the same thickness spans contiguous parallel services,
perpendicular to their heading. It can lie on any of the four line axes.

The [default schematic style](#schematic-drawing) leaves a gap between
parallel strokes and draws ordinary stops as dots. The heading uses the
supplied local city name, then the
English name and data date where provided. Route legends align badges,
service names and the endpoints of their supplied paths in columns. The
type scales with the sheet. Reserve room for the legend before adding the
same outer margin on all four edges of the painted bounds.

For eligible sparse networks without a pinned ring, the natural layout can try
placing busy junctions first or letting two terminating services approach
independently. It keeps the retry only if bends, mean interchange bearing
error and the range of pitches all hold or improve, with at least one
improvement. Each detailed refinement can move up to twelve pairs of
neighbouring sites within one cell. This lets two arms of a fork move
together while preserving the cyclic order of the tracks.

After paired moves on an unpinned grid, revisit up to twelve interchanges
or walking transfers per refinement, starting with the most through turns.
Try shifts of up to two cells at the junction or one at an adjacent site.
A free terminal arm of up to three hops can travel with its junction.
Recheck neighbouring transfers after a successful move. Keep the rotation
and walking checks and reject a sharper turn on any other continuation.
Prefer removing a bend entirely. A turn can also move into an unshared
hop of the same service when both approaches are single hops. A move
must still pay for changes in heading, spacing and nearby parallel track.

At an interchange with just one through pair, refinement favours opposite
ports for that pair if either approach has intermediate stops leading to
a free terminus. A turn at that interchange costs one extra bend in the
ranking. The limit on the actual number of bends stays unchanged.

Before expanding a natural layout without ring constraints, follow
mutually unique continuations along each open run. Keep the best prefix
for each position and arrival direction, trying both orders of the axial
and diagonal legs. Prefer fewer bends, then fewer turns at interchanges,
then fewer right angles. A free end can pivot to remove a bend left just
outside a straightened stop. Between multiple constrained stations only
the order of the legs can change. Reject track conflicts and new
obstructions to walking links.

Two services with adjacent pairs of ports cannot both go straight.
With four free arms, split a right angle into two 45-degree turns only
when both geographic turns round to 45 degrees.

After expanding a natural layout without continuations, the engine
can also reconsider individual hops on networks of at most 16 nodes.
This bounds the number of full direction projections and label retries.
Skip stationless crossings, split hubs and pinned circuits. When a hop
misses its geographic direction by more than half an octant, try rounding
each hop separately, allowing one neighbouring ray to resolve a port
conflict. Project a spanning forest onto all the direction constraints
at once, then reject collapsed edges, changes of cyclic order and
collisions. Both the squared bearing error and the worst hop must improve.
An isolated line can recover a lost corner at the cost of two bends.
On a shared approach keep existing internal bends that determine lane
order. Recheck the fitted candidate for hard faults and name coverage.

If this retry did not replace the drawing, a bent service at a transfer
can try moving two incident rays together on a network with straight
edges. Rank by total transfer turn in octants, then the largest sum for
one line and finally the number of bends. This lets the approach and
departure of a shared trunk split a pair of turns between services.
Do not introduce a right angle on another through service.

Two diagonal runs one row apart have only 1/√2 cells of clearance.
A straight chain with free ends and no walks can shift by one grid step
as a unit. Among the moves that keep other tracks and walks clear, take
the closest to the projected endpoints. Update the spatial index with
both endpoints of each moved chain.

The crossing repair has priority over station bends. Where a turn inside
an interval sits too near a turn at a stop, the solver tries moving the
corner onto the stop or opening the intervening arm to a full pitch.
Merging a corner must keep every existing straight continuation straight.
The solver can also reserve half a cell for a short arm near a junction. Changes
stay local and preserve walking connections and ring corners.

After balancing intervals on a small natural map, check the turns again
before fitting names. A short return may span an entire edge between
stops or crossings. If a service resumes its original heading, the edge
can rotate one octant at both ends while keeping its length. Both exits
must be free. An interior corner can instead merge into a stop or crossing.
Try these moves within one median hop or the three-cell return limit,
then try opening the shortest remaining pairs to a full hop. Recheck
the median after opening. At most six proposals get two spacing trials
each, and the first acceptable one wins.

The projection lets straight approaches move together while fixing fitted
ring corners. An adjacent walk can change length along its original
direction within the walking limits. Recheck clearance, names, score,
ring error, short arms, returns and turns at transfers. Removing two
bends may exceed the usual per-line spacing tolerance only if the overall
spacing ratio improves and the new per-line median stays within the
previous overall ratio.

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

Eligible natural drawings with complete names and no continuations get local
spacing corrections, even below the 24-stop threshold for page compression.
A straight tail can slide toward its fixed root. On independent services
a long gap can close before the network-wide spacing solve, leaving other
lines in place. That solve shares excess length between adjacent intervals
of a service when the 90th percentile is at least twice the 10th or a
service's longest interval is at least twice its shortest. Each interval
has one budget across crossings and bends. When the latter condition
holds and the first solution fails validation, the solver tries sharing
straight runs evenly between their fixed ends before rechecking the map.
This avoids rejecting a useful change because an ordinary stop moved
slightly off its equal division of a diagonal. The checks protect
walks, ring proportions, short arms and score. A walk can translate with
its row, so a better fit on a linked network may use a larger page.

After page compression on these drawings, ordinary stops share the distance
between fixed endpoints. A crossing with a unique straight continuation
does not consume a stop. At a junction the solver can move neighbouring
intervals together. On connected networks a remaining gap at least twice
its longer neighbour can give up space along the four grid axes. On shared
track every service must allow the reduction.

Label placement traces straight runs through transfers at every network
size. It splits these runs into rows for angle and collision checks, so
a transfer can choose its own angle. Natural drawings with local spacing
corrections always plan sides across rows. On larger drawings, each label
pass counts the names already placed. If more than half have a half-width
plus marker radius and clearance greater than one grid cell, the pass
keeps the original rows. This leaves room for line extensions on maps
dominated by wide names. Placement for a requested paper aspect also
keeps the original rows to protect the fitted page.

When planning across rows, only compact placement can exchange two
names or move them closer to their stops, once tracks are fixed. Both
regular and compact placement then plan sides along the complete runs.
Longer runs fix their shared stations first. The replacement must clear
the other names and keep ordinary sections at least as consistent as before.

After the natural sheet has its final font size, first retry surviving
slants with the existing row breaks and glyph advances. At interchanges
anchor the inner end of the text in each quadrant and vary the two gaps
independently. Along a row, limit the horizontal slide by the adjacent
markers. A blocked name can displace one neighbour to the opposite side
if both names fit together. Check ownership and spacing both on the map
and after the schematic painter adjusts the markers.

If a level name still spans both adjacent markers, borrow space from
the next intervals on a horizontal run. Slide only straight through stops
and their labels. Keep the run ends, junctions, walks, bends and service
cycles fixed. Recheck the whole drawing and retain a spacing change only
when more names are horizontal, the score holds and the ring error is
unchanged. All retries share a width limit of 103% of the original
schematic sheet. Transit follows the same station positions.

Next try a single line close to the marker, starting with the widest
names. Try two lines at word boundaries, keeping a dash with the first
line and ranking breaks by the difference in measured row widths. For
names without spaces, use facility and street terms, numbers and
punctuation as boundaries. Reuse space saved by joining existing pairs
of rows. The two rows have separate collision boxes. Both must clear
nearby strokes before checking the full drawing. If one or two neighbours
block the only opening, replace their positions together or keep all the
old ones. Only then consider more distant positions for eligible names.

For a remaining slant, try shifting a through stop along its track,
borrowing space across several intervals, or translating a straight run
perpendicular to itself. Each elbow slides along the adjoining arm.
Incompatible arms, pinned stops, rings and walking links constrain the
move. Keep a change only if the target name fits horizontally and the
other names can still be placed. Check the bend count, short arms, ring
error, protected walks, score, common width limit and Transit layout
before accepting new geometry.

An added-line preview works on the supplied map. It does not rerun
these passes. When the first bounded detour search at level one fails
on a section with intermediate stops, search from the other end as
well. Reverse any returned paths to preserve the requested stop order.

The pitch pass on a natural drawing uses the placed name boxes to set
the minimum stop interval. Horizontal names on one side need their half
widths plus an em. A vertical stretch reserves the two half heights plus
half a row, and a diagonal stretch projects the separation onto the page
axes. A station can take less room when its name faces the opposite side
of the track and the boxes already clear one another across the track.

The pass minimizes the occupied span in each direction with longest-path
constraints. In a diagonal pass, one displacement changes both page
coordinates. Circuits and interchanges retain their relative positions.
The central district uses four fifths of the median straight interval
outside it as a floor. A shorter inherited interval keeps at least its
original share of the outside spacing. If two needs conflict, the pass
can retain an inherited tight gap. The full checks for
names, track clearance and the painted page decide whether to keep the
result. A failed name can request a wider interval beside its own stop
on the next pass. The pitch pass can trade up to 0.18 points for a smaller
page. On small networks with a remaining short return, the pass must
preserve the score achieved by the local turn repair.

### Clearance after spacing

On a small network the solver can open narrow gaps after crossing and
station repairs have had their turn. On a large network it waits until
after the page projection and pitch decisions. Natural drawings with
all names present and no continuation requests get a final check, since
evenly spacing stops or fitting names can close a gap again. Large
drawings only retry when the report still shows a parallel overlap.

Sweep physical track segments in horizontal order. Distinct services
need a common interval along the track before the one-cell separation
rule applies. With no parallel gaps, the solver can also move a stop
away from a 45-degree approach before a crossing. It requires at least
one cell of overlap along the bisector. Open the closest gap to 1.001
cells, keep the bearings and recheck for newly adjacent segments.
The projection fixes fitted rings and limits each walk to the greater
of its previous length and 2.5 cells. It first protects a full cell
of each existing arm where available. A failed final solve on a small
network can retry with the crossing minimum of a quarter cell.

Rebuild labels and check the drawing again. Reject new short bends,
returns, crossing folds, worse ring error or impaired walks. Large
networks must keep their score. If the parallel length did not improve,
protect a spacing ratio below two and allow at most the usual 0.18
point loss for an oblique approach.

On a straight natural layout of at most 16 nodes, check station spacing
again after the final track clearance pass. Uniformly long intervals can
have a perfect spacing ratio and still leave a mostly empty page. Try
one common pitch of at most a cell, then try smaller uniform scales of
both the balanced and original drawing. Beside a walking transfer, a
free terminal can match the adjacent interval without displacing the
transfer. Count an interval across crossings as a whole. At a junction
with a pinned interval at least twice as long as its terminal neighbour,
try the geometric mean for the shorter interval. Keep that change only
when the score or worst per-line ratio improves. Use fresh label
placement and check the resulting page for overlap, coverage, walking
clearance, score, close parallel track and spacing before replacing it.

### Requested paper proportions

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

At the final type size the natural drawing reuses the straight runs
from label placement. A bend or interchange (including a walking
transfer) ends a section. At least four consecutive ordinary stops
qualify. A bend station belongs to only one placement group. Resolve
unbalanced two-line names before choosing the group. A new break needs
a shorter line at least half as wide as the longer one and must leave
more than a single one-to-three-letter word (excluding CJK text) on the second line.

For a horizontal run, try both phases of alternating, level names.
Reserve room for the next name on each baseline. When the intervals
are too tight, project the minimum distances from each end, allowing
for ink, marker ownership and a letter of clearance. A free terminus
can use spare paper. Moving an interior marker also moves the two
adjoining track ends. Recheck the other names against the new markers.
Vertical and diagonal runs first try level names on a common side.

A candidate covers the complete section. Compare summed placement and
distance costs before installing either phase. Alternatives include
uniform two-line settings and parallel rising names on a common side.
Where those would add too many slants or fail clearance, try a level
section with balanced breaks at available word boundaries, or retain
safe level positions and require a level alternative for every remaining
slant together. Keep the previous drawing if no candidate passes. The
final checks cover geometry, name spacing, score and schematic width.
This pass runs outside the incremental line preview.

Separate neighbouring signs after the row choices. If parallel ink rows
of different stops overlap along the baseline, leave at least half the
larger type size between them in the perpendicular direction. This also
covers parallel tilted names. Internal leading is unchanged. Check both
the map and the positions after platform adjustment. On diagonal tracks,
try contiguous groups, then share any shortfall between neighbours or
slide a single sign. Preserve the text, angle and scale. If a two-line
slant would strand a short word at a walking transfer, the last stop and
a linked through stop can borrow room along their existing tracks.
Recheck the map and walking connections before accepting that change.
Some gaps remain when the candidate placements fail other constraints.
The schematic audit's `stacked` field lists each affected station pair
once, separately from the track-width clearance in `tight`.

On both searched and imported routes, make one last choice of side on
the fixed sheet. Include two-stop runs and terminus stations. Stop at
a bend, fork, walking link or interchange. Carry a preference through
a transfer on the same straight service. Compare both sides against
the nearest rails along the run normal, favouring the outside of paired
tails. Set the centre of level ink at marker height on vertical and
diagonal runs, allowing for the near corner on a diagonal. Try both
phases of a horizontal alternation if a common side fails. Allow slides
and balanced breaks, then fall back to individual safe positions. Keep
the type size and recheck marker ownership, track and row clearances,
protected walks and the final schematic width (at most 3% wider).

Run `cargo run --locked --release --example name_stats -- examples/*.json`
to print one JSON record per natural sheet. Layout seconds exclude the audit.
The audit uses the final platform centres and oriented ink rectangles of
individual rows (0.8 em above the baseline and 0.2 below). Distances use
the painted service width, lane pitch divided by 1.25. The nearest row
gives each name's distance. The widest separating gap on the two pairs
of row axes gives a conservative clearance. `far` lists names beyond
2.5 widths, and `tight` lists row pairs below half a width. The report
includes the count rising to the right, all falling names, wrapped count,
names of three or more rows, and text over walking strokes. The field
`px` scales the smallest station em by 2600 divided by the SVG width.
`ratio` compares the largest station em to the smallest. The arrays
`bad_angle`, `down`, `three` and `walk` give exceptions for inspection.
`unclear` lists each name with its nearest competing station ID and the
distances to its owner and competitor in service widths. A tie counts as
unclear. The geometry report separately checks intervening tracks and
positions on the unpainted map.

For each distant name, `reach` gives its station ID, rows, angle,
distance and vector to the nearest point on the ink. It also records
the nearest competing marker and, in the reverse direction, the nearest
other name to this station. Intersect the shortest segment with other
printed rows and marker outlines. Report line indices and walking ink
outside the station, including the conservative arc envelopes and the
station's own lanes. A closer competing marker or intervening word is
an attribution risk. A nearer word off to one side is a separate warning.

After the last track move, retry distant names in that order of urgency,
longest gaps first. Reserve a clear segment to the chosen row while
moving up to two neighbours together. Only commit a joint placement once
both the editable and printed boxes fit. Where a near setting fails,
try shortening the gap or moving the obstructing name. On smaller sheets
also retry single rows after the exchanges. Recheck the geometry, row gaps
and sheet width before accepting. Keep the original type sizes. Uniform
signs retain their shared setting. For a blocked sight line through a
diagonal run, try parallel rising names as a group. Stop at the first
neighbour that fits horizontally. Restrict longer groups to short CJK
names on the same diagonal. Abandon the group if any row fails to fit.

On the natural sheet, try a horizontal baseline or a 45 degree rise to
the right. Use the same type size and full advances for every station.
Try word breaks of at most two rows, slide the baseline along an edge,
and allow a neighbour to change sides. For a narrow wedge, sample the
near corner of each candidate more finely. Each candidate must keep the
owner closer than any other station, before and after platform adjustment.
Allow 0.03 service widths for rounding. Use the rendering scale when
locating contacts on arcs. Recheck spacing, spelling and hard faults after
placement. A safe single row keeps its advantage over a closer two-row
setting. Retry the entire sheet at a common size if necessary.

Before increasing the type on a large sheet, test each name without
its neighbours. If even that leaves no space, redistribute the lengths
of nearby track segments while keeping their bearings. Pin every point
of each service ring and check the ring error again after the move.
Give the blocked names first choice of the new space. Reject a trial
with a hard fault, crowded rows or a loss of more than one score point.

On classic maps a transfer can meet several labels at once. When a
short detour cannot pass, use the same search through visible corners
as the schematic painter. Reserve each line of a wrapped name separately,
including its ascender and descender clearance.

Check `bad_angle` and `down` in the `name_stats` output. The
[SVG checks](style-audit.md) also verify the painted rotations and
the absence of forced lengths on schematic station names.

An extension reserves each existing row separately and keeps a clear
sight line to the closest row. This leaves the empty corner next to a
shorter row available for an approach.

A schematic walk connects two circle centres with an open, unfilled
path. Keep both endpoints fixed if an obstruction calls for a detour.

The first entry in `Options::label_scales` gives the station size
multiplier for the entire map. Older tier lists still deserialize. All
entries must be positive, finite, nondecreasing and render between 1 and
256 pixels at the default grid scale. An empty list enables automatic
enlargement. `Map::label_coverage` records placed
and total station name counts when coverage is incomplete.

### Station name attribution

For the natural schematic, `name_stats` reports `ambiguous_count` and an
`ambiguous` array. Each entry identifies the name, its station, the nearest
competing station (`other`), and the distances `a` and `b` from those centres
to the nearest ink row in service widths. A ratio `a/b` above 0.62 is
ambiguous. For horizontal text, project the middle of the full ink block
onto the line joining the two dots. If it passes the halfway point for
any competitor, `along` identifies the closest one to the middle. Count
each name once. Ignore directly linked walking transfers and markers of
the same station. The stricter distance tie check remains in `unclear`.

On searched and imported natural sheets the final pass tries level
positions, outward slides and balanced two-line breaks before a rising
baseline. Use the existing spelling boundaries for a line break. Only
allow a midpoint split of an otherwise unbreakable Chinese name when
the distance ratio exceeds 0.85. Leave a level name alone if final
platform alignment clears a midpoint warning and the original distance
ratio passes. A single blocking label may move if both names finish clear.
Preserve ordinary straight sections unless the ratio exceeds 0.85.
Termini and transfers have priority. Keep the font scale, recheck spacing
and geometry, and reject changes that reduce score or cost more than one
percent of type size at a fixed page width.

An incremental line preview keeps every existing name fixed. When
searching for a detour with intermediate stops, favour track positions
that leave room for a new marker without obscuring a fixed name.

Use `name_stats --rows --language zh-Hans --route route.json network.json`
to inspect the same imported geometry as `draw --route`.

### Enlarging names on the natural sheet

Finish pitch adjustment and the final track separation pass before
measuring the room for larger names. A classic map with all names in
station order can spend spare space on type. The original drawing remains a candidate.
Requested paper shapes, explicit type tiers, platform groups, continuation
arrows and drawings with fewer than three names bypass this pass.

Project the name rectangles, marker disks and lane bundles onto both
page axes and both diagonals. Count how often each stop runs out of
clearance at 1.2, 1.4 and 1.6 times the normal pen. A separate placement
at 1.36 checks each obstructed stop in isolation and stops as soon as
an ordinary position fits. Skip this check when keeping the intervals.
From 20 stations up, solve for new intervals using the same direction
and ring constraints as the spacing pass. Open the repeated bottlenecks,
borrow length from long intervals and translate the unobstructed tails.
The trial can limit the solver's final global dilation because all
clearances will be checked again.

Keep the placements chosen along straight runs, including the sections
across a transfer. Store each baseline relative to its marker in units
of the trial pen. Check the translated box against the nearby markers
and strokes in the placement index, the page edge and previously kept
names. Transfers and names with repeated conflicts go first. The usual
trials reopen positions on conflict. At a change of side, reconsider the
pair and its immediate neighbours before aligning the whole run. Below
20 stops and from 51 through 200, only reopen runs affected by a move.
Keep longer runs first so their shared stops can anchor shorter ones.
A successful trial supplies the offsets and line breaks for the next
size. A rejected trial cannot displace those names.

Every trial uses a single body size. Reject the trial when a name
cannot fit. Han names can break at a familiar suffix. Long names can
try other word breaks after side changes fail.

Choose the trial sizes by station count. A new line break can make a
larger size fit even when a smaller one fails.

| Stations | Trial sizes and stopping rule |
|---|---|
| 3–19 | Bisect between 1 and 3 for up to four trials on the original route. |
| 20–50 | Use up to five bisections. Stop when a trial of at least 2 fits below 1.5 after page correction. |
| 51–100 | Try 1.5, 1.375 and 1.25 in order. Stop at the first accepted size. |
| 101–200 | Try 1.225 and 1.1125 in order with the same stopping rule. |
| Over 200 | Try at most two interval plans chosen by name width and spacing. Stop at a fitted scale of 1.2 or more. |

Both bisection searches stop at a fitted scale of 2.25 or more.
Through 100 stations, if a trial fails on adjusted intervals, retry
that size on the original route. Keep the highest measured
`label_fill` among accepted trials. A gain below 40 percent at 20–50
stops or below 30 percent at 51–100 stops permits only one additional
change of side. Shorter lines allow none.

When neither plan reaches 1.2 on a network with a ring and tilted CJK
names, try once more with clearances computed at 1.6 and a trial pen of
1.45. On a balanced octagon, keep the corners and station intervals in
proportion but allow a crossing between stations to slide along its side.
This gives a wider marker room next to a through track. Reconsider tilted
CJK names even when their old placement fits. For names of up to three
CJK characters, try horizontal positions through the extended search
before falling back to other angles. Require a fitted pen of at least 1.2
and at least the original share of horizontal names. Otherwise keep the
smaller size found first.

The reported type size can differ from a trial size because the final
fit scales coordinates and the larger pen together until the actual
page area, including the legend, fits the original area. Either page
dimension can change. Margins and the legend retain their own sizes.

A saved map records the classic pen in the optional `ink_scale` field.
Each label's `font_scale` already includes its final size. An absent
factor means one. Rendering, collision checks and extension previews
use the pen for line widths and markers. Reject a candidate with any
hard fault, missing name, loss of a protected walk or score loss
above 0.98 points. Smaller networks have tighter score limits. Limit
additional changes of side by station count and check the horizontal
proportion against the original drawing.

Below 20 stations, check the final drawing after fitting it back onto
the sheet. A uniform reduction can take a bend arm below half a cell or
bring parallel tracks within one cell. Reject an increase in the short
bend count or close parallel length. On direct straight hops, also
reject a new change of name side, including at a transfer terminus.
A wider platform at a rounded turn can shift its painted centre even
when the track bearing stays fixed. On a shared straight hop that was
within 22.5 degrees of its geographic bearing, keep the line between
the painted centres within that limit.

Transit and bilingual drawings reuse the route and apply their own
typesetting rules.

An extension preview treats the old names as fixed obstacles. If the
first snap leaves the line disconnected, try other blank sites within
one cell of a draft click. Recompute only its incident hops, keeping
the level-one limits on bends, length and clearance. Check the full
connection before accepting the move. After placing draft names, check
forced hops against the original text again. A row of names can block
every short path between two clicks.
Project the row onto the candidate directions and try a detour past
either end, checking the adjacent turns, all names and the other hops.

### Schematic drawing

Terminal badge lettering uses at least 90% of the largest station em,
rounded up to a hundredth of an SVG unit. Keep the former 1.84 lane
widths as a floor. Measure the short code at that size and reserve the
full pill before placing another sign. Check the adjusted name rows,
platform outlines and walking paths. If the forward slot is blocked,
try a leader and search beside the end at the same size.

See the [station and badge counts for the three drawings](style-audit.md).
New requests use `schematic`. Untagged saved maps retain Classic. The
CLI accepts `--style schematic|classic|transit`. The equivalent Rust
setting is `Options.style`. Render an existing map with a different
`Map.style` to retain its station positions, ordered lanes and name rows.
The schematic pass runs after the Classic layout has finished, including
folding, line cuts and the final choice of name sizes. It reuses the
terminal sign search and walking tree. Only the painted page size and
coverage are measured again.

The lane pitch is `Theme.line_width × scale × ink_scale`, with a missing
ink scale treated as one. One **u** is the pitch divided by 1.25. Each
route uses a round pen of width 1u, leaving 0.25u between lanes. The
inside radius is 2.2u where space permits. A shared bend has a common
centre. Tight corners retain the existing tangent and station limits.
Adjacent lanes with the same RGB and construction status occupy one slot.
For m slots, slot j has offset (j − (m − 1)/2) × 1.25u. Each path carries
its service IDs in `data-line`. The tracks group counts merged courses
in `data-merged`. An uncovered step is tapered back by three times its
offset or 2.2u, whichever is larger, capped at 85% of the straight.

Record the serving contacts after tapering and rounding the merged
lanes. Centre the marker between the extreme stopping contacts so that
several services sharing an outer lane have no extra weight. On a single
lane a small platform slide of up to 0.3u is allowed. Measurements and
rendering use the same circles. The shared layout search retains the
previous clearance envelopes to preserve Classic and Transit geometry.

- Ordinary stops use a circle of outer radius 0.6u and stroke width 0.22u.
  The optional route-coloured tick is 0.6u
  wide and extends 1u beyond the edge of the painted lane. It points
  normal to a straight or bisects the outside of a turn. On a shared
  course only the outside of a stopping lane is available. A stop
  between passing lanes or without a clear tick and name position
  keeps the small circle. The key follows the selected symbol.
- Both modes align names after routing walks. Centre the printed rows
  vertically on a vertical track and horizontally on a horizontal track.
  On diagonals place the inner end of a name next to the marker.
  Check the rotated rows against strands, walks, platforms, other names
  and any visible ticks. Dot mode allows a closer fit. Try both available
  sides before accepting an offset or retaining the old position.
  The saved label coordinates and shared layout trials stay unchanged.
- Select `--stop-marker dot` (default) or `--stop-marker tick` in draw.
  The matching Rust fields are `Options.stop_marker` and
  `Map.stop_marker`, using `StopMarker::Dot` or `StopMarker::Tick`.
  The JSON field `stop_marker` accepts `"dot"` or `"tick"`. Missing
  fields select small circles. Classic and Transit ignore the option.
- Interchanges, branches, termini and walking endpoints use a circle of
  outer radius 1.2u and stroke width 0.35u. Both sizes use a white face
  on light paper and the paper colour on dark paper. Outlines and walks
  use the text ink. The SVG radius excludes half the stroke width.
- Each walk uses one solid 0.43u stroke, drawn before both circles.
  Touching circles retain independent outlines.
- Labels keep their computed sizes, line breaks and rotation, with 1.15
  line spacing and natural glyph widths. Weight is 500 for ordinary
  stops and 600 otherwise. The 0.56u stroke behind the text takes the water colour
  when the final name box intersects a river. Elsewhere it takes the paper colour.
  Measure the nearest row in its rotated axes and leave 0.4u of
  clearance from the outer edge. Preserve line breaks and baseline angles.
- Light paper and ink are `#f6f4ee` and `#1b2430`. Dark paper and type
  are `#14181f` and `#eceae4`. Dark mode adds a 0.14u edge beneath lines
  and badges below luminance 0.08. Route colours stay unchanged.

The heading uses the selected local or translated name with the network
name as fallback. Include the category, distinct English name and supplied
`data_date` on the second line. The example dates follow the matching
service counts in `tools/fixes` (`expected.date` or `expected.as_of`).
Leave missing dates blank. Script selection uses the station text,
including kana for Japanese. One **v** is 1% of the foreground width.
The title is 3.6v, subtitle 0.74v and outer margin 2.2v. The bottom key
starts with three rows, adding rows until the columns fit. Align badge
and name starts separately in each column. The station, interchange and walking
symbols sit on the right. The source credit uses 0.44v below the last row. On a narrow sheet, fit the title, source and single-column key to the
foreground width. Only an explicitly requested side key adds width. An explicit paper ratio
may add whitespace around the whole sheet.

### Walking transfers

Prefer a straight link between the two station outlines, even when the
bearing differs from the grid. A bend is a fallback for an obstruction.
Check the final stroke against the names and platforms on both sides.

After folding and opening slots for names, use the projected station
coordinates in metres. Tighten before changing to style-specific type. A separation of at most 300 m calls for a station
gap of at most 6u, and up to 600 m calls for 12u. For each of the four
axes, move both ends towards one another. Carry a non-parallel rail
segment with its station and spend only the available clearance along a
parallel segment. Keep all vertices of each service cycle fixed, including
cycles formed by multiple paths. Stop a move at a fixed vertex, another
platform, or a clearance limit. Try smaller movements when the geometry,
names or score would suffer. Retain the old layout when none passes.
The caps are layout goals, not permission to change the topology.

Use the shortest spanning forest on the supplied pairs, after reserving
explicitly protected pairs and same-station connectors. Keep the full
set of walking pairs in the SVG description, including omitted sides of
triangles. Internal connectors do not count as walking transfers.

Join the circle centres directly at any bearing, drawing under both
markers. Only a crossing of an unrelated service or a
collision with a label row or another marker allows an elbow. Search
for the shortest clear two-leg route with the same endpoints, an interior
angle of at least 90 degrees and length at most 1.3 times the direct
distance. Check both limits again after SVG rounding. If no candidate
fits, retain the straight stroke. Each path is stroked once.
The final typesetter tries moving a neighbouring name and checks the
painted paths before accepting a crowded placement. If a name still
blocks the walk, retry the sheet with a smaller uniform type size,
keeping the normal glyph proportions.

Run `cargo run --locked --release --example walks -- examples tmp/walks`
to rank the twenty longest walks and save one JSON report and SVG per
city. The report distinguishes painted path length from station gap in
route widths. Points are in SVG coordinates. Count a line once per walk
when its centreline crosses the path and it serves neither endpoint.
Count each touched station name once across all its rows. The field
`edge_error` measures endpoint distance from the centre in route widths. Angles
are the smaller angles in degrees to the serving lanes at each marker.
The median averages the two middle observations for an even count.
The 90th percentile takes rank `ceil(0.9 × count)` in ascending order.
Layout seconds exclude rendering the saved SVG and measuring walks.

### Midline numbers

On long lines, repeat the route code where a rider would otherwise
have to follow the line a long way to find a sign. Short lines and
well-covered stretches keep their existing signs. The extra badges
are enabled by default in all three styles. Use
`svg::RenderOptions::default().with_midline_badges(false)` or set
`midline_badges` to false in the extended options or browser render
request to hide them. The signs appear in
`g#wayfinding`. Each has a service ID, an accessible route code and
the same colour, lettering and shape as a normal terminus at 80% size.
The four entries in the symbol key stay the same with or without route numbers.

Measure in units of the printed stroke, excluding the space between
lanes. Record paths after lane offsets, merges, tapers and rounding to
hundredths of a pixel. A path contributes its length to each service it
carries. Join paths only at their original course endpoints. A branch
can reach a number by either route through its junction. A crossing
alone never creates a shortcut. Use minor arc lengths for bends and
chords padded by their sag for collision tests.

A terminal counts at the junction only if its sign was painted.
Project each new badge centre onto its straight. Propagate distances
from those sources through the service graph. On a source-free interval
of length L with nearest distances a and b at its ends, the maximum is
(a + L + b) / 2. A component without a sign has infinite distance,
reported as JSON null. This includes unsigned rings in the baseline.

Leave services up to 90 widths long and services already within 90
untouched. Try both sides of straights in the finished drawing, keeping
the full projected span clear of stops. Test the printed rectangle
against station markers, rotated name rows, transfer links, arrows,
river labels, the key and earlier badges. Keep an edge gap of 0.4 to
1 width from the serving stroke and at least 1.5 from other strokes.
Prefer matching positions across parallel lanes. Number a single
merged stroke in service order along the straight. Skip an inner lane
if both sides are blocked. Never reroute or typeset a name to make room.

Add one sign at a time, revisiting its position as others are added.
Stop at a maximum distance of 90, three additions or no improvement.
Prefer covering unsigned components and reducing excess distance first.
Compare service colours in D65 CIE Lab using CIE76 ΔE < 25. Record
each pair's nearest crossing or parallel overlap midpoint. For equal
gaps, use the worse baseline coverage and hold the location fixed.
For crossings and parallels within six widths, favour signs within 30
widths along each route. The coverage count uses 90 on both services.

Run `cargo run --locked --release --example wayfinding -- examples` for
one JSON object per city with all service and pair measurements.
Pass `--maps` before a directory of saved layouts to skip routing.
Encounter points are SVG coordinates. An absent encounter means no
crossing or overlapping parallel projection. Compare the [three example
drawings](wayfinding.md) or run
`cargo test --locked -p auto-metro-map --lib svg::wayfinding::tests`
to check placement on straights, branches and shared tracks.

### Transit drawing

At a crowded terminus, try the continuation of the line and a short
leader first. If both fail, search the four sides of the lane in
quarter-height steps. The last offset adds 6 badge heights to the
initial clearance. Stop when the next offset cannot improve the best
score. Each slot must clear painted rails, names and occupied boxes.

Pass `Options::transit()` or `--style transit` to request this older
typesetting. Set `--style classic` or choose
Classic in the editor to get the original drawing for the same input.

Keep the route search independent of the pen. Choose the sheet and the
compact layout first. Typeset the winning geometry a second time, keeping
a place for every name during the search. An interchange has priority,
including both ends of a walking transfer. Try horizontal type first,
on one line or two. For a short name, try sliding the single line before
accepting a break. Split at a word boundary or a familiar suffix where
possible. An unbroken name of four or more Han characters can also split
near the middle. Try horizontal alternatives before tilting a name. Revisit tilted interchanges once their neighbours have moved.
Ordinary stops keep the original preference for their side and angle.
Explicit user scales take precedence over the standard type sizes.

One unit **u** is the requested text size, normally 0.30 grid cells or
12 pixels at 40 pixels per cell. The pen width **p** is 0.16 cells in
Classic and 2u/3 in Transit, limited to 0.16–0.24 cells. A drawing's pen
scale applies to both styles. Shared straight tracks place their lane
centres one pen apart. At a tight bend the centres taper closer together
to preserve the inside radius, with the same width of ink throughout.

| Feature | Size |
| --- | --- |
| Single line | p, including rings |
| Parallel lanes | p per lane, touching on straight track |
| Crossing | Paper-coloured backing extends 0.24p past the Transit bundle on each side |
| Ordinary stop or terminus | Circle with 0.62p outer radius, with a route badge at termini when it fits |
| Interchange | Circle with 0.88p outer radius, or a capsule of the same thickness across consecutive stopping lanes |
| Ordinary name | Common station size, regular |
| Interchange name | Common station size, bold |
| Walking connection | 0.40p dotted line over a 0.82p strip of paper |
| Water | 2.60p under the network |

The same pen applies to the full route, including the approaches to a
shared bundle. A low-contrast colour may have an inset edge within its
pen. Compare the uniform pen with rings drawn at 1.125p on the same
layout. The uniform pen keeps the ring legible by shape and leaves other
services equally clear at interchanges.

A single shared symbol or a chain of circles with solid, outlined links
means a change in the same station. A dotted walk joins distinct platforms.
Markers have white interiors and dark outlines. A capsule lies perpendicular
to a stopping track's straight approach and takes one of the four octilinear
axes. A through service splits the platform into separate marks so its colour
remains visible. At a crossing the upper course paints its clearance before
its colour. Test names against the outside lanes and curved corners, including
the sag between the chords used to bound each arc.

The historical Transit renderer repeats numbers about every 54u, or
74u for names longer than three characters. This behaviour remains
available with midline numbers disabled.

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

Run `cargo test --locked -p auto-metro-map --lib transit_names_fit_both_sides_of_a_transfer`
to check the service colours in both themes on London and Vienna.

Single-language labels remain the default. The `draw` example takes
`--bilingual en` to append an English translation to each main name
before line breaking. With the browser's `bilingual` option enabled, a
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

### Stations with more than eight approaches

Supply **one** station ID and normal service paths in the network JSON. Do
not add dummy stops. The layout counts incident track edges after merging
nearby platforms, following local and shared tracks and inserting crossings.
Nine services on the same track still occupy one direction.

Each pair of adjacent markers uses one port at both ends of the connector.
A chain of *k* markers therefore has room for *6k + 2* rail approaches.
The engine uses the shortest such chain, with up to seven approaches at
either end and six per interior marker. It tries cuts in geographic order
and cuts that group the arms of a service, preferring fewer split services,
then fewer breaks in angular order and a more even distribution. A failed
routing, missing station name or unsafe connector triggers another partition.

On output, `station_groups` is an optional array of chains of zero-based
indices into `Map.stations`. For example, `"station_groups": [[3, 19, 20]]`
means that markers 3, 19 and 20 share one station ID. `Layout.station_of`
still points to marker 3, including for merged platforms. Each marker lists
its own stopping lines. Take the union by ID to display all services. The
single label can sit beside any marker. `links` includes `[3, 19]` and
`[19, 20]`, drawn as straight, outlined station connectors. Neither adds a
rail hop. When every degree is at most eight, `station_groups` is absent.

Quality checks resolve each track endpoint at its painted marker and compare
the resulting physical hops and services with the original network.
`split_stations` counts physical stations and `station_markers` gives the
number of markers by ID. Missing or invalid chains, connectors shorter than
0.4 grid cells, contacts with other tracks or stations, and lengths over
1.5 cells are hard faults (`invalid_station_groups`, `connector_hits`,
`long_connectors`). Zero counts and the empty marker table are omitted for
these new fields. The default SVG description on a split drawing lists
each labelled station once. Explicit descriptions supplied by callers
remain their own text.

If no partition works, `Error::HubLayout` includes the station ID and its
number of directions. Wasm reports `code: "hub_layout"` with `station` and
`directions`. Editing a finished drawing with split stations returns
`Error::SplitStationEdit` (Wasm `split_station_edit`). Add stops and paths
to the original network and run layout again.

### Layout results and previews

`lay_out` returns a `Result<Map, Error>`. An empty service, a repeated
station or line ID or a reference to an unknown stop returns `Error::Empty`,
`Error::DuplicateId` or `Error::UnknownStation` respectively.
On an unsplit network, if routing fails or every candidate breaks a hard rule, the result is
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
tangencies and overlaps retain their usual checks.

When adding a line, keep the existing station names in place, including
their angles, line breaks and sizes. Route around the occupied rows and
place only the new names. The preview tests compare the original labels
with the same entries in the extended map.

`grow::add_line_with_report` returns
the preview level and blockages. Check returning strokes at the fitted
pen width. If every course for a section with new stops is blocked,
try going around the entire row of names before inserting the stops.
Fixed clicks keep their two-sided repair pass. Level 5 can still
include conflicts.
New names inherit the type size of the existing drawing. The legacy
`pending_label_tiers` list stays empty.
After a paper change, replay can use the first relaxed routing level if
each projected free stop stays at its exact position. The saved anchors,
intervals and drawing bounds are still checked.

### Checking changes

From the repository root, run the checks below against the bundled
networks. The first prints one JSON record per input with the quality
report, station names, walks, badge coverage and SVG. The second checks
the actual marker positions, name clearances and transfer paths on
small maps. The third verifies that previewing parallel service leaves
the existing drawing in place.

```sh
cargo run --release --locked --example name_stats -- --audit examples/*.json
cargo test --locked -p auto-metro-map --lib svg::schematic::tests
cargo test --locked -p auto-metro-map --lib adds_a_parallel_line_without_mutating_old_content
```

In the report, check `hard_violations`, `labelled` and `stations` together.
Compare the SVG with the [three sample drawings](style-audit.md).
Use `cargo test --locked --test local_layout` for small cases covering
right angles, turns on shared track, station spacing and walking links.

The native and browser tests compare the complete serialized map and
SVG in Classic, Transit and Schematic for Chengdu, London, Vienna and
`tiny`. All four examples are required. The comparisons include water
and walking links. Repeated and concurrent layouts must produce identical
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
reordering and concurrent layout on Chengdu, London and Vienna.

`report` records spread, text size and language. Only matching settings
enter the regression ranking. A missing setting remains unknown, including
defaults that an older draw executable does not report. `jitter` ranks
failed layouts worse than every measured value. If either middle sample
failed, the median reads `failed`. A completed drawing with hard errors
keeps its measurements. Either kind of failure gives a nonzero exit status.

## Speed

Grid search indexes chain bounds in four-cell buckets along each axis.
Buckets wrap after 32 entries. Aliases add candidates, and the exact
intersection tests still decide contact. Cooling checks whether either
fold has a free exit in cyclic order before collecting nearby tracks.
Repair keeps the costs of illegal moves. The spacing sweep breaks ties
by input index to preserve the order of floating-point operations.
Label placement indexes markers and track bounds by horizontal position.
Rejoining tracks at unmarked crossings checks for a common endpoint
before comparing services. Paper fitting reuses a page measurement until
its geometry, labels or legend change.

On sparse natural layouts, the optional second projection competes
with local page compression. If walking links number at least 4.5% of
graph nodes and local compression already increased the fraction of the
page covered by names by more than 25%, the search skips that projection.
This heuristic can miss an improvement on other networks. Requested
sheet proportions still use the full projection search.

The two fallback projections depend only on the graph and options. Trunk
guides share their routes and fitted candidates within one drawing.
During cooling, a junction remembers the cost difference and fold choices
for each tried offset. A change to any bucket covering the old or new
tracks, far exits or walks invalidates nearby proposals. Finishing passes
skip settled sites until a nearby edit. Random draws keep their order.

For large translations, the spacing sweep follows the first vertex to
screen out pairs that stay far apart. Exact tests use the original
coordinates. Sorting the resulting constraints in the original sweep
order preserves rounding. The solver reuses reduced rows and solves
independent diagonal anchors once. Label searches reuse buffers across
angles and discard offsets whose minimum cost cannot win.

## Data

Networks are plain JSON, see `Network` in `model.rs`. The real networks in
`examples` start from OpenStreetMap. `tools/osm.py` fetches the raw data and
applies the corrections in `tools/fixes`, each of which names its source, so the
result can be rebuilt and checked. `tools/check.py` compares the counts with the
operator's.

### Editable route skeleton

The `route_export` example writes the graph and its routed geometry before
station spacing and label placement. The `draw --route` option loads the same
file and continues through the existing spacing, line ordering and label
stages.

The JSON has four top-level arrays. Node and edge IDs are zero-based and stay
stable for the same network and cut options. A node's `at` is its schematic
position in grid cells. `geographic_at` is the projected source position in
metres. `stations` contains every input station ID represented by that graph
node, including merged platforms. `crossing` is true for a stationless graph
crossing.

```json
{
  "nodes": [
    {
      "id": 0,
      "stations": ["north-gate"],
      "crossing": false,
      "at": [3.0, 0.0],
      "geographic_at": [0.0, 0.0]
    }
  ],
  "edges": [
    {
      "id": 0,
      "ends": [0, 1],
      "lines": ["red"],
      "path": [[3.0, 0.0], [3.0, 3.0]]
    }
  ],
  "links": [[0, 4]],
  "rotation": [[0], [0, 1, 2]]
}
```

`edges` use graph edge IDs for their endpoints and list input line IDs. Their
`path` runs from the first endpoint to the second and includes every bend.
`links` are walking transfers between graph nodes. Each row in `rotation`
lists the incident edge IDs in the order recorded by the original route.

Export uses the initial grid route. A full layout may compare additional
routes, refine bends or choose a different spacing. Import skips route
search and retries. It fits the supplied paths, places labels and draws
the map. Compare the resulting reports using the same network and options.

On a natural sheet with no explicit type tiers, continuations, bilingual
names or platform groups, a second spacing solve can shorten an unusually
long walk. When both placements have every name and no hard faults, keep
the smaller page at the same type size before comparing walk lengths.

After folding and walking adjustments, try redistributing length around
short turns on the supplied route. The spacing minimum stays at 0.12 cells.
An arm below half a cell gets a soft target of 0.62 cells in a separate
displacement solve. Hold cycle vertices and walking vectors fixed. Retain
the unchanged geometry as a candidate.

For a complete classic or schematic sheet with at least 200 stations,
start the type search at 0.8 percent of the geometric mean of the page
dimensions including the legend, capped at 1.75 times the incoming size.
Try moving a blocked name, changing its line break and moving a neighbour.
If the name still fails or covers a painted walk, retry that name alone
down to 75 percent, allowing one exception per 40 stations. Check station
ownership, spacing, painted walks and hard faults again. Smaller drawings
with short arms try the existing body size. Rank successful geometries by
mean name height divided by the square root of page area, discounted by
the ratio of short turns to stations. The usual typesetter remains the
fallback when none of the trials passes.

For a rendered comparison, multiply the most frequent station font size
by 1000 and divide by the square root of the SVG viewBox area. The final
schematic can have a different heading and legend from the classic
drawing used during spacing. The route regression fixtures store only
the edited positions and bends for the public London example. The
current fixtures use 373 nodes after two false crossings were removed.
One captures station spacing and the other includes walking adjustments.

    cargo run --release --example route_export -- examples/vienna.json route.json
    cargo run --release --example draw -- examples/vienna.json map.svg --route route.json

Keep the arrays in ID order, including the original station and line IDs,
edge endpoints, walking links, geographic coordinates and rotation rows.
To move a station, edit its `at` and the matching first or last point of
every incident path. A stationless crossing can move in the same way.
The same tracks must still cross there, with their half-edges alternating
around the node. The geographic position stays fixed. Each nonzero segment
must be horizontal, vertical or diagonal at 45 degrees. Import accepts
six-decimal coordinates and snaps segments with a perpendicular deviation
of at most 0.001 grid cells from the nearest direction, solving for all
bends and shared node positions together before spacing. Consecutive segments
can meet at a bend and different tracks can meet at a shared node. Neither
may double back over a common interval. Spacing can change lengths.

For a decodable skeleton, `lay_out_with_route` returns structural and
geometry errors together in `RouteError::Invalid`, one per line, up to 50.
Indices are zero-based. Coordinates are grid cells unless marked geographic.
For example, a misplaced endpoint and a new crossing can produce these lines.

    edge 3 endpoint 1 at [2.0, 5.0] misses node 4 at [2.0, 4.0]
    edge 0 segment 0 crosses edge 1 segment 0 at [2.0, 2.0]

#### Straightening an exported route

Run this optional offline pass on an export and its matching network before
spacing and labelling. It straightens the trunk lines, turns most diagonal
track horizontal or vertical and moves bends away from interchanges.
Allow four minutes for a large city. Install the pinned dependencies in a
separate Python environment (tested with Python 3.13).

    python3 -m pip install -r tools/straighten/requirements.txt
    python3 -m tools.straighten examples/vienna.json route.json straighter.json --seconds 60 --workers 3
    cargo run --release --example draw -- examples/vienna.json map.svg --route straighter.json

The defaults give the search 60 seconds and three single-threaded workers.
Small networks can finish early. The tool saves the input first, then
atomically replaces it at the output path after the initial position fit
and each accepted change. Interrupting the search leaves a complete route.

Runs of stops with the same services are split until each piece needs at most
one bend. Temporary vertices inside an edge disappear on export. At each
junction, choices preserve the cyclic order of the tracks and include the
original directions. Service paths identify through movements, including
the closing turn of a ring. Walking links constrain relative station positions.

The search works on windows of nine junctions at first. It varies their
directions, lets up to 24 additional nearby nodes move and solves a
mixed-integer problem. When tracks collide, the solver adds separating
constraints and tries again. It then refits the whole map with directions
fixed. Only collision-free fits with lower total cost survive.

A window this small can never straighten a line across the whole city. A
coarse stage, four fifths of the time, therefore also takes one line at a
time and asks for a single horizontal or vertical axis through up to
fourteen consecutive legs, while every other station is free to move.
Between junctions it allows one bend. The fine stage starts from that
result and cuts the longer runs so that they can bend twice.

The cost charges each cell of diagonal track and each turn. A turn at an
interchange costs two and a half times as much as one between stations and
a right angle half as much again as 45 degrees. Lines with many
interchanges pay up to three times the price, closed rings half as much
again. Short reversals, displacement, uneven spacing and arms that
reach far beyond the interchanges add to the total. The constants are in
[`constants.py`](../tools/straighten/constants.py).

On exports of five networks, 240 seconds and four workers (30 seconds for
Vienna) gave these counts on the route graph, before and after.

| Network | Bends at interchanges | Diagonal track |
| --- | ---: | ---: |
| Vienna | 5 / 0 | 31% / 2% |
| Chengdu | 29 / 7 | 34% / 16% |
| London | 69 / 47 | 30% / 23% |
| Beijing | 41 / 11 | 24% / 10% |
| Guangzhou | 28 / 7 | 32% / 12% |

The progress count uses the route graph. Use the report from `draw --route`
to compare interchange bends after spacing, which can change the count.

#### Round-trip comparison

These measurements use the five `world/` networks with default options.
Each pair shows direct layout first and import of the unedited export
second. Both runs labelled every station and reported zero hard violations.

| Network | Labels | Interchange bends | Total bends | Score |
| --- | ---: | ---: | ---: | ---: |
| Vienna | 99 | 5 / 5 | 8 / 8 | 92.8169 / 92.8169 |
| Paris | 321 | 50 / 50 | 105 / 105 | 77.3560 / 77.3431 |
| London | 344 | 72 / 72 | 175 / 175 | 75.2097 / 75.1648 |
| New York | 424 | 102 / 102 | 192 / 192 | 79.1603 / 79.1678 |
| Tokyo | 217 | 47 / 50 | 123 / 122 | 77.6879 / 77.4830 |

The unweighted mean score changed from 80.4462 to 80.3951 (-0.0510).
Tokyo had the largest change. The initial route has three more bends at
interchanges after spacing, despite one fewer bend overall. The score
penalizes interchange bends separately. Direct layout can compare guided
routes and refine hops, while import keeps the supplied route.

In a separate Vienna edit, shifting stations `s50`, `s51` and `s52` by
+0.25, −0.25 and +0.5 cells along the x axis and updating incident endpoints
kept all 99 labels, zero hard violations, five interchange bends and eight
total bends.

## Water

An optional `water` array on a network describes named features. Each entry
has a local `name`, translations in `names`, and one of three geometries.
A `channel` carries a graded geographic survey, as described below.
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

For hand-selected `river` and `area` geometry, supply main rivers first. Up to six reaches or rings are drawn. A known
`width_m` below eight metres, short reaches and small slivers are filtered.
River names use the station language and are placed on straight runs clear
of track, stops, signs and station names. On long reaches the transit
style also checks the gaps between the first nine candidate positions.
The SVG background layer uses
rounded corners and a stroke 3.2u wide in Schematic. The water label
uses 1.8u type with 0.3em spacing and italic Latin letters. Classic
and Transit retain the 2.6-pen stroke. It keeps the bends
between approaches to stations while the river stays inside the foreground
margin. Remote ends and reaches that detour outside that margin can be
clipped. The search considers
the first 32 features, at most 12 rings per area and up to 512 input points
per line or ring. Simplify longer surveys before layout.

### Graded channels

The water layer takes its survey points from the input network.
Each output channel keeps its input index.

The router counts distinct crossing services and nearby stops on each side
of each survey. The most crossed reach with stops on both banks seeds
the system. An enclosing through course supplies its tails. Grow the
trunk at free ends, preferring the same name, and test substantial arms
that return to that trunk. A heavily crossed feeder needs a surveyed
continuation upstream and a clear route to the edge.

Search the eight grid directions between successive signed track crossings.
Reserve the earlier courses. If the main stem cannot reach the edge or
pass the rounded checks, retry the system on a different grid. At a fork, move the common tip or land on a
straight part of the parent. Recheck the original stations within 3 km,
the sequence and direction of crossings, and the quarter-cell clearance
along parallel tracks. Check the rounded path too. Move straights or
replace elbows where the circular arcs would cut across track. Open tails
run two cells past the outermost track and continue to the drawing margin
when there is room. All water is painted behind the foreground.

A through stroke is 3.2 pen widths and an arm 2.2. In Schematic
the pen is 1u (lane pitch divided by 1.25) for routing and painting alike. Tangent circular arcs
have the stroke width as centre-line radius. Light paper uses `#d9e9ee`
with `#4f7f92` type. Search clear intervals on the longest tangent runs
first. The text transform records its centre and direction. Schematic
river type is 1.2 times the station em, independent of channel width.
Keep the original reach name and source index in the map for bank
checks. For display, collapse shared Chinese prefixes ending in 江, 河,
溪 or 川. Omit ungrouped 分叉 and 支叉 annotations. Reserve the title
once, only after it fits a clear run, so a later reach can supply space.

Run `cargo test --locked -p auto-metro-map --lib water::` to check
bank preservation, river crossings and clipping on public inputs.

### Hand-selected examples

Run `cargo test --locked --release -p auto-metro-map --lib water::tests::city_report -- --ignored --nocapture`
to check the example water layers, including any local copies in
`tools/cache/water-test`. This compares station banks and service hops,
checks the unchanged foreground and reports seven timings for placement
alone. The SVG renderer chooses the name positions using the final theme.

The Thames in London and the Danube, New Danube and Donaukanal in
Vienna use OpenStreetMap surveys. Lakes and coastal water need closed
`area` rings. The renderer never invents a shoreline from an empty input.

Run `python3 tools/osm.py --water london vienna chengdu` to update only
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
