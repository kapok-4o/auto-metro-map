"""Exercise the standalone map comparison in Chromium."""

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


SCRIPT = """
function check(condition, message) {
  if (!condition) throw Error(message)
}
const host = document.querySelector('#comparison')
check(host, 'The gallery page must include the comparison')
const slider = host.querySelector('[role="slider"]')
check(slider && host.querySelectorAll('.wipe-layer svg').length === 2, 'Mount two maps and a slider')
check(slider.tabIndex === 0 && slider.getAttribute('aria-label'), 'The divider needs a name and keyboard focus')
check(slider.getAttribute('aria-valuemin') === '0' && slider.getAttribute('aria-valuemax') === '100',
  'The range must cover the whole map')
const before = slider.querySelector('svg[data-version="before"]')
const after = slider.querySelector('svg[data-version="after"]')
check(before.dataset.origin === '-8 -4' && after.dataset.origin === '-3 -2', 'Different negative grid origins')
check(before.dataset.cell === '40' && after.dataset.cell === '64', 'Different grid scales')
check(!before.querySelector('[data-station="Gardens"]') && after.querySelector('[data-station="Gardens"]'),
  'Only the later map should include the extension')

function near(actual, expected, label) {
  check(Math.abs(actual - expected) < 0.1, label + ': expected ' + expected + ', got ' + actual)
}

function inspect(value, swapped = false) {
  const left = swapped ? 'After' : 'Before'
  const right = swapped ? 'Before' : 'After'
  const a = left + ' ' + value + '%'
  const b = right + ' ' + (100 - value) + '%'
  check(slider.getAttribute('aria-valuenow') === String(value), 'Divider at ' + value)
  check(slider.getAttribute('aria-valuetext') === a + ' on the left, ' + b + ' on the right', 'Announce both sides')
  check(host.querySelector('.wipe-left').textContent === a && host.querySelector('.wipe-right').textContent === b,
    'Visible labels must match the slider')

  // The original drawings together cover [-12, 12] x [-6, 6] in grid units.
  const box = slider.getBoundingClientRect()
  const scale = Math.min(box.width / 24, box.height / 12)
  for (const map of [before, after]) {
    for (const [name, x, y] of [['Central', -2, -1.25], ['Eastgate', 9.5, 1.25]]) {
      const station = map.querySelector('[data-station="' + name + '"]').getBoundingClientRect()
      near(station.left + station.width / 2, box.left + box.width / 2 + x * scale, name + ' x')
      near(station.top + station.height / 2, box.top + box.height / 2 + y * scale, name + ' y')
    }
  }

  const edge = box.width * value / 100
  const line = slider.querySelector('.wipe-divider').getBoundingClientRect()
  near(line.left + line.width / 2, box.left + edge, 'Divider position')
  // Browser hit testing respects the actual clip, even over empty paper.
  for (const x of [1, edge - 1, edge + 1, box.width - 1]) {
    if (x <= 0 || x >= box.width) continue
    const layers = document.elementsFromPoint(box.left + x, box.top + box.height / 3)
    const visible = layers.find(element => element.classList.contains('wipe-layer'))
    const expected = x < edge ? left : right
    check(visible?.querySelector('svg').dataset.version === expected.toLowerCase(), 'Wrong map at x=' + x)
  }
}

function key(key) {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })
  document.activeElement.dispatchEvent(event)
  check(event.defaultPrevented, key + ' should control the slider without scrolling')
}

inspect(50)
host.style.width = '600px'
slider.style.height = '360px'
slider.focus()
near(slider.getBoundingClientRect().width, 600, 'Narrow viewport')
inspect(50)
key('Home')
inspect(0)
key('ArrowLeft')
inspect(0)
key('ArrowUp')
inspect(1)
key('End')
inspect(100)
key('ArrowRight')
inspect(100)
key('ArrowDown')
inspect(99)

// Move during a real press so the browser assigns a captured pointer.
const central = before.querySelector('[data-station="Central"]')
const start = central.getBoundingClientRect()
let drag
slider.addEventListener('pointerdown', event => {
  const rect = slider.getBoundingClientRect()
  drag = { id: event.pointerId, values: [slider.getAttribute('aria-valuenow')] }
  for (const fraction of [-0.1, 1.1, 0.37]) {
    slider.dispatchEvent(new PointerEvent('pointermove', {
      pointerId: drag.id, clientX: rect.left + rect.width * fraction, buttons: 1, isPrimary: true
    }))
    drag.values.push(slider.getAttribute('aria-valuenow'))
  }
  drag.station = central.getBoundingClientRect()
}, { once: true })
click(slider)
await waitFor('drag release', () => drag && !slider.hasPointerCapture(drag.id))
check(drag.values.join() === '50,0,100,37', 'Clamp the drag at both edges')
near(drag.station.left, start.left, 'Fixed station x during drag')
near(drag.station.top, start.top, 'Fixed station y during drag')
inspect(37)
slider.dispatchEvent(new PointerEvent('pointermove', { pointerId: drag.id, clientX: 0, isPrimary: true }))
inspect(37)
host.style.width = '940px'
near(slider.getBoundingClientRect().width, 940, 'Wider viewport')
inspect(37)
const swap = host.querySelector('button')
click(swap)
await waitFor('swapped labels', () => host.querySelector('.wipe-left').textContent.startsWith('After'))
inspect(37, true)
slider.focus()
key('ArrowRight')
inspect(38, true)
key('ArrowLeft')
inspect(37, true)
key('End')
inspect(100, true)
key('Home')
inspect(0, true)
click(slider)
await waitFor('centered divider', () => slider.getAttribute('aria-valuenow') === '50')
inspect(50, true)
click(swap)
await waitFor('original sides', () => host.querySelector('.wipe-left').textContent.startsWith('Before'))
inspect(50)
return 'Wipe view passed'
"""


def main():
    args = SimpleNamespace(width=1280, height=900, print=False, timeout=30)
    handler = functools.partial(ui.Handler, directory=WEB)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/gallery/wipe-view.html"
            with tempfile.TemporaryDirectory(prefix="metro-wipe-") as profile, ui.chromium(browser(), profile) as pipe:
                print(ui.run(pipe, url, SCRIPT, args))
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError) as error:
        raise SystemExit(f"Wipe view failed: {error}") from None
