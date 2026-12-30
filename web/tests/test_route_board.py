"""Drive the standalone carriage display in an installed headless Chromium."""

from functools import partial
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory
from threading import Thread
from types import SimpleNamespace
import unittest

import ui


WEB = Path(__file__).resolve().parents[1]


def browser():
    if configured := os.environ.get("CHROMIUM"):
        return configured
    if cache := os.environ.get("PLAYWRIGHT_BROWSERS_PATH"):
        for exe in ("chrome-headless-shell", "headless_shell", "Chromium", "chrome"):
            for candidate in Path(cache).glob(f"chromium*/**/{exe}"):
                if candidate.is_file() and os.access(candidate, os.X_OK):
                    return str(candidate)
    for exe in ("chromium", "chrome-headless-shell", "google-chrome"):
        if installed := shutil.which(exe):
            return installed
    raise RuntimeError("No local Chromium executable found")


HELPERS = r"""
const board = document.querySelector('#board')
if (!board?.querySelector('ol')) throw Error('Missing carriage display in the gallery')
const find = selector => board.querySelector(selector)
const stops = () => [...board.querySelectorAll('ol button')]
function check(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ' got ' + JSON.stringify(actual) + ', expected ' + JSON.stringify(expected))
  }
}
function choose(name, value, root = board) {
  const select = root.querySelector('select[name=' + name + ']')
  select.value = value
  check('option ' + name, select.value, String(value))
  select.dispatchEvent(new Event('change', { bubbles: true }))
}
async function press(button, done) {
  button.scrollIntoView({ block: 'center' })
  click(button)
  await waitFor(button.innerText, done)
}
function strip(ids, current, ordinals = ids.map((_, i) => i + 1)) {
  const row = stops()
  check('station IDs', row.map(b => b.dataset.stationId), ids)
  check('printed IDs', row.map(b => b.querySelector('small').innerText), ids)
  check('call numbers', row.map(b => Number(b.querySelector('span').innerText)), ordinals)
  check('current marker', row.filter(b => b.matches('[aria-current="step"]')).map(b => +b.dataset.index),
    current === null ? [] : [current])
  check('selected call', find('[name=stop]').value, current === null ? '' : String(current))
  check('states', row.map(b => b.dataset.state), ordinals.map(n => current === null ? 'unknown' :
    n <= current ? 'passed' : n === current + 1 ? 'current' : 'upcoming'))
  const rects = row.map(b => b.getBoundingClientRect())
  check('horizontal and on screen', rects.every((r, i) => r.width > 0 && r.height > 0 &&
    r.left >= 0 && r.right <= innerWidth && r.top === rects[0].top && (!i || r.left >= rects[i-1].right)), true)
}
function summary(current, next, terminal, transfers, disabled = false) {
  check('station readout', ['current', 'next', 'terminal', 'transfers'].map(k => find('[data-' + k + ']').innerText),
    [current, next, terminal, transfers])
  check('advance disabled', find('[data-advance]').disabled, disabled)
}
"""


ROUTES = r"""
const local = ['J01', 'J02', 'J03', 'J04', 'J05', 'J06', 'J07', 'J08', 'J09']
const branch = ['J01', 'J02', 'J03', 'J10', 'J11', 'J12']
const express = ['J01', 'J02', 'J03', 'J06', 'J08', 'J09']
strip(local, 2)
check('service choices', [...find('[name=path]').options].map(o => o.label),
  ['普通车 · 西塘 → 海洋馆 · 9 站', '支线 · 西塘 → 南站 · 6 站', '快车 · 西塘 → 海洋馆 · 6 站'])
check('no pager when all calls fit', find('.rb-pages').checkVisibility(), false)
summary('临江门', '榕桥', '海洋馆', '环城线\n山麓线 · 步行至山前')
check('past and future marker colors differ', getComputedStyle(stops()[0].firstChild).borderColor !==
  getComputedStyle(stops()[3].firstChild).borderColor, true)

// The last shared call keeps its position, but the two 榕桥 stations have different transfers.
choose('path', 1)
strip(branch, 2)
summary('临江门', '榕桥', '南站', '山麓线')
await press(find('[data-advance]'), () => find('[name=stop]').value === '3')
strip(branch, 3)
summary('榕桥', '石滩', '南站', '无')
choose('path', 0)
strip(local, null)
summary('请重选当前站', '—', '海洋馆', '—', true)
choose('path', 2)
strip(express, null)
await press(stops()[0], () => find('[name=stop]').value === '0')
strip(express, 0)
summary('西塘', '书院', '海洋馆', '无')
choose('stop', 2)
summary('临江门', '江心洲', '海洋馆', '无')
choose('path', 0)
strip(local, 2)
choose('stop', 5)
summary('江心洲', '海棠路', '海洋馆', '无')
choose('path', 2)
strip(express, null)
choose('stop', 5)
strip(express, 5)
summary('海洋馆', '已到终点', '海洋馆', '—', true)

// A repeated ID denotes two calls, including a return to the origin.
choose('line', 'R')
const ring = ['J03', 'R01', 'J04', 'R02', 'J03']
strip(ring, null)
choose('stop', 0)
strip(ring, 0)
summary('临江门', '钟楼', '临江门', '无')
choose('stop', 3)
summary('柳岸', '临江门', '临江门', '江湾线')
await press(find('[data-advance]'), () => find('[name=stop]').value === '4')
strip(ring, 4)
summary('临江门', '已到终点', '临江门', '—', true)
choose('line', 'S')
choose('stop', 1)
summary('山前', '山顶', '榕桥', '无')
await press(stops()[3], () => find('[name=stop]').value === '3')
strip(['S01', 'S02', 'S03', 'S02', 'J10'], 3)
summary('山前', '榕桥', '榕桥', '江湾线')
return 'ok'
"""


