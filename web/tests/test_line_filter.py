"""Exercise the native line filter on its standalone gallery page."""

import functools
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import tempfile
import threading
from types import SimpleNamespace
import unittest

from ui import Handler, chromium, run


WEB = Path(__file__).resolve().parents[1]


def browser():
    configured = os.environ.get("CHROMIUM")
    if configured:
        return configured
    cache = os.environ.get("PLAYWRIGHT_BROWSERS_PATH")
    if cache:
        for path in sorted(Path(cache).glob("chromium*/*/chrome-headless-shell"), reverse=True):
            if path.is_file() and os.access(path, os.X_OK):
                return str(path)
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if path := shutil.which(name):
            return path
    raise RuntimeError("Set CHROMIUM to an installed browser")


EXERCISE = """
const one = selector => document.querySelector(selector)
const all = selector => [...document.querySelectorAll(selector)]
function equal(description, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(description + ': ' + JSON.stringify(actual) + ' != ' + JSON.stringify(expected))
  }
}
if (!one('#filter input')) throw Error('The gallery did not mount a line filter')
const selected = () => all('#filter input:checked').map(input => Number(input.value))
async function press(selector, lines) {
  click(one(selector))
  await waitFor('selection ' + lines, () => String(selected()) === String(lines))
}
function visible(element) {
  if (!element.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return false
  if (element instanceof SVGPolylineElement) {
    // Horizontal polylines have a zero-height bounding box even with a stroke.
    const style = getComputedStyle(element)
    return element.getTotalLength() > 0 && style.stroke !== 'none' && parseFloat(style.strokeWidth) > 0
  }
  const box = element.getBoundingClientRect()
  return box.width > 0 && box.height > 0
}
function check(lines, tracks, stops) {
  equal('selection', selected(), lines)
  equal('track lanes', all('svg .track').map(group =>
    [...group.querySelectorAll('[data-line]')].map(lane => Number(lane.dataset.line))
  ), tracks)
  equal('station services', all('svg circle').map(s => [s.dataset.station, s.dataset.lines]), stops)
  equal('station labels', all('svg text').map(t => t.textContent).sort(), stops.map(([id]) => names[id]).sort())
  for (const lane of all('svg [data-line]')) {
    const badge = all('#filter label span')[lane.dataset.line]
    equal('lane color', getComputedStyle(lane).stroke, getComputedStyle(badge).backgroundColor)
  }
  equal('visible map elements', all('svg [data-line], svg circle, svg text').every(visible), true)
  equal('visible station count', visible(one('#filter output')), true)
  equal('station count', one('#filter output').textContent, stops.length + ' stations')
  equal('all lines restored', one('[data-all]').disabled, lines.length === all('#filter input').length)
  equal('empty message', visible(one('#empty')), lines.length === 0)
}
const names = {
  cliff: 'Cliff', pier: 'Pier', west: 'West End', market: 'Market', union: 'Union',
  bay: 'Bay', docks: 'Docks', north: 'North', south: 'South',
  park: 'Park', mill: 'Mill', hill: 'Hill',
}
const west = ['west', '2 1 0'], union = ['union', '0 2 1']
const initial = () => check([0, 1, 2], [[0], [1], [1, 0], [0], [1], [2]], [
  ['cliff', '0'], ['pier', '1'], west, ['market', '1'], union,
  ['bay', '0'], ['docks', '1'], ['north', '2'], ['south', '2'],
])
initial()
const shared = all('svg .track')[2].children
equal('shared lane order', shared[0].getBoundingClientRect().y < shared[1].getBoundingClientRect().y, true)
const market = one('[data-station="market"]').getBoundingClientRect()
equal('Market only marks the stopping lane',
  Math.abs(market.y + market.height / 2 - shared[0].getBoundingClientRect().y) < 1 &&
  market.bottom < shared[1].getBoundingClientRect().y, true)
await press('[data-only="0"]', [0])
// The express passes Market on the shared track without calling there.
check([0], [[0], [0], [0]], [['cliff', '0'], ['west', '0'], ['union', '0'], ['bay', '0']])
await press('input[value="1"]', [0, 1])
check([0, 1], [[0], [1], [1, 0], [0], [1]], [
  ['cliff', '0'], ['pier', '1'], ['west', '1 0'], ['market', '1'],
  ['union', '0 1'], ['bay', '0'], ['docks', '1'],
])
await press('input[value="0"]', [1])
check([1], [[1], [1], [1]], [
  ['pier', '1'], ['west', '1'], ['market', '1'], ['union', '1'], ['docks', '1'],
])
await press('[data-only="2"]', [2])
check([2], [[2]], [['west', '2'], ['union', '2'], ['north', '2'], ['south', '2']])
const loop = one('svg polyline')
const start = loop.getPointAtLength(0), end = loop.getPointAtLength(loop.getTotalLength())
equal('closed loop', [end.x, end.y], [start.x, start.y])
await press('input[value="2"]', [])
check([], [], [])
await press('[data-all]', [0, 1, 2])
initial()
await press('[data-only="2"]', [2])
await press('#switch-map', [0])
equal('new controls', all('#filter input').length, 1)
check([0], [[0]], [['park', '0'], ['mill', '0'], ['hill', '0']])
await press('input[value="0"]', [])
check([], [], [])
await press('#switch-map', [0, 1, 2])
initial()

const { filterMap } = await import('/src/widgets/line-filter.js')
const map = {
  lines: [{ id: 'C' }, { id: 'B' }, { id: 'A' }],
  tracks: [{ lines: [2, 1, 0], points: [[1, 1], [3, 1]] }],
  stations: [
    { id: 'skip', at: [0, 1], lines: [1] }, { id: 'a', at: [1, 1], lines: [2] },
    { id: 'a', at: [2, 1], lines: [0] }, { id: 'b', at: [3, 1], lines: [0, 2] },
  ],
  station_groups: [[1, 2]], links: [[0, 1], [2, 3]],
  labels: [{ station: 'b' }, { station: 'skip' }, { station: 'a' }],
}
const before = structuredClone(map)
const view = filterMap(map, [0, 2])
equal('original indices', view.lines, before.lines)
equal('lane order', view.tracks[0].lines, [2, 0])
equal('service order', view.stations[2].lines, [0, 2])
equal('split station counts once', view.stationCount, 2)
equal('marker references', [view.station_groups, view.links], [[[0, 1]], [[1, 2]]])
equal('labels by stop ID', filterMap(map, [0]).labels, [{ station: 'b' }, { station: 'a' }])
equal('source map', map, before)
return 'passed'
"""


class LineFilterTest(unittest.TestCase):
    def test_gallery(self):
        args = SimpleNamespace(width=1280, height=800, print=False, timeout=40)
        handler = functools.partial(Handler, directory=WEB)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/line-filter.html"
                with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, chromium(browser(), profile) as pipe:
                    self.assertEqual(run(pipe, url, EXERCISE, args), "passed")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
