"""Drive the standalone embed example with the same Chromium pipe as the UI tests."""

from functools import partial
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from types import SimpleNamespace

import ui


WEB = Path(__file__).resolve().parents[1]


def browser():
    if configured := os.environ.get("CHROMIUM"):
        return configured
    if cache := os.environ.get("PLAYWRIGHT_BROWSERS_PATH"):
        for name in ("chrome-headless-shell", "headless_shell", "Chromium", "chrome"):
            for candidate in Path(cache).glob(f"chromium*/**/{name}"):
                if candidate.is_file() and os.access(candidate, os.X_OK):
                    return str(candidate)
    raise SystemExit("No local Chromium found. Set CHROMIUM or PLAYWRIGHT_BROWSERS_PATH.")


SCRIPT = r"""
function check(condition, message) {
  if (!condition) throw Error(message)
}
function equal(actual, expected, message) {
  check(JSON.stringify(actual) === JSON.stringify(expected),
    message + ': got ' + JSON.stringify(actual) + ', expected ' + JSON.stringify(expected))
}
function visible(node) {
  return node?.checkVisibility({ visibilityProperty: true, opacityProperty: true }) &&
    node.getBoundingClientRect().width > 0 && node.getBoundingClientRect().height > 0
}
const all = (host, selector) => [...host.shadowRoot.querySelectorAll(selector)]
const markers = host => all(host, 'circle')
const source = host => host.shadowRoot.querySelector('small')
const output = host => host.parentElement.querySelector('output').textContent
const maps = [...document.querySelectorAll('auto-metro-map')]
check(maps.length === 2, 'Expected two embedded maps in the gallery')
const [first, second] = maps
check(first.shadowRoot && second.shadowRoot && first.shadowRoot !== second.shadowRoot, 'Separate shadow trees')
check(!document.querySelector('auto-metro-map svg'), 'No light DOM drawing')
const original = structuredClone(first.map)
check(original.stations.length > 1 && original.tracks.some(t => t.lines.length > 1),
  'Exercise a shared track and multiple stops')
check(original.attribution && second.map.attribution && original.attribution !== second.map.attribution,
  'Use two different map sources')

function inspect(host, map) {
  const svg = host.shadowRoot.querySelector('svg')
  check(visible(svg) && svg.getAttribute('aria-label') === map.name, 'Visible named map')
  check(visible(source(host)), 'Visible attribution')
  equal(source(host).textContent, map.attribution, 'Source')
  const stops = markers(host)
  equal(stops.map(node => node.dataset.stationId), map.stations.map(s => s.id), 'Station IDs')
  const names = all(host, 'text')
  equal(names.map(node => node.textContent), map.labels.map(label => label.text.join('')), 'Label rows')
  const box = svg.getBoundingClientRect()
  for (const node of [...stops, ...names]) {
    const rect = node.getBoundingClientRect()
    check(visible(node) && rect.left >= box.left - 1 && rect.right <= box.right + 1 &&
      rect.top >= box.top - 1 && rect.bottom <= box.bottom + 1, 'Unclipped ' + node.outerHTML)
    check(getComputedStyle(node).fill !== 'rgb(255, 0, 255)', 'Host fill leaked into map')
  }
  const lanes = all(host, 'polyline[data-line]')
  equal(lanes.map(l => Number(l.dataset.line)), map.tracks.flatMap(t => t.lines), 'Track services')
  // Use a single-service stretch as the scale reference, independent of the
  // host size and of the SVG units chosen by the renderer.
  const [a, b] = map.tracks[0].points
  const line = lanes[0].points
  const scale = Math.hypot(line[1].x - line[0].x, line[1].y - line[0].y) / Math.hypot(b[0] - a[0], b[1] - a[1])
  for (const [i, { at: [x, y] }] of map.stations.entries()) {
    const dx = stops[i].cx.baseVal.value - line[0].x
    const dy = stops[i].cy.baseVal.value - line[0].y
    check(Math.abs(dx / scale - (x - a[0])) < .001 && Math.abs(dy / scale - (y - a[1])) < .001,
      'Station in its original grid position')
  }
  for (const lane of lanes) {
    const style = getComputedStyle(lane)
    check(lane.getTotalLength() > 0 && parseFloat(style.strokeWidth) > 0, 'Visible track')
    const hex = map.lines[lane.dataset.line].color
    const rgb = hex.slice(1).match(/../g).map(pair => parseInt(pair, 16))
    equal(style.stroke, 'rgb(' + rgb.join(', ') + ')', 'Track color')
  }
}
for (const host of maps) inspect(host, host.map)
const lanes = all(first, 'polyline[data-line]')
const shared = original.tracks.findIndex(t => t.lines.length > 1)
const offset = original.tracks.slice(0, shared).flatMap(t => t.lines).length
check(lanes[offset].getBoundingClientRect().top < lanes[offset + 1].getBoundingClientRect().top,
  'Separate lanes in service order on the eastbound shared track')
const probe = document.createElementNS('http://www.w3.org/2000/svg', 'circle')
document.body.append(probe)
equal(getComputedStyle(probe).fill, 'rgb(255, 0, 255)', 'Conflicting page rule is active outside both maps')
probe.remove()

let local = 0
const page = []
for (const host of maps) {
  host.addEventListener('station-select', () => local++)
}
document.addEventListener('station-select', event => page.push(event))
async function select(host, target, id) {
  const count = local
  click(target)
  await waitFor('station ' + id, () => local > count)
  equal(local, count + 1, 'One event per click')
  equal(page.length, local, 'Event delivered once to the page')
  const event = page.at(-1)
  check(event.target === host && event.bubbles && event.composed, 'Selection from the right map')
  equal(event.detail.stationId, id, 'Selected station')
  equal(output(host), id, 'Host received station ID')
}
const idle = output(second)
await select(first, markers(first)[0], original.stations[0].id)
equal(output(second), idle, 'Selection stays local')
await select(second, markers(second)[1], second.map.stations[1].id)
const sibling = second.shadowRoot.querySelector('svg')
const width = sibling.getBoundingClientRect().width
const before = markers(first)[0].getBoundingClientRect()
first.style.width = '300px'
first.style.height = '210px'
await waitFor('smaller drawing', () => markers(first)[0].getBoundingClientRect().width < before.width)
inspect(first, original)
equal(sibling.getBoundingClientRect().width, width, 'Sibling did not resize')
await select(first, markers(first)[1], original.stations[1].id)
first.style.removeProperty('width')
first.style.removeProperty('height')

const parent = first.parentElement
const next = first.nextSibling
function activate(node) {
  node.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  node.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
}
for (let i = 0; i < 2; i++) {
  const stop = markers(first)[0]
  const count = local
  first.remove()
  activate(stop)
  equal(local, count, 'Detached component stopped handling pointer and keyboard events')
  parent.insertBefore(first, next)
  inspect(first, original)
  await select(first, markers(first)[0], original.stations[0].id)
}
equal(first.map, original, 'Rendering leaves the local data intact')

const oldStop = markers(first)[0]
const literal = '<tspan id="injected">Gate & Wharf</tspan>'
const replacement = {
  name: 'North Shore', attribution: 'Local <b>survey</b>',
  lines: [{ id: 'A', short: 'A', name: 'Arc', color: '#316389', mode: 'metro' }],
  tracks: [{ points: [[-7, -3], [-2, -3], [0, -1]], lines: [0] }],
  stations: [
    { id: 'gate', at: [-7, -3], lines: [0] },
    { id: 'wharf', at: [0, -1], lines: [0] },
    { id: 'wharf', at: [0, 0], lines: [0] },
  ],
  labels: [
    { station: 'gate', text: [literal], at: [-7, -3.6], angle: 0, anchor: 'start' },
    { station: 'wharf', text: ['Wharf', '码头'], at: [1, 0], angle: -30, anchor: 'start', bilingual: true },
  ],
  station_groups: [[1, 2]], links: [[0, 1]],
}
first.map = replacement
inspect(first, replacement)
check(!oldStop.isConnected && !first.shadowRoot.querySelector('#injected, b'), 'No old marker or parsed markup')
const count = local
activate(oldStop)
equal(local, count, 'Stale markers cannot select')
const label = all(first, 'text')[1]
equal([...label.querySelectorAll('tspan')].map(t => t.textContent), ['Wharf', '码头'], 'Multiline station')
await select(first, label.querySelector('tspan'), 'wharf')
await select(first, markers(first)[2], 'wharf')
markers(first)[0].focus()
first.shadowRoot.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
equal(page.length, count + 3, 'Single keyboard selection')
equal(output(first), 'gate', 'Keyboard selected focused stop')

for (const corrupt of [
  m => { m.tracks[0].lines = [m.lines.length] },
  m => { m.stations[0].lines = [-1] },
  m => { m.stations[0].lines = ['0'] },
  m => { m.lines.push(null); m.stations[0].lines = [1] },
  m => { m.labels[0].station = 'missing' },
  m => { m.links = [[0, 1.5]] },
  m => { m.station_groups = [[1, 9]] },
]) {
  const bad = structuredClone(replacement)
  corrupt(bad)
  first.map = bad
  const error = first.shadowRoot.querySelector('[role="alert"]')
  check(visible(error) && error.textContent.trim(), 'Show invalid references as a visible error')
  check(!first.shadowRoot.querySelector('svg, circle, small'), 'No stale map on error')
  first.map = replacement
  inspect(first, replacement)
  check(!first.shadowRoot.querySelector('[role="alert"]'), 'Clear the error on recovery')
}
check(second.shadowRoot.querySelector('svg') === sibling, 'Second instance kept its drawing')
await select(second, markers(second)[0], second.map.stations[0].id)

// An embedding page may supply data before attaching the element in a hidden tab.
first.remove()
first.map = original
first.hidden = true
parent.insertBefore(first, next)
first.hidden = false
await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))
inspect(first, original)
const other = second.map
click(document.querySelector('button'))
await waitFor('gallery swap', () => first.map === other && second.map === original)
inspect(first, other)
inspect(second, original)
equal(output(first), idle, 'Swapping clears the previous station ID')
await select(first, markers(first)[0], other.stations[0].id)
return 'Embed map passed'
"""


def main():
    args = SimpleNamespace(width=1280, height=900, timeout=40, print=False)
    handler = partial(ui.Handler, directory=WEB)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/gallery/embed-map.html"
            with TemporaryDirectory(dir=WEB.parent) as profile, ui.chromium(browser(), profile) as pipe:
                print(ui.run(pipe, url, SCRIPT, args))
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, TimeoutError) as error:
        raise SystemExit(f"Embed map failed: {error}") from None