REJOIN = r"""
const { routeBoard, mountRouteBoard } = await import('/src/widgets/route-board.js')
const network = {
  name: 'Test',
  stations: ['a', 'b', 'c', 'd', 'x', 'y'].map(id => ({ id, name: '同名', lon: 0, lat: 0 })),
  lines: [
    { id: 'A', name: 'A', color: '#008080', paths: [[], ['a','b','c','d'], ['a','x','c','d'], ['a','b']] },
    { id: 'B', name: 'B', color: '#004080', paths: [['y','d'], ['d','c']] },
    { id: 'C', name: 'C', color: '#408000', paths: [['y','b','y']] },
  ],
  links: [['d','y'], ['y','d'], ['d','d']],
}
const before = structuredClone(network)
const result = routeBoard(network, 'A', 1, 2)
check('call data', result.stops.map(s => [s.id, s.index, s.state]), [
  ['a', 0, 'passed'], ['b', 1, 'passed'], ['c', 2, 'current'], ['d', 3, 'upcoming'],
])
check('last hop', [result.nextId, result.terminalId], ['d', 'd'])
check('one transfer per line, prefer direct', result.transfers.map(t => [t.line.id, t.via]), [['B', null], ['C', 'y']])
const host = document.body.appendChild(document.createElement('div'))
const disconnect = mountRouteBoard(host, network, { lineId: 'A', pathIndex: 1, stopIndex: 2 })
const marked = () => [...host.querySelectorAll('[aria-current]')].map(b => b.dataset.stationId)
check('original path indices despite empty path', marked(), ['c'])
choose('path', 2, host)
check('rejoining at the same ID and ordinal still requires selection', marked(), [])
choose('path', 1, host)
choose('stop', 1, host)
choose('path', 3, host)
check('short turn at the current stop', marked(), ['b'])
check('short turn ends here', host.querySelector('[data-next]').innerText, '已到终点')
choose('path', 1, host)
choose('stop', 3, host)
choose('path', 3, host)
check('past short turn', marked(), [])
check('independent gallery board', find('[data-current]').innerText, '临江门')
check('unchanged input', network, before)
disconnect()
return 'ok'
"""


NARROW = r"""
const prev = find('[data-prev]')
const next = find('[data-next-page]')
const counter = find('.rb-pages span')
function page(n, total, calls, current = 2) {
  check('page counter', counter.innerText, n + ' / ' + total)
  check('page boundaries', [prev.disabled, next.disabled], [n === 1, n === total])
  check('no horizontal scroll', document.documentElement.scrollWidth, innerWidth)
  strip(calls.map(([id]) => id), current, calls.map(([, ordinal]) => ordinal))
}
async function turn(button) {
  const before = counter.innerText
  await press(button, () => counter.innerText !== before)
}
const here = ['J03', 3]
page(2, 4, [here, ['J04', 4], ['J05', 5]])
await turn(prev)
page(1, 4, [['J01', 1], ['J02', 2], here])
await turn(next)
await turn(next)
page(3, 4, [here, ['J06', 6], ['J07', 7]])
check('gap marked', stops()[1].parentElement.classList.contains('rb-gap'), true)
await turn(next)
page(4, 4, [here, ['J08', 8], ['J09', 9]])
summary('临江门', '榕桥', '海洋馆', '环城线\n山麓线 · 步行至山前')
choose('path', 2)
page(2, 3, [here, ['J06', 4], ['J08', 5]])
await turn(next)
page(3, 3, [here, ['J09', 6]])
await press(stops()[1], () => find('[name=stop]').value === '5')
page(3, 3, [['J08', 5], ['J09', 6]], 5)
summary('海洋馆', '已到终点', '海洋馆', '—', true)
choose('path', 1)
page(1, 2, [['J01', 1], ['J02', 2], here], null)
await turn(next)
page(2, 2, [['J10', 4], ['J11', 5], ['J12', 6]], null)
choose('stop', 0)
page(1, 3, [['J01', 1], ['J02', 2], here], 0)
board.style.width = '268px'
await waitFor('container reflow', () => stops().length === 2)
page(1, 5, [['J01', 1], ['J02', 2]], 0)
return 'ok'
"""


class RouteBoardTest(unittest.TestCase):
    def exercise(self, width, script):
        options = SimpleNamespace(width=width, height=900, timeout=40, print=False)
        with ThreadingHTTPServer(("127.0.0.1", 0), partial(ui.Handler, directory=WEB)) as server:
            http = Thread(target=server.serve_forever, daemon=True)
            http.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/route-board.html"
                with TemporaryDirectory(dir=WEB.parent) as profile, ui.chromium(browser(), profile) as pipe:
                    result = ui.run(pipe, url, HELPERS + script, options)
                    self.assertEqual(result, "ok")
            finally:
                server.shutdown()
                http.join()

    def test_routes(self):
        self.exercise(1280, ROUTES)

    def test_rejoin(self):
        self.exercise(1024, REJOIN)

    def test_narrow(self):
        self.exercise(360, NARROW)


if __name__ == "__main__":
    unittest.main()
