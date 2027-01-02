# auto-metro-map

Run the commands below in `web/` with Node.js 22.13 or newer and a Rust
toolchain that has the `wasm32-unknown-unknown` target installed.

```sh
npm ci
npm run dev
```

Both development and production builds compile the workspace's Wasm crate
and copy its binary to `src/metro.wasm`. Re-run `npm run wasm` after changing
Rust code. The binary is ignored by Git.

```sh
npm test
npm run test:wasm
npm run build
node --test tests/bundle.mjs
npm run preview
```

The build includes type checking. Serve the entire `dist/` directory over
HTTP. Its URLs are relative so it also works under a repository subdirectory.
Vite bundles Chengdu, London, Vienna and Tiny, the first three with
their prepared routes. Only the selected example is fetched. Choosing a paper
shape runs the route search instead. A file opened on the page goes straight
to the worker.

## Using the map

Drag with one finger to pan. Pinch or scroll to zoom. Double-tap or press
0 to fit the drawing. With the map focused, use the arrow keys and + or −.
Tap a name or platform to see which lines stop there.

A station with more than eight track approaches uses a chain of connected
circles with a single name. Tap any circle to see all services. For maps
with these groups, edit the original network file and reopen it. The
in-place editor explains this when you choose **Add a line**.

Choose **Add a line** to work on the diagram. Each tap selects a station
or pins a new stop. Dashes connect the selections while the worker routes
the line. Confirm accepts the solid preview. Undo removes the last stop
during editing and the last added line afterwards. Switching networks or
reloading clears the edits. SVG and PNG export the full current view,
including confirmed lines, regardless of pan and zoom.

Use **Paper** in **Map settings** to fit the diagram to a portrait poster,
phone, square or landscape page. SVG and PNG use the fitted diagram's
dimensions when that view is selected. The setting shows the closest
ratio when the network cannot fill the requested page.

The worker sends spacing, text size and language to the layout engine.
If the default 60% spacing cannot be routed it retries at 50% and returns
that value to the slider. The light and dark themes come from the SVG
renderer. Both geography and diagram use its original SVG. Only the
transition uses a canvas, and reduced motion switches views immediately.
New stops without geographic coordinates keep their diagram positions.

The city examples use [OpenStreetMap data under the ODbL](https://www.openstreetmap.org/copyright).
The Pages workflow builds on pushes to main. Select GitHub Actions as
the Pages source in the repository settings before the first deployment.
