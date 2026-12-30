"""Exercise the standalone mini-map in Chromium."""

import functools
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import tempfile
import threading
from types import SimpleNamespace

import ui


WEB = Path(__file__).resolve().parents[1]


def browser():
    if os.environ.get("CHROMIUM"):
        return os.environ["CHROMIUM"]
    cache = os.environ.get("PLAYWRIGHT_BROWSERS_PATH")
    if cache:
        for name in ("chrome-headless-shell", "headless_shell", "chrome", "Chromium"):
            for path in sorted(Path(cache).glob(f"chromium*/**/{name}"), reverse=True):
                if path.is_file() and os.access(path, os.X_OK):
                    return str(path)
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if executable := shutil.which(name):
            return executable
    raise SystemExit("No local Chromium found")


SCRIPT = r"""
function check(condition, message) {
  if (!condition) throw Error(message)
}
function near(actual, expected, message) {
  check(Math.abs(actual - expected) < 0.2, message + ': expected ' + expected + ', got ' + actual)
}
function viewIs(x, y, message) {
  near(window.miniView.x, x, message + ' x')
  near(window.miniView.y, y, message + ' y')
  near(window.miniView.zoom, 2, message + ' zoom')
}
function frameBox() {
  const track = document.querySelector('[data-mini-map-track]').getBoundingClientRect()
  const frame = document.querySelector('[data-mini-map-frame]').getBoundingClientRect()
  return {
    left: frame.left - track.left, top: frame.top - track.top,
    width: frame.width, height: frame.height,
    trackWidth: track.width, trackHeight: track.height,
  }
}
function sendPoint(x, y) {
  sendClick(JSON.stringify({ x, y }))
}
function key(key) {
  const frame = document.querySelector('[data-mini-map-frame]')
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })
  frame.dispatchEvent(event)
  check(event.defaultPrevented, key + ' should be handled by the mini-map')
}

const host = document.querySelector('#mini-map')
const track = host?.querySelector('[data-mini-map-track]')
const frame = host?.querySelector('[data-mini-map-frame]')
check(host && track && frame, 'Mount the mini-map with a track and viewport frame')
check(host.querySelector('[data-mini-map-art] path'), 'Copy the map tracks into the overview')
check(frame.tabIndex === 0 && frame.getAttribute('aria-label'), 'The viewport frame needs keyboard focus and a name')
check(frame.getAttribute('aria-valuemin') === '0' && frame.getAttribute('aria-valuemax') === '100',
  'The frame exposes a bounded overview range')

let box = frameBox()
near(box.trackWidth, 300, 'Initial track width')
near(box.trackHeight, 240, 'Initial track height')
// Main box is [-200, -100, 1000, 500]. At zoom 2 in an 800x400 viewport,
// the visible map rectangle is [-25, 50, 500, 250]. The 300x240 overview
// has 45px of vertical xMidYMid meet padding.
near(box.left, 52.5, 'Negative-origin frame left')
near(box.top, 90, 'Overview letterbox frame top')
near(box.width, 150, 'Double-zoom frame width')
near(box.height, 75, 'Double-zoom frame height')

window.setMiniView({ x: 0, y: 0, zoom: 1 })
await new Promise(requestAnimationFrame)
box = frameBox()
near(box.left, 0, 'Fit frame left')
near(box.top, 45, 'Fit frame letterbox top')
near(box.width, 300, 'Fit frame width')
near(box.height, 150, 'Fit frame height')
window.setMiniView({ x: 120, y: -40, zoom: 2 })
await new Promise(requestAnimationFrame)
box = frameBox()
near(box.left, 52.5, 'Restored double-zoom frame left')

const initialEvents = window.miniEvents
const clickTarget = track.getBoundingClientRect()
// Map coordinate (600, 100) is in the right edge clamp because the visible
// rectangle is 500 units wide. The resulting camera is x=-400, y=80.
sendPoint(clickTarget.left + 240, clickTarget.top + 105)
await waitFor('click to recenter', () => window.miniView.x === -400 && window.miniView.y === 80)
check(window.miniEvents === initialEvents + 1, 'Clicking the overview emits one update')
sendPoint(clickTarget.left + 240, clickTarget.top + 105)
await new Promise(requestAnimationFrame)
check(window.miniEvents === initialEvents + 1, 'Repeating the same view emits no duplicate update')

let drag
frame.addEventListener('pointerdown', event => {
  const rect = frame.getBoundingClientRect()
  drag = { id: event.pointerId, start: { x: window.miniView.x, y: window.miniView.y } }
  frame.dispatchEvent(new PointerEvent('pointermove', {
    pointerId: drag.id, clientX: rect.left + rect.width / 2 - 30,
    clientY: rect.top + rect.height / 2 + 15,
    buttons: 1, isPrimary: true,
  }))
}, { once: true })
sendPoint(frame.getBoundingClientRect().left + frame.getBoundingClientRect().width / 2,
  frame.getBoundingClientRect().top + frame.getBoundingClientRect().height / 2)
await waitFor('drag release', () => drag && !frame.hasPointerCapture(drag.id))
viewIs(-240, 0, 'Dragging translates the main view')

frame.focus()
key('ArrowRight')
viewIs(-216, 0, 'ArrowRight makes a small camera adjustment')
key('ArrowUp')
viewIs(-216, -24, 'ArrowUp makes a small camera adjustment')
const beforeCancel = { x: window.miniView.x, y: window.miniView.y }
let cancelled
frame.addEventListener('pointerdown', event => {
  const rect = frame.getBoundingClientRect()
  cancelled = { id: event.pointerId }
  frame.dispatchEvent(new PointerEvent('pointermove', {
    pointerId: event.pointerId, clientX: rect.left + 22, clientY: rect.top + 18,
    buttons: 1, isPrimary: true,
  }))
  frame.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
}, { once: true })
sendPoint(frame.getBoundingClientRect().left + frame.getBoundingClientRect().width / 2,
  frame.getBoundingClientRect().top + frame.getBoundingClientRect().height / 2)
await waitFor('cancelled drag', () => cancelled && !frame.hasPointerCapture(cancelled.id))
viewIs(beforeCancel.x, beforeCancel.y, 'Escape cancels a drag')

host.style.width = '500px'
host.style.height = '200px'
await new Promise(resolve => setTimeout(resolve, 200))
const resized = frameBox()
check(resized.trackWidth === 500 && resized.trackHeight === 200 && Math.abs(resized.width - 200) < 0.2,
  'Overview resize did not repaint: ' + JSON.stringify({ resized, style: frame.style }))
box = frameBox()
near(box.left, 204, 'Resized frame left')
near(box.top, 56, 'Resized frame top')
near(box.width, 200, 'Resized frame width')
near(box.height, 100, 'Resized frame height')

return 'Mini-map passed'
"""


def main():
    args = SimpleNamespace(width=1280, height=900, print=False, timeout=30)
    handler = functools.partial(ui.Handler, directory=WEB)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/gallery/mini-map.html"
            with tempfile.TemporaryDirectory(prefix="metro-mini-map-") as profile, ui.chromium(browser(), profile) as pipe:
                print(ui.run(pipe, url, SCRIPT, args))
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError) as error:
        raise SystemExit(f"Mini-map failed: {error}") from None
