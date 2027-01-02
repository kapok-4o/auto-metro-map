# auto-metro-map for Node.js

Lay out a transit network and render SVG with Node.js 20 or newer. The
ES module reads the bundled WebAssembly file relative to its own location.
Installation and use need no network access, Rust toolchain or install scripts.

Install a local archive in your project with
`npm install --offline --ignore-scripts --no-audit ./auto-metro-map-0.1.0.tgz`.

## Command line

Run `node_modules/.bin/auto-metro-map` from the project where you installed
the archive. In an npm script, use `auto-metro-map` directly.

```sh
node_modules/.bin/auto-metro-map network.json map.svg
cat network.json | node_modules/.bin/auto-metro-map --language zh-Hans --paper poster > map.svg
node_modules/.bin/auto-metro-map --format json -o layout.json < network.json
```

The first path is the input network in UTF-8 JSON. The second is the output,
which you can also specify with `-o PATH` or `--output PATH`. Omit either
path or use `-` for stdin or stdout. Use `--` before paths starting with a
dash. Relative paths start in the current working directory.

- `--format svg` (default) writes the exact bytes of `render(layout(network))`
  with the selected options. `--format json` writes the layout object, suitable
  for a later call to `render`. The filename extension does not select the format.
- `--language zh-Hans` selects translated names where available. Use
  `--bilingual` for English below Chinese.
- `--paper` accepts the web presets `city` (natural shape, default), `poster`
  (0.72), `phone` (0.62), `square` (1) and `landscape` (1.78). For a custom
  width divided by height, use `--aspect 0.8` instead.
- `--stop-marker tick|dot` for ordinary schematic stops (default `dot`). The layout and render options use `stop_marker`.
- `--style schematic|classic|transit`, `--text-size` (positive) and `--spread` (0 to 1)
  select the drawing and layout settings. `--dark` applies to SVG only.

`--help` writes usage to stdout. Argument, input, engine and output errors
go to stderr and set a nonzero exit status. The command checks for an output
file pointing to the input before overwriting it. Avoid redirecting stdout
onto the input with `>`, which truncates the file before the command runs.

## JavaScript API

```js
import { readFileSync, writeFileSync } from 'node:fs'
import { layout, render, MetroMapError } from 'auto-metro-map'

const network = JSON.parse(readFileSync('network.json', 'utf8'))
try {
  const map = layout(network)
  writeFileSync('map.svg', render(map))
} catch (error) {
  if (!(error instanceof MetroMapError)) throw error
  console.error(error.operation, error.code, error.message, error.hard_errors)
  process.exitCode = 1
}
```

All calls are synchronous. Each result is independent of subsequent calls.

- `layout(network, options?)` takes a JSON object with a name, stations
  (`id`, `name`, `lon`, `lat`) and lines (`id`, `name`, `color`, `paths`).
  Each path is an ordered list of station IDs. The result is a plain map
  object with grid coordinates. Defaults match the native `draw` command
  (schematic style, local names, spread 0.6 and text size 0.3). Pass
  `{ style: 'classic' }` to restore the original drawing. `render(map, { style: 'schematic', dark: true })`
  changes the drawing without running layout again. Untagged saved maps use Classic.
- `render(map, options?)` returns the SVG string. Pass `{ dark: true }` for
  dark paper. If you set `text_size` in the layout, supply the same value
  here. See the bundled TypeScript declarations for the full data format.
- `MetroMapError` preserves the engine's message and code, such as
  `duplicate_id`. For `invalid_layout`, `hard_errors` gives the nonzero
  counts by rule. Malformed requests without an engine code use
  `invalid_request`. A WebAssembly failure uses `wasm_error`.

### Preview a new line

`previewLine(map, line, options?)` leaves the input map unchanged, even on
failure. Pass the same layout options used to draw the map. This example
adds a branch at station `a` in the original network.

```js
import { layout, previewLine, render } from 'auto-metro-map'

const options = { label_scales: [0.8, 1.3, 1.6] }
const original = layout(network, options)
const [x, y] = original.stations.find(s => s.id === 'a').at
const preview = previewLine(original, {
  id: 'N', name: 'North Branch', short: 'N', color: '#cc9944',
  stops: [
    { id: 'a' },
    { id: 'mid', name: 'Market Square' },
    { id: 'end', name: 'North Park', at: [x, y - 8] },
  ],
}, options)
const svg = render(preview.map)
```

An ID alone reuses a station. A new ID with a name lets the router place
the station. Add `at: [x, y]` to request a specific grid position. If space
is tight the engine can adjust that position. Read the final coordinates
from `preview.map.stations`.

The result separates the new `map` from diagnostics for this line alone.

- `level` ranges from 0 (strictest routing) to 5. At level 5,
  `compromised` is true and the drawing may contain conflicts.
- Each entry in `blockages` gives `from` and `to` as zero-based indices
  into `line.stops`, plus an `obstacle` description. Equal indices refer
  to one stop. A route with blockages can still be drawn.
- `pending_label_tiers` is always empty and kept for existing clients. A new
  transfer no longer changes the text size of a station.

If an interval has no visible track, `previewLine` throws a `MetroMapError`
with operation `add_line`, code `invisible_hop` and zero-based `from` and
`to` indices. Input errors such as coordinates without a station name use
`invalid_request` and have no interval.

## Building from source

In the repository, install the Rust target `wasm32-unknown-unknown` and
cache the locked Cargo dependencies before going offline. From
`bindings/node`, run `npm pack` to build and bundle the Wasm and MIT license.
`npm run build` builds the local module alone. `npm test` packs it, installs
the archive in a temporary project and compares SVG bytes with native Rust.
The command tests run the installed executable from another directory and
compare its SVG and layout JSON with the installed JavaScript API.
The preview tests compare maps, diagnostics and errors with a separate
instance of the packaged Wasm, including a retry after consecutive failures.
