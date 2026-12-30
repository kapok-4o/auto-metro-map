"""Drive the standalone build replay with the same Chromium pipe as the UI tests."""

from functools import partial
from http.server import ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from types import SimpleNamespace
import unittest

import ui
from test_wipe_view import browser


WEB = Path(__file__).resolve().parents[1]

SCRIPT = """
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ' got ' + JSON.stringify(actual) + ', expected ' + JSON.stringify(expected))
  }
}
const one = selector => document.querySelector(selector)
const host = one('#replay')
if (!host?.querySelector('[data-next]')) throw Error('The gallery did not mount the build replay')
const count = () => [...document.querySelectorAll('#map circle[data-station]')].filter(station =>
  station.checkVisibility({ opacityProperty: true, visibilityProperty: true }) &&
  station.getBoundingClientRect().width > 0).length
function checkMap(short, stations) {
  equal('line on screen', one('#replay [data-line]').innerText, short)
  equal('drawn stations', count(), stations)
  equal('station total', one('#stations').textContent, stations + ' stations')
}
checkMap('Base map', 5)
const slider = one('#replay input[type=range]')
function jump(control, index) {
  control.value = index
  control.dispatchEvent(new Event('input', { bubbles: true }))
}
equal('confirmed additions', slider.max, '3')
click(one('[data-next]'))
await waitFor('first new route', () => count() === 9)
checkMap('R4', 9)
click(one('[data-back]'))
await waitFor('original map', () => count() === 5)
checkMap('Base map', 5)
jump(slider, 3)
await waitFor('complete map', () => count() === 15)
checkMap('G8', 15)
equal('tracks in order', Array.from(document.querySelectorAll('svg polyline'), p => p.dataset.line),
  ['B1', 'R4', 'T2', 'G8'])
click(one('[data-back]'))
await waitFor('previous map', () => count() === 12)
checkMap('T2', 12)
click(one('[data-play]'))
await waitFor('play to the end', () => count() === 15)
checkMap('G8', 15)
equal('play stops at the end', one('[data-play]').disabled, true)
const picker = one('#project')
picker.selectedIndex = 1
picker.dispatchEvent(new Event('change'))
checkMap('Base map', 3)
equal('empty history', slider.disabled, true)

// Hold each layout until the test chooses which project finishes next.
const { mountBuildReplay } = await import('/src/widgets/build-replay.js')
const root = document.createElement('section')
document.querySelector('main').replaceChildren(root)
const calls = [], pending = [], draws = []
function step(map, line) {
  calls.push([map.name, map.stations.length, line.id])
  return new Promise((resolve, reject) => {
    pending.push({
      succeed: () => resolve({ ...map, stations: [...map.stations, ...line.stops] }),
      fail: () => reject({ code: 'replay', field: line.short }),
    })
  })
}
function render(map) {
  draws.push([map.name, map.stations.length])
}
const base = { name: 'A', stations: [{ id: 'a' }] }
const lines = [
  { id: 'west', short: 'W', stops: [{ id: 'b' }, { id: 'c' }] },
  { id: 'north', short: 'N', stops: [{ id: 'd' }] },
  { id: 'east', short: 'E', stops: [{ id: 'e' }, { id: 'f' }] },
]
const replay = mountBuildReplay(root, { base, lines, step, render, interval: 0 })
const seek = index => jump(one('input[type=range]'), index)
const press = action => one('[data-' + action + ']').click()
const turn = () => new Promise(resolve => setTimeout(resolve, 0))
function frame(name, stations, short, index) {
  equal('rendered frame', draws.at(-1), [name, stations])
  equal('current addition', one('[data-line]').textContent, short)
  equal('step position', one('input[type=range]').valueAsNumber, index)
}
frame('A', 1, 'Base map', 0)
equal('back at start', one('[data-back]').disabled, true)
seek(3)
equal('start at the base only', calls, [['A', 1, 'west']])
pending.shift().succeed()
await turn()
pending.shift().fail()
await turn()
frame('A', 3, 'W', 1)
equal('failed line named', one('[role=alert]').innerText.includes('N'), true)
equal('retry is offered', one('[data-retry]').checkVisibility(), true)
press('retry')
pending.shift().succeed()
await turn()
pending.shift().succeed()
await turn()
frame('A', 6, 'E', 3)
equal('error cleared', one('[role=alert]').checkVisibility(), false)
equal('successful prefix survives retry', calls,
  [['A', 1, 'west'], ['A', 3, 'north'], ['A', 3, 'north'], ['A', 4, 'east']])
seek(0)
frame('A', 1, 'Base map', 0)
press('play')
await waitFor('cached playback', () => one('[data-play]').disabled)
equal('replay every cached frame', draws.slice(-4), [['A', 1], ['A', 3], ['A', 4], ['A', 6]])
seek(0)
press('play')
press('play')
await turn()
frame('A', 3, 'W', 1)
equal('no extra layouts', calls.length, 4)

replay.setProject(base, lines)
press('play')
equal('pause is available during layout', one('[data-play]').textContent, 'Pause')
press('play')
pending.shift().succeed()
await turn()
frame('A', 1, 'Base map', 0)
equal('paused', one('[data-play]').textContent, 'Play')
press('next')
frame('A', 3, 'W', 1)
seek(2)
seek(3)
press('back')
pending.shift().succeed()
await turn()
frame('A', 1, 'Base map', 0)
equal('back cancels the rest of a jump', calls.slice(4), [['A', 1, 'west'], ['A', 3, 'north']])

seek(3)
replay.setProject({ name: 'B', stations: [] }, lines)
press('next')
replay.setProject({ name: 'C', stations: [] }, lines)
press('next')
equal('independent requests', calls.slice(-3), [['A', 4, 'east'], ['B', 0, 'west'], ['C', 0, 'west']])
pending[2].succeed()
await turn()
frame('C', 2, 'W', 1)
const rendered = draws.length
pending[1].fail()
pending[0].succeed()
pending.length = 0
await turn()
frame('C', 2, 'W', 1)
equal('no stale render', draws.length, rendered)
equal('no stale error', one('[role=alert]').checkVisibility(), false)

const beforeEmpty = calls.length
replay.setProject({ name: 'Empty', stations: [] }, [])
frame('Empty', 0, 'Base map', 0)
for (const button of root.querySelectorAll('.replay-buttons button')) {
  equal('disabled ' + button.textContent, button.disabled, true)
  button.click()
}
equal('no layout without lines', calls.length, beforeEmpty)

replay.setProject(base, lines)
press('play')
const oldPlay = one('[data-play]')
const beforeDestroy = [draws.length, calls.length]
replay.destroy()
pending.shift().succeed()
await turn()
oldPlay.click()
replay.setProject(base, lines)
equal('disposed controls', root.childElementCount, 0)
equal('disposed work', [draws.length, calls.length], beforeDestroy)
return 'passed'
"""


class BuildReplayTest(unittest.TestCase):
    def test_gallery(self):
        options = SimpleNamespace(width=1280, height=900, print=False, timeout=40)
        with ThreadingHTTPServer(("127.0.0.1", 0), partial(ui.Handler, directory=WEB)) as server:
            worker = Thread(target=server.serve_forever, daemon=True)
            worker.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/build-replay.html"
                with TemporaryDirectory(dir=WEB.parent) as profile, ui.chromium(browser(), profile) as pipe:
                    self.assertEqual(ui.run(pipe, url, SCRIPT, options), "passed")
            finally:
                server.shutdown()
                worker.join()


if __name__ == "__main__":
    unittest.main()
