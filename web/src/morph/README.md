# Metro map motion

```ts
import { createMorph } from './index.ts'

const morph = createMorph(network, map)
const frame = morph.frame(progress, reducedMotion)
```

Construct once per layout. Progress runs from 0 (geography) to 1 (the supplied
map). Seeking backwards uses exactly the same positions. With reduced motion,
progress below 0.5 selects geography and the rest selects the map. A toggle
can call `frame(0)` or `frame(1)` directly without scheduling intermediate frames.

The result has the same order, grid units and fields as the map. Each label
also has `opacity` from 0 to 1. Consume it before calling `frame` again. The
result and coordinate arrays are reused, and static metadata is shared with
the input. Keep both inputs and the result read-only. Use `structuredClone`
only when retaining a snapshot.

## Geometry

The starting positions use the projection in `graph.rs`. Station ids identify
the correspondences for a least-squares translation and a single scale with
north up. If the best scale is nonpositive or numerically zero, matching
root-mean-square radii keeps a rotated network visible. Missing station ids
start at the supplied map coordinates.

Track ends are matched by coordinate and service. A crossing between stops
uses the intersection of the corresponding geographic hops when it can be
identified. An unresolved junction starts at its map point. Coincident stops
on identical services can be ambiguous because tracks carry no endpoint ids.
The network only gives stop sequences, so geographic hops are straight.
Their samples match the cumulative arc fractions of the routed vertices.

The city and closed services turn and scale before the finer bends settle.
Local adjustments start near the centre, with a delay of at most 5% of the
moving interval. Labels keep their map offsets and fade only while the
geometry is still. Short spurs that would sweep across a nearby track retract towards their
junction while it passes. The interpolation assumes compatible topology. It cannot
guarantee a crossing-free path for arbitrary changes to station order or
self-intersecting inputs.

## Checks

Run from the project root with Rust and a Node version supporting type stripping.

```sh
node --test --experimental-strip-types web/src/morph/tests/*.test.mts
node --experimental-strip-types web/src/morph/tests/export.mts examples/vienna.json > web/src/morph/vienna.map.json
```

The exporter builds the small Rust example against the workspace libraries,
writing one map per input to standard output and quality reports to standard
error. It retries the same spacing as the web worker if the default fails.
Tests read those maps directly. The generated executable lives in
the ignored `dist` directory here.

For each network the tests check the fit, exact final geometry, point travel
and proper crossings at 120 equal steps. They also apply a fixed affine
distortion so the same tests exercise motion when the layout merely rescales
geography. The timing test measures calls to `frame` after warmup, excluding
layout, preparation and drawing.
It checks the maximum thread CPU time and the 99th percentile of elapsed
time against 2 ms, and reports the slowest elapsed time including scheduler
pauses. On runtimes without a thread clock it checks maximum elapsed time.
