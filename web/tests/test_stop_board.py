"""Check branch destinations and keyboard focus on the standalone station card."""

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
    if configured := os.environ.get("CHROMIUM"):
        return configured
    if cache := os.environ.get("PLAYWRIGHT_BROWSERS_PATH"):
        for name in ("chrome-headless-shell", "headless_shell", "Chromium", "chrome"):
            for path in Path(cache).glob(f"chromium*/**/{name}"):
                if path.is_file() and os.access(path, os.X_OK):
                    return str(path)
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if executable := shutil.which(name):
            return executable
    raise RuntimeError("No installed Chromium found")


EXERCISE = r"""
const root = document.querySelector('#board')
if (!root?.querySelector('h2')) throw Error('The gallery did not mount the stop board')
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': ' + JSON.stringify(actual) + ' != ' + JSON.stringify(expected))
  }
}
const one = selector => root.querySelector(selector)
const rows = line => [...root.querySelectorAll('[data-line-id="' + line + '"] [data-next-id]')]
const transfers = () => [...root.querySelectorAll('[data-transfers] button')]
function card(id, name, lines, walks = []) {
  equal('current station', root.dataset.stationId, id)
  equal('highlighted station', [...document.querySelectorAll('svg circle.current')].map(c => c.dataset.stationId), [id])
  equal('station name and ID', one('h2').textContent, name + id)
  equal('serving lines', [...root.querySelectorAll('[data-line-id]')].map(s => s.dataset.lineId), lines)
  equal('separate walking links', transfers().map(b => b.dataset.transferId), walks)
  const choices = [...root.querySelectorAll('section button')]
  equal('all choices visible', choices.every(b => b.innerText && b.checkVisibility()), true)
}
function directions(line, expected) {
  equal(line + ' at ' + root.dataset.stationId,
    rows(line).map(row => [row.dataset.nextId, row.dataset.destinationId]), expected)
}
async function press(button, id) {
  button.scrollIntoView({block: 'center'})
  click(button)
  await waitFor('station ' + id, () => root.dataset.stationId === id)
}
async function visit(button, id) {
  await press(button, id)
  equal('forward focus at ' + id, document.activeElement === one('h2'), true)
  equal('back enabled', one('[data-back]').disabled, false)
}
async function back(id, source) {
  await press(one('[data-back]'), id)
  equal('restored focus at ' + id, document.activeElement === source(), true)
}

// Shared trunk, fork, then the end of one branch.
card('A2', '南门', ['A', 'B'], ['C2'])
equal('no initial history', one('[data-back]').disabled, true)
directions('A', [['A1', 'A1'], ['A3', 'A5'], ['A3', 'A7']])
equal('visible branch names', rows('A').map(b => b.innerText.replace(/\s/g, '')), [
  '开往沙洲A1下一站沙洲A1', '开往灯塔A5下一站望海A3', '开往东港A7下一站望海A3',
])
await visit(rows('A')[2], 'A3')
card('A3', '望海', ['A'])
directions('A', [['A2', 'A1'], ['A4', 'A5'], ['A6', 'A7']])
await visit(rows('A')[2], 'A6')
directions('A', [['A3', 'A1'], ['A7', 'A7']])
await visit(rows('A')[1], 'A7')
card('A7', '东港', ['A'])
directions('A', [['A6', 'A1']])
await back('A6', () => rows('A')[1])
await back('A3', () => rows('A')[2])
await back('A2', () => rows('A')[2])

// Both directions cross the seam, without another stop at the origin.
directions('B', [['B3', 'A2'], ['B1', 'A2']])
equal('ring labels', rows('B').map(b => b.innerText.replace(/\s/g, '')), [
  '反向环行·起讫南门A2下一站东楼B3', '正向环行·起讫南门A2下一站西楼B1',
])
await visit(rows('B')[0], 'B3')
card('B3', '东楼', ['B'])
directions('B', [['B2', 'A2'], ['A2', 'A2']])
await back('A2', () => rows('B')[0])

// The other 南门 is reached on foot. The train passes it twice on one path.
equal('transfer label', transfers()[0].textContent, '南门C2')
await visit(transfers()[0], 'C2')
card('C2', '南门', ['C'], ['A2'])
directions('C', [['C1', 'C1'], ['C3', 'C4'], ['C3', 'C1'], ['C4', 'C4']])
equal('second visit marked', rows('C').map(b => b.innerText.includes('第 2 次停靠')), [false, false, true, true])
await visit(rows('C')[2], 'C3')
card('C3', '林场', ['C'])
directions('C', [['C2', 'C1'], ['C2', 'C4']])
await back('C2', () => rows('C')[2])
await back('A2', () => transfers()[0])
card('A2', '南门', ['A', 'B'], ['C2'])
equal('history exhausted', one('[data-back]').disabled, true)

const { stopBoard, mountStopBoard } = await import('/src/widgets/stop-board.js')
const network = {
  stations: ['p', 'q', 'r', 's', 't'].map(id => ({ id, name: 'Shared' })),
  lines: [
    { id: 'fork', paths: [['p', 'q', 'r', 's'], ['p', 'q', 'r', 't'], ['s', 'r', 'q', 'p']] },
    { id: 'ring', paths: [['q', 's', 'r', 't', 'q']] },
    { id: 'return', paths: [['p', 'q', 's', 'q', 't']] },
  ],
  links: [['s', 'q'], ['q', 's'], ['q', 'q'], ['p', 'r'], ['q', 't']],
}
const before = structuredClone(network)
const board = stopBoard(network, 'q')
const [fork, ring, turn] = board.lines
const pairs = group => group.directions.map(d => [d.nextId, d.destinationId])
equal('same names, distinct IDs, reversed duplicate path', pairs(fork), [['p', 'p'], ['r', 's'], ['r', 't']])
equal('all paths scanned', fork.calls.map(c => [c.pathIndex, c.index]), [[0, 1], [1, 1], [2, 2]])
equal('one call at ring closure', ring.calls.map(c => [c.index, c.previousId, c.nextId]), [[0, 't', 's']])
equal('ring endpoints', pairs(ring), [['t', 'q'], ['s', 'q']])
equal('both turnback visits', turn.calls.map(c => [c.index, c.previousId, c.nextId]), [[1, 'p', 's'], [3, 's', 't']])
equal('turnback endpoints', pairs(turn), [['p', 'p'], ['s', 't'], ['s', 'p'], ['t', 't']])
equal('unique walks in both directions', board.transfers, ['s', 't'])
const repeat = stopBoard({
  stations: network.stations,
  lines: [{ id: 'twice', paths: [['p', 'q', 'r', 'q', 'r', 's']] }],
}, 'q')
equal('same direction on two visits', pairs(repeat.lines[0]), [['p', 'p'], ['r', 's'], ['r', 'p'], ['r', 's']])
equal('optional walking links', repeat.transfers, [])
equal('unknown ID', stopBoard(network, 'Shared'), null)
const empty = document.createElement('div')
document.body.append(empty)
mountStopBoard(empty, network, 'Shared')
equal('unknown station message', empty.querySelector('h2').innerText, '未知车站')
equal('no navigation for an unknown station', empty.querySelectorAll('button:enabled').length, 0)
equal('network unchanged', network, before)
return 'passed'
"""


class StopBoardTest(unittest.TestCase):
    def test_gallery(self):
        args = SimpleNamespace(width=1280, height=800, print=False, timeout=40)
        handler = functools.partial(Handler, directory=WEB)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/stop-board.html"
                with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, chromium(browser(), profile) as pipe:
                    self.assertEqual(run(pipe, url, EXERCISE, args), "passed")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
