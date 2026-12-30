"""Check the station lens against the rendered map in Chromium."""

from functools import partial
from http.server import ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
from types import SimpleNamespace

import ui
from test_wipe_view import browser


WEB = Path(__file__).resolve().parents[1]

SCRIPT = """
function check(condition, message) {
  if (!condition) throw Error(message)
}
function near(actual, expected, what) {
  check(Math.abs(actual - expected) < 0.1, what + ': expected ' + expected + ', got ' + actual)
}
const stage = document.querySelector('.lens-stage')
check(stage, 'The gallery must mount the station lens')
const map = stage.querySelector('.lens-scene > svg')
const glass = stage.querySelector('.lens-glass')
const detail = glass.querySelector('svg')
const guide = stage.querySelector('.lens-guide line')
const factorButton = n => document.querySelector('button[data-factor="' + n + '"]')
const stations = [...map.querySelectorAll('circle[data-station]')]
check(stations.length > 10 && map.querySelector('[data-station="Union"]'), 'Use a dense station map')
check(map.dataset.origin === '-6 -3' && map.dataset.cell === '32', 'Use a negative grid origin')
check(map.getAttribute('viewBox') === '-128 -96 768 448', 'Use a negative viewBox')
check(stage.tabIndex === 0 && stage.getAttribute('aria-label'), 'Keyboard accessible map')
const original = map.outerHTML

// The drawing spans [-10,14] × [-6,8] cells. Project independently of the lens.
function projection() {
  const rect = stage.getBoundingClientRect()
  const scale = Math.min(rect.width / 24, rect.height / 14) * 1.04
  return { rect, scale, x: rect.left + rect.width / 2 + 9 - 2 * scale,
    y: rect.top + rect.height / 2 - 6 - scale }
}
function center(element) {
  const r = element.getBoundingClientRect()
  return { x: r.left + r.width / 2, y: r.top + r.height / 2 }
}
function closed() {
  check(glass.hidden && !guide.getClientRects().length, 'Hide the lens and its guide')
  check(stage.dataset.locked === 'false', 'Release the lock')
}
function inspect(x, y, factor, locked, edge = false) {
  const p = projection()
  const frame = glass.getBoundingClientRect()
  const c = center(glass)
  check(!glass.hidden && frame.width > 0 && frame.width === frame.height, 'Visible square lens bounds')
  check(getComputedStyle(glass).borderRadius === '50%' && getComputedStyle(glass).overflow === 'hidden',
    'Clip the detail to a circle')
  check(getComputedStyle(glass).pointerEvents === 'none', 'Lens must not intercept clicks')
  check(stage.dataset.locked === String(locked), 'Expected locked=' + locked)
  check(document.querySelector('.lens-state').textContent === (locked ? 'Locked' : 'Following'),
    'Show the current lock state')
  check(factorButton(factor).getAttribute('aria-pressed') === 'true', 'Selected ' + factor + '×')
  near(Number(stage.dataset.gridX), (x - p.x) / p.scale, 'Focus grid x')
  near(Number(stage.dataset.gridY), (y - p.y) / p.scale, 'Focus grid y')
  check(frame.left >= p.rect.left && frame.top >= p.rect.top &&
    frame.right <= p.rect.right && frame.bottom <= p.rect.bottom, 'Keep the full circle inside the stage')
  if (edge) {
    check(guide.getClientRects().length && getComputedStyle(guide).stroke !== 'none', 'Visible guide')
    const a = new DOMPoint(guide.x1.baseVal.value, guide.y1.baseVal.value).matrixTransform(guide.getScreenCTM())
    const b = new DOMPoint(guide.x2.baseVal.value, guide.y2.baseVal.value).matrixTransform(guide.getScreenCTM())
    near(a.x, x, 'Guide begins at focus x')
    near(a.y, y, 'Guide begins at focus y')
    const distance = Math.hypot(x - c.x, y - c.y)
    check(distance > frame.width / 2, 'Focus stays outside the displaced circle')
    near(b.x, c.x + (x - c.x) * frame.width / (2 * distance), 'Guide reaches rim x')
    near(b.y, c.y + (y - c.y) * frame.height / (2 * distance), 'Guide reaches rim y')
  } else {
    near(c.x, x, 'Follow pointer x')
    near(c.y, y, 'Follow pointer y')
    check(!guide.getClientRects().length, 'No guide when centered')
  }
  check(map.outerHTML === original, 'Leave the main drawing intact')
  for (const station of stations) {
    const name = station.dataset.station
    const copy = detail.querySelector('[data-station="' + name + '"]')
    const a = center(station), b = center(copy)
    near(a.x, p.x + station.cx.baseVal.value * p.scale, name + ' map x')
    near(a.y, p.y + station.cy.baseVal.value * p.scale, name + ' map y')
    near(b.x, c.x + (a.x - x) * factor, name + ' detail x')
    near(b.y, c.y + (a.y - y) * factor, name + ' detail y')
    near(copy.getBoundingClientRect().width, station.getBoundingClientRect().width * factor, name + ' size')
  }
}
function pointer(type, x, y, pointerType = 'mouse', pointerId = 1) {
  stage.dispatchEvent(new PointerEvent(type, {
    clientX: x, clientY: y, pointerType, pointerId, isPrimary: true, bubbles: true
  }))
}
function key(key) {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })
  document.activeElement.dispatchEvent(event)
  check(event.defaultPrevented, key + ' must not scroll the page')
}
closed()
const { rect, scale } = projection()
check((rect.width / rect.height > 24 / 14) === (innerWidth > innerHeight), 'Both axes of letterboxing')
const { x, y } = center(map.querySelector('[data-station="Union"]'))
pointer('pointermove', x, y)
inspect(x, y, 3, false)
for (const px of [rect.left + 2, rect.right - 2]) {
  for (const py of [rect.top + 3, rect.bottom - 3]) {
    pointer('pointermove', px, py)
    inspect(px, py, 3, false, true)
  }
}
pointer('pointerleave', x, y)
closed()

let press
stage.addEventListener('click', event => { press = event }, { once: true })
click(map.querySelector('[data-station="Union"]'))
await waitFor('click to lock', () => press && stage.dataset.locked === 'true')
let px = press.clientX, py = press.clientY
pointer('pointermove', rect.left + 1, rect.top + 1)
pointer('pointerleave', px, py)
inspect(px, py, 3, true)
for (const n of [4, 2]) {
  click(factorButton(n))
  await waitFor('magnification ' + n, () => factorButton(n).getAttribute('aria-pressed') === 'true')
  inspect(px, py, n, true)
}
stage.focus()
for (const [arrow, dx, dy] of [['Right', 1, 0], ['Up', 0, -1], ['Left', -1, 0], ['Down', 0, 1]]) {
  key('Arrow' + arrow)
  px += dx * scale
  py += dy * scale
  inspect(px, py, 2, true)
}

// Resize while pinned. The anchor is a grid point, not a client pixel.
const gridX = (px - projection().x) / scale, gridY = (py - projection().y) / scale
stage.style.height = innerWidth > innerHeight ? '360px' : '310px'
await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))
const changed = projection()
check(rect.height !== changed.rect.height, 'Resize the stage')
px = changed.x + gridX * changed.scale
py = changed.y + gridY * changed.scale
inspect(px, py, 2, true)
key('Escape')
closed()

pointer('pointerdown', px, py, 'touch', 8)
inspect(px, py, 2, false)
pointer('pointermove', changed.rect.left + 5, py, 'touch', 8)
inspect(changed.rect.left + 5, py, 2, false, true)
pointer('pointercancel', px, py, 'touch', 8)
pointer('pointermove', px, py, 'touch', 8)
pointer('pointerup', px, py, 'touch', 8)
closed()
click(stage)
await waitFor('lock after cancellation', () => stage.dataset.locked === 'true')
click(stage)
await waitFor('second click unlocks', () => stage.dataset.locked === 'false')
pointer('pointerleave', px, py)
closed()

// Pin a corner, then shrink the axis with extra space so the same grid
// point projects outside the new viewport. The lens must remain reachable.
stage.focus()
const cornerX = changed.rect.left + 5, cornerY = changed.rect.top + 6
pointer('pointermove', cornerX, cornerY)
key('Enter')
pointer('pointerdown', px, py, 'touch', 9)
pointer('pointercancel', px, py, 'touch', 9)
inspect(cornerX, cornerY, 2, true, true)
click(factorButton(4))
await waitFor('switch at the edge', () => factorButton(4).getAttribute('aria-pressed') === 'true')
inspect(cornerX, cornerY, 4, true, true)
if (innerWidth > innerHeight) stage.style.width = '300px'
else stage.style.height = '158px'
await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))
const small = projection()
inspect(small.x + (cornerX - changed.x) * small.scale / changed.scale,
  small.y + (cornerY - changed.y) * small.scale / changed.scale, 4, true, true)
click(document.querySelector('.lens-close'))
await waitFor('close button', () => glass.hidden)
closed()
return 'Station lens passed at ' + innerWidth + '×' + innerHeight + ' (' + stations.length + ' stations)'
"""


def main():
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(ui.Handler, directory=WEB)) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/gallery/station-lens.html"
            with TemporaryDirectory(prefix="station-lens-") as profile, ui.chromium(browser(), profile) as pipe:
                for width, height in [(1280, 860), (390, 844)]:
                    args = SimpleNamespace(width=width, height=height, print=False, timeout=30)
                    print(ui.run(pipe, url, SCRIPT, args))
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError) as error:
        raise SystemExit(f"Station lens failed: {error}") from None
