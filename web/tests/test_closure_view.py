"""Check section closures against hand-traced routes in the gallery and a second network."""

import functools
from http.server import ThreadingHTTPServer
from pathlib import Path
import tempfile
import threading
from types import SimpleNamespace

import ui
from test_wipe_view import browser


WEB = Path(__file__).resolve().parents[1]

SCRIPT = """
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': got ' + JSON.stringify(actual) + ', expected ' + JSON.stringify(expected))
  }
}
const root = document.querySelector('#closures')
if (!root?.querySelector('svg')) throw Error('The gallery must mount the closure preview')
const one = selector => root.querySelector(selector)
const all = selector => [...root.querySelectorAll(selector)]
const control = name => one('[name="' + name + '"]')
const options = name => [...control(name).options].map(option => option.text)
const suspended = () => all('.suspensions li').map(li => li.innerText.trim())
const visible = element => element.checkVisibility({ visibilityProperty: true, opacityProperty: true })
function select(name, text) {
  const field = control(name)
  field.selectedIndex = options(name).indexOf(text)
  if (!field.value) throw Error('Missing ' + name + ' option: ' + text)
  field.dispatchEvent(new Event('change', { bubbles: true }))
}
async function press(name, changed) {
  const button = control(name)
  if (button.disabled) throw Error(name + ' should be enabled')
  button.scrollIntoView({ block: 'nearest' })
  click(button)
  await waitFor(name, changed)
}
async function close(line, section) {
  select('line', line)
  select('section', section)
  const n = suspended().length
  await press('suspend', () => suspended().length === n + 1)
  equal('closure description', suspended()[n].includes(line) && suspended()[n].includes(section), true)
  equal('cannot suspend twice', control('suspend').disabled, true)
}
const stations = ['arts', 'bay', 'court', 'hill', 'lake', 'mill', 'park', 'pier', 'union', 'west']
function check(expected, count, origin = 'west') {
  equal('active suspensions', suspended().length, count)
  equal('undo disabled', control('undo').disabled, count === 0)
  equal('clear disabled', control('clear').disabled, count === 0)
  equal('origin', control('origin').value, origin)
  equal('reachable count', one('output').textContent, expected.length + ' / 10 reachable')
  const lanes = all('svg [data-line]')
  equal('keep all services drawn', lanes.filter(visible).length, 11)
  equal('dashed lanes', lanes.filter(lane => getComputedStyle(lane).strokeDasharray !== 'none').length, count)
  equal('suspended services', all('svg [data-closed="true"]').length, count)
  equal('walking link visibility', visible(one('svg [data-walk]')), control('walking').checked)
  for (const region of ['svg', '.stations']) {
    const marks = all(region + ' [data-station]')
    equal(region + ' station inventory', marks.map(m => m.dataset.station).sort(), stations)
    for (const mark of marks) {
      const id = mark.dataset.station
      const status = id === origin ? 'Origin' : expected.includes(id) ? 'Reachable' : 'Unreachable'
      equal(region + ' ' + id, mark.dataset.status, status)
      equal('visible ' + id, visible(mark), true)
      if (region === 'svg') {
        equal('marker and label', visible(mark.querySelector('circle')) && visible(mark.querySelector('text')), true)
        equal('cross at ' + id, visible(mark.querySelector('path')), status === 'Unreachable')
      } else {
        equal('list status ' + id, mark.innerText.includes(status), true)
      }
    }
  }
}
equal('simulation scope', document.body.innerText.toLowerCase().includes('connectivity only'), true)
equal('adjacent sections', options('section'), ['West – Mill', 'Mill – Union'])
check(stations, 0)
await close('Harbour', 'Mill – Union')
check(stations, 1)  // Ridge still runs on this track.
equal('only Harbour suspended', one('svg [data-closed="true"]').dataset.line, 'harbour')
const shared = one('svg [data-closed="true"]').getBoundingClientRect()
const other = all('svg [data-line="ridge"]').map(lane => lane.getBoundingClientRect())
equal('shared lanes are distinct', other.some(r => r.x === shared.x && r.width === shared.width && r.y !== shared.y), true)
await close('Ridge', 'Mill – Union')
check(['west', 'mill', 'hill'], 2)
select('origin', 'Pier')
check(['union', 'park', 'arts', 'bay', 'pier', 'lake', 'court'], 2, 'pier')
await press('undo', () => suspended().length === 1)
check(stations, 1, 'pier')
equal('last closure undone', one('svg [data-closed="true"]').dataset.line, 'harbour')
await press('clear', () => suspended().length === 0)
select('origin', 'West')
check(stations, 0)

// One cut leaves the long way around. A second cuts Union off from the loop.
await close('Circle', 'Union – Park')
check(stations, 1)
await close('Circle', 'Court – Union')
check(['west', 'mill', 'hill', 'union'], 2)
await press('walking', () => control('walking').checked)
check(stations, 2)  // Hill to Park, then around the loop to Court.
await press('walking', () => !control('walking').checked)
check(['west', 'mill', 'hill', 'union'], 2)
await press('clear', () => suspended().length === 0)
check(stations, 0)

const { reachableStations, mountClosureView } = await import('/src/widgets/closure-view.js')
const network = {
  name: 'Valley',
  stations: ['a', 'b', 'c', 'd', 'e'].map((id, lon) => ({ id, name: id, lon, lat: 0 })),
  lines: [
    { id: 'local', name: 'Local', color: '#107549', paths: [['a', 'b', 'c'], ['d', 'c', 'b', 'b'], ['e']] },
    { id: 'express', name: 'Express', color: '#125498', paths: [['b', 'a']] },
  ],
  links: [['e', 'd'], ['e', 'a']],
}
const cuts = [{ line: 'local', from: 'b', to: 'a' }]
const before = structuredClone(network)
function trace(origin, expected, walking = false) {
  equal('reachable from ' + origin, [...reachableStations(network, origin, cuts, walking)].sort(), expected)
}
trace('a', ['a', 'b', 'c', 'd'])
cuts.push({ line: 'local', from: 'b', to: 'c' })
trace('a', ['a', 'b'])
trace('d', ['c', 'd'])
trace('a', ['a', 'b', 'c', 'd', 'e'], true)
cuts.length = 0
trace('a', ['a', 'b', 'c', 'd'])
mountClosureView(root, network)
equal('no self edges, cross-path joins or reversed duplicates', options('section'), ['a – b', 'b – c', 'd – c'])
await close('Local', 'b – c')
equal('both occurrences suspended', one('output').textContent, '2 / 5 reachable')
await press('clear', () => suspended().length === 0)
equal('initially isolated station stays isolated', one('output').textContent, '4 / 5 reachable')
equal('source network after restoration', network, before)
return 'Closure preview passed'
"""


def main():
    args = SimpleNamespace(width=1280, height=900, print=False, timeout=40)
    handler = functools.partial(ui.Handler, directory=WEB)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/gallery/closure-view.html"
            with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, ui.chromium(browser(), profile) as pipe:
                print(ui.run(pipe, url, SCRIPT, args))
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError) as error:
        raise SystemExit(f"Closure preview failed: {error}") from None
