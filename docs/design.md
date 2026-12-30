# Design

A person who draws a metro map by hand settles the big shapes first and the
details last. The modules in `crates/auto-metro-map/src` work in that order.
Spacing and label placement can run several times as the engine checks
which drawings leave enough room for every name.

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

`Options::label_scales` specifies font multipliers for one, two, and more
stopping lines. For example, `[1.0, 1.15, 1.3]` gives three sizes, with
the final tier applying to stops on three or more lines. Multipliers
must be positive, finite and nondecreasing. An empty list starts all
stations at the base size and allows automatic enlargement. A configured
tier must render between 1 and 256 pixels at the default grid scale. `Map::label_coverage` records placed
and total station name counts when coverage is incomplete.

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

An obstructed ordinary stop can keep its original size when the larger
text has no position. At most one stop in twenty can use this exception,
rounded down. Transfers keep the larger type. Han names of four or
more characters can break near the middle. A long name can try other
word breaks and a vertical baseline when the usual positions fail.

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

### Transit drawing

At a crowded terminus, try the continuation of the line and a short
leader first. If both fail, search the four sides of the lane in
quarter-height steps. The last offset adds 6 badge heights to the
initial clearance. Stop when the next offset cannot improve the best
score. Each slot must clear painted rails, names and occupied boxes.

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

A single shared symbol or a chain of circles with solid, outlined links
means a change in the same station. A dotted walk joins distinct platforms. A through service splits the white platform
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
`METRO_FIXTURES="$PWD/world" cargo test --locked -p auto-metro-map --lib route_colors_match_extended_inputs -- --ignored`.
The test uses the four bundled examples and 163 additional networks
from the fixture directory.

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
tangencies and overlaps retain their usual checks. Adding a line should
leave the original drawing in place. `grow::add_line_with_report` returns
the preview level and blockages. Level 5 can include conflicts.
New names use their configured tiers. The growth report lists existing
stations in `pending_label_tiers` when their font changes at the next
full layout.

### Checking changes

The native and browser tests compare the complete serialized map and
the SVG in both styles for Chengdu, London, Vienna and `tiny`. All four
examples are required. The comparisons include water and walking links. Repeated and concurrent layouts must produce identical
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

Grid search indexes chain bounds in four-cell buckets along each axis.
Buckets wrap after 32 entries. Aliases add candidates, and the exact
intersection tests still decide contact. Cooling checks whether either
fold has a free exit in cyclic order before collecting nearby tracks.
Repair keeps the costs of illegal moves. The spacing sweep breaks ties
by input index to preserve the order of floating-point operations.
Label placement indexes markers and track bounds by horizontal position.

On sparse natural layouts, the optional second projection competes
with local page compression. If walking links number at least 4.5% of
graph nodes and local compression already increased the fraction of the
page covered by names by more than 25%, the search skips that projection.
This heuristic can miss an improvement on other networks. Requested
sheet proportions still use the full projection search.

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
