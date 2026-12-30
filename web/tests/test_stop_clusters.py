"""Check screen-space grouping and the standalone stop picker in Chromium."""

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
            for path in sorted(Path(cache).glob(f"chromium*/**/{name}"), reverse=True):
                if path.is_file() and os.access(path, os.X_OK):
                    return str(path)
    raise RuntimeError("No installed Chromium found")


SCRIPT = """
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': got ' + JSON.stringify(actual) + ', expected ' + JSON.stringify(expected))
  }
}
const { clusterStops } = await import('/src/widgets/stop-clusters.js')
const stop = (id, x, y = 0) => ({ id, x, y })
const memberIds = groups => groups.map(group => group.members.map(member => member.id))
function check(stops, radius, expected, diameter = 2 * radius) {
  const before = structuredClone(stops)
  const { groups, byId } = clusterStops(stops, radius, diameter)
  const actual = memberIds(groups)
  equal('membership and order', actual, expected)
  equal('unchanged source', stops, before)
  equal('each stop exactly once', actual.flat().sort(), stops.map(p => p.id).sort())
  equal('map size', byId.size, stops.length)
  for (const group of groups) {
    for (const point of group.members) {
      equal('reverse lookup ' + point.id, byId.get(point.id) === group, true)
      equal('within radius', Math.hypot(point.x - group.x, point.y - group.y) <= radius, true)
      for (const other of group.members) {
        equal('diameter', Math.hypot(point.x - other.x, point.y - other.y) <= diameter, true)
      }
    }
  }
}
const boundary = [stop('a', 0), stop('b', 3, 4), stop('c', 3, 4.001)]
check(boundary, 5, [['a', 'b'], ['c']])
check(boundary, 4, [['a'], ['b', 'c']])
const stack = [stop('z', -3), stop('a', -3), stop('b', -3)]
check(stack, 5, [['a', 'b', 'z']])
check(stack, 0, [['a', 'b', 'z']])
// b's cell is searched first. The tie for c goes to a, but d is nearer b.
const tie = [stop('b', -4), stop('d', -1), stop('a', 4), stop('c', 0)]
check(tie, 5, [['a', 'c'], ['b', 'd']])
check(tie.slice().reverse(), 5, [['a', 'c'], ['b', 'd']])
const span = [stop('a', 0), stop('b', -5), stop('c', 5)]
check(span, 5, [['a', 'b', 'c']])
check(span, 5, [['a', 'b'], ['c']], 9)
const chain = Array.from({ length: 30 }, (_, i) => stop(String(100 + i), i * 2))
const triples = Array.from({ length: 10 }, (_, i) => chain.slice(i * 3, i * 3 + 3).map(p => p.id))
check(chain, 5, triples)
check([...chain.filter((_, i) => i % 2), ...chain.filter((_, i) => !(i % 2))], 5, triples)
check([], 5, [])

const one = selector => document.querySelector(selector)
const all = selector => [...document.querySelectorAll(selector)]
const layer = one('#markers')
const markers = () => all('#markers [data-cluster]')
const marker = id => one('[data-cluster="' + id + '"]')
const options = () => all('.stop-picker button')
const selected = []
layer.addEventListener('station-select', e => selected.push(e.detail.stationId))
const network = [
  'a01 a02', 'a03', 'a04', 'a05 a06 b04', 'a07', 'a08', 'a09', 'a10', 'a11',
  'b01 b02', 'b03', 'b05', 'b06', 'b07', 'c01', 'c02 c03', 'c04', 'c05 c06', 'c07',
]
const stations = network.join(' ').split(' ').sort()
function inspect(groups) {
  const counts = groups.map(group => group.split(' ')).map(ids => [ids[0], ids.length])
  equal('visible counts', markers().map(m => [m.dataset.cluster, Number(m.textContent)]), counts)
  const total = counts.reduce((sum, [, n]) => sum + n, 0)
  equal('totals', one('#totals').textContent, total + ' stations · ' + groups.length + ' markers')
  equal('empty message', one('#empty').checkVisibility(), !total)
  equal('no stale picker', options().length, 0)
  for (const node of markers()) {
    const rect = node.getBoundingClientRect()
    const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)
    equal('clickable ' + node.dataset.cluster, hit === node && node.tabIndex === 0, true)
  }
}
async function expand(id) {
  const trigger = marker(id)
  click(trigger)
  await waitFor('expanded ' + id, () => trigger.getAttribute('aria-expanded') === 'true')
  equal('focus enters picker', document.activeElement === options()[0], true)
  return options().map(item => item.dataset.stationId)
}
function escape(trigger) {
  const event = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })
  document.activeElement.dispatchEvent(event)
  equal('Escape handled', event.defaultPrevented, true)
  equal('collapsed', trigger.getAttribute('aria-expanded'), 'false')
  equal('picker removed', options().length, 0)
  equal('focus returns to marker', document.activeElement === trigger, true)
}
async function zoom(direction, percent) {
  click(one('#' + direction))
  await waitFor('zoom to ' + percent, () => one('#zoom').value === percent + '%')
}
async function toggle(line, checked) {
  const input = one('input[value="' + line + '"]')
  click(input)
  await waitFor('toggle line ' + line, () => input.checked === checked)
}

await waitFor('station markers', () => markers().length)
inspect(network)
const seen = []
for (const [index, trigger] of markers().entries()) {
  const id = trigger.dataset.cluster
  if (!trigger.hasAttribute('aria-expanded')) {
    seen.push(id)
    continue
  }
  const actual = await expand(id)
  equal('expanded members', actual.join(' '), network[index])
  seen.push(...actual)
  escape(trigger)
}
equal('every station selectable exactly once', seen.sort(), stations)
equal('Escape never selects', selected, [])
await expand('a05')
equal('names in ID order', options().map(item => item.textContent), ['Old Town', 'Market', 'North Gate'])
click(options()[2])
await waitFor('selection', () => selected.length)
equal('original ID', selected, ['b04'])
equal('visible selection', one('#selection').value, 'North Gate')
equal('selection restores focus', document.activeElement === marker('a05'), true)
equal('selected group', one('[aria-current]').dataset.cluster, 'a05')

await zoom('in', 150)
inspect(stations)
equal('selection follows split', one('[aria-current]').dataset.cluster, 'b04')
const gap = marker('a06').getBoundingClientRect().x - marker('a05').getBoundingClientRect().x
equal('26 map units at 150% are 39 CSS pixels', Math.abs(gap - 39) < .1, true)

// Change only the CSS size, leaving the zoom level and the SVG coordinates alone.
marker('b04').focus()
one('#map').style.width = '800px'
await waitFor('narrower map merges stops', () => !marker('b04'))
inspect(network)
equal('focus follows merged station', document.activeElement === marker('a05'), true)
await expand('a05')
options()[2].focus()
one('#map').style.removeProperty('width')
await waitFor('wider map splits stops', () => marker('b04'))
inspect(stations)
equal('focus follows picker item after split', document.activeElement === marker('b04'), true)

click(marker('a06'))
await waitFor('direct selection', () => selected.length === 2)
equal('single station', selected, ['b04', 'a06'])
await zoom('out', 100)
inspect(network)
equal('selection follows merge', one('[aria-current]').dataset.cluster, 'a05')
await zoom('out', 60)
inspect([
  'a01 a02', 'a03', 'a04', 'a05 a06 b04', 'a07', 'a08 a09', 'a10', 'a11',
  'b01 b02', 'b03', 'b05', 'b06 b07', 'c01', 'c02 c03', 'c04', 'c05 c06 c07',
])
await zoom('in', 100)
await expand('a05')
await toggle('A', false)
equal('hidden selection cleared', one('#selection').value, 'No station selected')
equal('no stale highlight', one('[aria-current]'), null)
equal('filtered members', await expand('a05'), ['a05', 'b04'])
escape(marker('a05'))
await toggle('B', false)
inspect(['a09', 'b06', 'c01', 'c02 c03', 'c04', 'c05 c06', 'c07'])
await expand('c02')
await toggle('C', false)
inspect([])
await toggle('C', true)
await toggle('A', true)
await toggle('B', true)
inspect(network)
return 'Stop clusters passed'
"""


def main():
    args = SimpleNamespace(width=1280, height=800, print=False, timeout=35)
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(ui.Handler, directory=WEB)) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/gallery/stop-clusters.html"
            with TemporaryDirectory(dir=WEB.parent) as profile, ui.chromium(browser(), profile) as pipe:
                print(ui.run(pipe, url, SCRIPT, args))
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
