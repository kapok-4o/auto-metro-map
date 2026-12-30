"""Check the station index and its standalone SVG gallery in Chromium."""

from functools import partial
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
    if configured := os.environ.get("CHROMIUM"):
        return configured
    if cache := os.environ.get("PLAYWRIGHT_BROWSERS_PATH"):
        for name in ("chrome-headless-shell", "headless_shell", "Chromium", "chrome", "Google Chrome for Testing"):
            for path in Path(cache).glob(f"chromium*/**/{name}"):
                if path.is_file() and os.access(path, os.X_OK):
                    return str(path)
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if path := shutil.which(name):
            return path
    raise RuntimeError("No installed Chromium found")


SCRIPT = """
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': expected ' + JSON.stringify(expected) + ', got ' + JSON.stringify(actual))
  }
}
const root = document.querySelector('[data-station-index]')
if (!root) throw Error('The gallery must mount the station index')
const { buildStationIndex } = await import('/src/widgets/station-index.js')

// A negative viewBox and non-zero grid origin give x in [-10, 30], y in [-6, 18].
const box = { x: -100, y: -60, width: 800, height: 480, origin: [-5, -3], cell: 20 }
const points = [
  [-10, -6], [-0.001, 1.999], [0, 1.999], [-0.001, 2], [0, 2],
  [30, -6], [-10, 18], [30, 18], [30, 10], [10, 18],
  [-10.001, 0], [0, -6.001], [30.001, 10], [10, 18.001],
]
const stations = points.map((at, i) => ({ id: String(i), name: 'Park', at }))
const index = buildStationIndex({ box, stations, columns: 4, rows: 3 })
equal('boundary ownership', index.entries.map(s => s.code),
  ['A1', 'A1', 'B1', 'A2', 'B2', 'D1', 'A3', 'D3', 'D3', 'C3', null, null, null, null])
equal('all cells', index.cells.size, 12)
equal('empty cell', index.cells.get('C1').stations, [])
equal('same name, separate IDs', index.cells.get('A1').stations.map(s => s.id), ['0', '1'])
equal('outside only', index.outside.map(s => s.id), ['10', '11', '12', '13'])
const wide = buildStationIndex({ box, stations, columns: 53, rows: 1 })
equal('column rollover', [...wide.cells.keys()].slice(25, 28), ['Z1', 'AA1', 'AB1'])
equal('rightmost station', wide.entries[7].code, 'BA1')
// Repeating fractions can round down when multiplied back into column numbers.
const edges = Array.from({ length: 27 }, (_, i) => ({ at: [-10 + i * 40 / 27, -6 + i * 24 / 27] }))
const diagonal = buildStationIndex({ box, stations: edges, columns: 27, rows: 27 })
equal('fractional grid crossings', diagonal.entries.map(s => s.code),
  [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ', 'AA'].map((col, i) => col + (i + 1)))
const small = buildStationIndex({
  box: { x: -8, y: -8, width: 12, height: 12 }, columns: 3, rows: 3,
  stations: [{ at: [0.1, 0.1] }, { at: [0.100001, 0.1] }],
})
equal('closed outer edge at default scale', small.entries.map(s => s.code), ['C3', null])

const all = selector => [...root.querySelectorAll(selector)]
const one = selector => root.querySelector(selector)
const map = one('svg')
const cell = code => one('rect[data-cell-code="' + code + '"]')
const row = id => one('.si-list [data-station-id="' + id + '"]')
const marker = id => one('circle[data-station-id="' + id + '"]')
const ids = selector => all(selector).map(s => s.dataset.stationId).sort()
const members = () => ids('.si-members button')
const selected = () => one('rect.is-selected')?.dataset.cellCode
const labels = () => all('.si-list button').map(b => b.innerText)
async function press(target, ready, label) {
  target.scrollIntoView({ block: 'nearest' })
  click(target)
  await waitFor(label, ready)
}
function change(name, value) {
  const input = one('[name="' + name + '"]')
  input.value = value
  input.dispatchEvent(new Event('input', { bubbles: true }))
  input.dispatchEvent(new Event('change', { bubbles: true }))
}
function aligned(id, code) {
  const point = marker(id).getBoundingClientRect()
  const rect = cell(code).getBoundingClientRect()
  const x = point.left + point.width / 2, y = point.top + point.height / 2
  equal('marker within ' + code, x >= rect.left - 0.01 && x <= rect.right + 0.01 &&
    y >= rect.top - 0.01 && y <= rect.bottom + 0.01, true)
}
equal('initial overlay', all('svg rect[data-cell-code]').length, 12)
equal('visible grid code', all('svg text').some(t => t.textContent === 'C2'), true)
equal('visible base map', getComputedStyle(cell('C2')).fill, 'rgba(0, 0, 0, 0)')
equal('outside section', ids('.si-outside button'), ['island'])
equal('no outside marker', marker('island'), null)
equal('duplicate names', labels().filter(text => text.includes('公园')).length, 2)
equal('duplicate codes', [row('west-park'), row('east-park')].map(b => b.querySelector('b').innerText),
  ['A1', 'D3'])
await press(row('east-park'), () => selected() === 'D3', 'second park')
equal('correct marker', ids('circle.is-selected'), ['east-park'])
await press(marker('hub'), () => selected() === 'C2', 'station at a corner')
equal('station list follows map', row('hub').getAttribute('aria-pressed'), 'true')
equal('C2 stations', members(), ['east-yard', 'hub', 'market'])
await press(cell('D2'), () => selected() === 'D2', 'empty cell')
equal('empty result', members(), [])
equal('no stale marker', ids('circle.is-member'), [])
await press(cell('A1'), () => selected() === 'A1', 'map to station list')
equal('A1 stations', members(), ['west', 'west-park'])
equal('A1 highlights', ids('circle.is-member'), members())
await press(one('.si-outside button'), () => members().includes('island'), 'outside selection')
equal('outside has no cell', selected(), undefined)
await press(row('east'), () => selected() === 'D3', 'right edge')
change('columns', 27)
equal('selected station follows new columns', selected(), 'AA3')
equal('AA label', row('east').querySelector('b').innerText, 'AA3')
change('rows', 6)
equal('new grid', all('rect[data-cell-code]').length, 162)
equal('selected station follows new rows', selected(), 'AA5')
aligned('east', 'AA5')
equal('AA5 only contains the edge station', members(), ['east'])
const picker = one('select')
picker.value = 'AA3'
picker.dispatchEvent(new Event('change'))
equal('lookup empty AA cell', selected(), 'AA3')
equal('previous station cleared', members(), [])
picker.value = 'AA5'
picker.dispatchEvent(new Event('change'))
equal('reverse lookup in AA', members(), ['east'])
await press(one('.si-members button'), () => marker('east').classList.contains('is-selected'), 'member to map')
change('columns', 0)
equal('invalid count keeps the last grid', selected(), 'AA5')
change('columns', 4)
change('rows', 3)
await press(row('market'), () => selected() === 'C2', 'restored grid')

const before = labels()
const start = marker('market').getBoundingClientRect()
await press(one('[data-zoom="in"]'), () => marker('market').getBoundingClientRect().width > start.width,
  'zoom actually enlarged the drawing')
const zoomed = marker('market').getBoundingClientRect()
const drag = (type, x, y) => map.dispatchEvent(new PointerEvent(type, {
  bubbles: true, pointerId: 1, pointerType: 'mouse', isPrimary: true, clientX: x, clientY: y,
}))
drag('pointerdown', 300, 350)
drag('pointermove', 253, 322)
drag('pointerup', 253, 322)
const moved = marker('market').getBoundingClientRect()
equal('pan in screen pixels', [Math.round(moved.left - zoomed.left), Math.round(moved.top - zoomed.top)], [-47, -28])
equal('stable codes', labels(), before)
equal('stable cell', selected(), 'C2')
aligned('market', 'C2')
change('columns', 27)
equal('reindex while zoomed', selected(), 'N2')
aligned('market', 'N2')
change('columns', 4)
equal('restored codes while zoomed', labels(), before)
await press(cell('B2'), () => selected() === 'B2', 'click after pan and zoom')
equal('B2 stations', members(), ['bridge', 'theatre'])
change('rows', 6)
// B2 now covers [0, 10) × [-2, 2). Hall sits exactly at its upper left.
equal('recount the selected cell', [selected(), members()], ['B2', ['hall']])
change('rows', 3)
equal('repopulate the selected cell', members(), ['bridge', 'theatre'])
await press(row('east'), () => selected() === 'D3', 'locate offscreen station')
const edge = marker('east').getBoundingClientRect()
const frame = map.getBoundingClientRect()
equal('located in viewport', edge.left >= frame.left && edge.right <= frame.right, true)
await press(one('[data-zoom="reset"]'), () => marker('market').getBoundingClientRect().width === start.width,
  'fit full map')
equal('unchanged after reset', labels(), before)
const center = rect => [rect.left + rect.width / 2, rect.top + rect.height / 2]
const bridge = marker('bridge').getBoundingClientRect()
const [clientX, clientY] = center(bridge)
map.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, clientX, clientY }))
const enlarged = marker('bridge').getBoundingClientRect()
const [newX, newY] = center(enlarged)
equal('wheel zoom anchored under pointer', enlarged.width > bridge.width &&
  Math.hypot(newX - clientX, newY - clientY) < 1, true)
equal('stable after wheel zoom', labels(), before)
return 'ok'
"""


class StationIndexTest(unittest.TestCase):
    def test_station_index(self):
        args = SimpleNamespace(width=1280, height=900, timeout=40, print=False)
        with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=WEB)) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/station-index.html"
                with tempfile.TemporaryDirectory(prefix="metro-index-") as profile, chromium(browser(), profile) as pipe:
                    self.assertEqual(run(pipe, url, SCRIPT, args), "ok")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
