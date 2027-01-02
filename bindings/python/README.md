# auto-metro-map for Python

The wheel includes the Rust engine as WebAssembly. Wasmtime runs it locally.
An installed copy needs Python 3.11 or newer and the pinned Wasmtime wheel for
the host platform. It does not need Rust, Node.js, a browser or network access.

## Build and verify

Use a checkout with the Rust `wasm32-unknown-unknown` target, Cargo with
`profile.release.trim-paths` support, and pip 22.3 or newer. From this directory run

```sh
python3 build_wheel.py
python3 test_wheel.py
```

The build uses the workspace Cargo.lock and a release build with source paths
trimmed. The standard-library build backend writes the wheel to `dist/`.
It includes the Python module, Wasm, distribution metadata, MIT license and
file hashes. Examples and tests stay in the checkout.

The build script also downloads the host's Wasmtime wheel to `dist/deps/`
on the first run. The version and wheel SHA-256 digests are pinned in
`pyproject.toml`. Keep both wheels together for offline installation on a
compatible host. Use a separate dependency directory per platform.

The test checks the wheel contents and digests, then installs both wheels
without an index or pip cache into a new virtual environment. It changes
directory and runs isolated Python against the installed package. It checks
Chinese labels, options, error recovery and the default map and SVG bytes
against the native and browser checksums for available city fixtures.

## Use the wheel

From the repository root, with a virtual environment active, install offline

```sh
python3 -m pip install --no-index --find-links bindings/python/dist/deps \
  bindings/python/dist/auto_metro_map-0.1.0-py3-none-any.whl
```

Run Python outside the binding source directory so the installed package is
imported. This example reads the repository's tiny network.

```python
import json
from pathlib import Path
from metro_map import layout, render

network = json.loads(Path("examples/tiny.json").read_bytes())
drawing = layout(network)
svg = render(drawing)
Path("tiny.svg").write_bytes(svg.encode("utf-8"))
```

`layout(network, options=None)` takes JSON-compatible dictionaries and returns
a map dictionary. The default style is `schematic`. Ordinary stops use dots by default. Choose ticks with `{"stop_marker": "tick"}` at layout time or `render(drawing, stop_marker="tick")`. Use
`{"style": "classic"}` for the original drawing or `{"style": "transit"}` for
the earlier typesetting. Call `render(drawing, style="schematic", dark=True)`
to change only the drawing of a saved map. Untagged saved maps use Classic. Use
`layout_bytes(network, options=None)` for the exact UTF-8 map JSON before
Python reformats numbers. `render(drawing, dark=True, text_size=0.5)` returns
SVG text and leaves the map untouched. The default theme is light.

Keep one station ID in the input even for a hub with nine or more tracks.
Each list in `drawing.get("station_groups", [])` holds indices into
`drawing["stations"]` for one station. Its markers share an ID, have one
label and are joined in order by entries in `drawing["links"]`. Combine
the markers’ `lines` to list all services. On a `hub_layout` failure the
exception's `station` and `directions` give the ID and approach count.

Catch `LayoutError` for a rejected network or layout. Its `code` is the engine
code (for example `duplicate_id`) or `None` for malformed input. Its
`hard_errors` dictionary carries rule counts for `invalid_layout` and is
empty otherwise. `RenderError` reports rejected drawing requests.
`EngineError` reports loading failures, traps or invalid buffers. All derive
from `MetroMapError`. Calls share compiled code and each gets fresh Wasm memory.
