"""Check saved grid positions against the rendered stations in the gallery."""

import functools
from http.server import ThreadingHTTPServer
from pathlib import Path
import tempfile
import threading
from types import SimpleNamespace
import unittest

import ui
from test_wipe_view import browser


WEB = Path(__file__).resolve().parents[1]

SCRIPT = """
const one = selector => document.querySelector(selector)
const stage = one('#viewport')
const field = one('#slots input')
function check(value, message) {
  if (!value) throw Error(message)
}
check(stage && field, 'The gallery must mount the map and view slots')
function near(value, expected, name) {
  check(Math.abs(value - expected) < .01, name + ': expected ' + expected + ', received ' + value)
}
function size(width, height) {
  stage.style.width = width + 'px'
  stage.style.height = height + 'px'
  const rect = stage.getBoundingClientRect()
  near(rect.width, width, 'Viewport width')
  near(rect.height, height, 'Viewport height')
}
const matrix = () => new DOMMatrix(getComputedStyle(stage.querySelector('svg')).transform)
function at(station, x, y, zoom) {
  const transform = matrix()
  near(transform.e, x, 'Pixel pan x')
  near(transform.f, y, 'Pixel pan y')
  near(transform.a, zoom, 'Zoom')
  const point = stage.querySelector('[data-station="' + station + '"]').getBoundingClientRect()
  const rect = stage.getBoundingClientRect()
  near(point.left + point.width / 2, rect.left + rect.width / 2, station + ' x')
  near(point.top + point.height / 2, rect.top + rect.height / 2, station + ' y')
}
async function drag(dx, dy) {
  let pointer
  stage.addEventListener('pointerdown', event => {
    pointer = event.pointerId
    stage.dispatchEvent(new PointerEvent('pointermove', {
      pointerId: pointer, clientX: event.clientX + dx, clientY: event.clientY + dy, buttons: 1,
    }))
  }, { once: true })
  click(stage)
  await waitFor('drag release', () => pointer !== undefined && !stage.hasPointerCapture(pointer))
}
const rows = () => [...document.querySelectorAll('#slots li')]
const active = () => one('#slots [aria-current="true"]')?.closest('li')?.dataset.id
const row = id => rows().find(item => item.dataset.id === id)
const action = (id, name) => row(id).querySelector('[data-action="' + name + '"]')
const submit = one('#slots button[type=submit]')
const message = one('#slots [role=status]')
async function save(name) {
  const count = rows().length
  field.value = name
  click(submit)
  await waitFor('saved view', () => rows().length === count + 1)
  const row = rows().at(-1)
  check(active() === row.dataset.id, 'Saving selects the new bookmark')
  return row.dataset.id
}

// The 800 x 400 drawing at (-160,-80) has grid origin (-4,-3), cell 40.
// Its midpoint is (2,0). The short axis gives 30 px/cell before zoom.
size(720, 300)
field.value = '  '
submit.click()
check(!rows().length && message.textContent, 'Reject a blank name')
click(one('#zoom-in'))
await waitFor('2x zoom', () => matrix().a === 2)
await drag(195, -90)
at('Central', 195, -90, 2)
const central = await save('  Interchange  ')
const first = rows()[0]
check(first.dataset.mapId === 'Harbor' && first.dataset.center === '-1.25,1.5' &&
  first.dataset.zoom === '2', 'Store (2 - 195/60, 0 + 90/60) in cells, plus map and zoom')
check(first.querySelector('.slot-name').textContent === 'Interchange', 'Trim the name')
size(300, 480)
await waitFor('portrait projection', () => matrix().e === 97.5)
at('Central', 97.5, -45, 2)
// The second box spans 24 by 14 cells, centred on (3,-1). At 300px wide
// and 2x, the expected pan is (4.25, -2.5) * 25, even with a new origin.
click(one('#detail'))
await waitFor('64-unit cells', () => stage.querySelector('svg').dataset.cell === '64')
at('Central', 106.25, -62.5, 2)
check(active() === central, 'Changing the drawing must keep the selection')
one('#fit').click()
action(central, 'restore').click()
at('Central', 106.25, -62.5, 2)
size(720, 280)
await waitFor('landscape projection', () => matrix().e === 170)
at('Central', 170, -100, 2)
click(one('#fit'))
await waitFor('fit', () => matrix().a === 1)
check(!active(), 'Manual navigation clears the selection')
await drag(-60, 10)
at('Quay', -60, 10, 1)
const quay = await save('Interchange')
check(central !== quay && row(quay).dataset.center === '6,-1.5', 'Equal names have independent ids and positions')
check(action(central, 'up').disabled && action(quay, 'down').disabled, 'List boundaries')
click(action(quay, 'up'))
await waitFor('move up', () => rows()[0].dataset.id === quay)
check(active() === quay, 'Reordering follows the selected id')
check(row(quay).contains(document.activeElement), 'Keep keyboard focus on the moved row')
action(quay, 'down').click()
check(rows()[1].dataset.id === quay, 'Move back down')

// A collapsed viewport cannot accept the restore. Check the previously
// selected id and the actual map transform before reopening it.
size(720, 0)
action(central, 'restore').click()
check(message.textContent.includes('Cannot restore') && active() === quay && matrix().e === -60 && matrix().f === 10 &&
  matrix().a === 1, 'Failed restore must leave the view and selection intact')
size(720, 280)
click(action(central, 'restore'))
await waitFor('restore Central on the new drawing', () => active() === central)
at('Central', 170, -100, 2)
click(action(quay, 'rename'))
await waitFor('rename field', () => field.value === 'Interchange')
field.value = '  '
submit.click()
check(row(quay).querySelector('.slot-name').textContent === 'Interchange', 'Reject blank rename')
field.value = '  East <b>Quay</b>  '
submit.click()
check(row(quay).querySelector('.slot-name').textContent === 'East <b>Quay</b>' &&
  !row(quay).querySelector('b') && active() === central, 'Rename only the requested id as plain text')
const oldQuay = action(quay, 'restore')
oldQuay.click()
at('Quay', -60, 10, 1)
action(quay, 'delete').click()
check(!row(quay) && !active() && rows().length === 1, 'Deleting the current item clears only its selection')
at('Quay', -60, 10, 1)

const network = one('#network')
function switchMap(value) {
  network.value = value
  network.dispatchEvent(new Event('change'))
}
switchMap('Valley')
check(action(central, 'restore').disabled, 'Do not offer a bookmark on a different map')
one('#zoom-in').click()
const valley = await save('Interchange')
check(row(valley).dataset.mapId === 'Valley' && valley !== quay, 'Save a distinct view on the other map')
const before = matrix().toString()
// The restore operation must also enforce the map id independently of the UI.
action(central, 'restore').disabled = false
action(central, 'restore').click()
check(matrix().toString() === before && active() === valley && message.textContent.includes('Harbor'),
  'A foreign bookmark cannot move the map or change the active view')
switchMap('Harbor')
check(!active() && action(valley, 'restore').disabled, 'Map change clears the selection')
action(central, 'restore').click()
at('Central', 170, -100, 2)
oldQuay.click()
check(active() === central && message.textContent.includes('Cannot restore'), 'Reject a deleted id')
at('Central', 170, -100, 2)
for (let i = 0; i < 5; i++) one('#zoom-in').click()
// At 16x there are 320 pixels per cell. (3 + 1.25, -1 - 1.5) * 320.
at('Central', 1360, -800, 16)
const close = await save('Close')
check(row(close).dataset.zoom === '16', 'Save the clamped zoom')
one('#fit').click()
action(close, 'restore').click()
at('Central', 1360, -800, 16)
// Responsive layouts also produce subpixel viewport widths. At 16x the
// 24-cell wide drawing has 300.5 * 16 / 24 = 601/3 pixels per cell.
size(300.5, 480)
await waitFor('fractional width resize', () => matrix().e !== 1360)
at('Central', 4.25 * 601 / 3, -2.5 * 601 / 3, 16)

const { restoreView } = await import('../src/widgets/view-slots.js')
const frame = { mapId: 0, width: 200, height: 400, box: { x: 0, y: 0, width: 400, height: 200 } }
const saved = { mapId: 0, center: [4, 4], zoom: 32 }
// Default 40-unit cells, midpoint (5,2.5), 20 px/cell before zoom.
const capped = restoreView(frame, saved)
check(capped.zoom === 16 && capped.x === 320 && capped.y === -480, 'Clamp before computing the pan')
const small = restoreView(frame, { ...saved, zoom: .1 })
check(small.zoom === .25 && small.x === 5 && small.y === -7.5, 'Lower zoom limit')
for (const bad of [{ mapId: '0' }, { center: [NaN, 1] }, { zoom: Infinity }]) {
  check(restoreView(frame, { ...saved, ...bad }) === null, 'Reject an invalid view')
}
check(restoreView({ ...frame, box: { ...frame.box, cell: 0 } }, saved) === null, 'Reject invalid grid size')
return 'View slots passed'
"""


class ViewSlotsTest(unittest.TestCase):
    def test_bookmarks(self):
        args = SimpleNamespace(width=1280, height=900, print=False, timeout=35)
        handler = functools.partial(ui.Handler, directory=WEB)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/view-slots.html"
                with tempfile.TemporaryDirectory(prefix="metro-slots-") as profile, ui.chromium(browser(), profile) as pipe:
                    self.assertEqual(ui.run(pipe, url, SCRIPT, args), "View slots passed")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
