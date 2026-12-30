"""Drive the standalone ride widget through the gallery's station buttons."""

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
            for path in sorted(Path(cache).glob(f"chromium*/**/{name}"), reverse=True):
                if path.is_file() and os.access(path, os.X_OK):
                    return str(path)
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if executable := shutil.which(name):
            return executable
    raise RuntimeError("No installed Chromium found")


EXERCISE = """
const ride = document.querySelector('[data-ride-keys]')
if (!ride) throw Error('The gallery did not mount the ride widget')
const status = () => ride.querySelector('[role="status"][aria-live="polite"][aria-atomic="true"]')
const back = ride.querySelector('[data-back]')
const names = {
  wharf: '码头', market: '鱼市', cape: '灯塔', bay: '东湾', hill: '青山',
  garden: '公园', bridge: '南桥', island: '离岛', beach: '沙滩', pier: '码头',
}
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': expected ' + JSON.stringify(expected) + ', got ' + JSON.stringify(actual))
  }
}
function announcement(...parts) {
  for (const part of parts) {
    if (!status().innerText.includes(part)) throw Error('Missing ' + part + ' in ' + status().innerText)
  }
}
function check(key, line, path, stop, id, focus) {
  const current = ride.querySelectorAll('[aria-current="step"]')
  equal(key + ' current stops', current.length, 1)
  const { lineId, pathIndex, stopIndex, stationId } = current[0].dataset
  equal(key + ' position', [lineId, pathIndex, stopIndex, stationId], [line, String(path), String(stop), id])
  equal(key + ' label', current[0].innerText.trim(), names[id])
  equal(key + ' tab stop', current[0].tabIndex, 0)
  for (const row of ride.querySelectorAll('[role="group"]')) {
    equal(key + ' one tab stop in ' + row.ariaLabel, row.querySelectorAll('[tabindex="0"]').length, 1)
  }
  equal(key + ' focus', document.activeElement === (focus ?? current[0]), true)
  equal(key + ' announced station', status().querySelector('[data-station]').innerText, names[id])
  announcement('第 ' + (stop + 1) + ' 站')
}
function send(key, handled, options = {}) {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...options })
  document.activeElement.dispatchEvent(event)
  equal(key + ' handled', event.defaultPrevented, handled)
}
function press(key, ...expected) {
  send(key, true)
  check(key, ...expected)
}

ride.querySelector('[aria-current="step"]').focus()
check('start', 'H', 0, 0, 'wharf')
press('ArrowLeft', 'H', 0, 0, 'wharf')
announcement('终点')
equal('no history at start', back.disabled, true)
press('ArrowRight', 'H', 0, 1, 'market')
announcement('往东湾方向', '下一站灯塔', '可换乘城环线', '本线其他交路')
press('ArrowRight', 'H', 0, 2, 'cape')
press('ArrowRight', 'H', 0, 3, 'market')
announcement('下一站东湾')
press('ArrowRight', 'H', 0, 4, 'bay')
announcement('终点')
press('ArrowRight', 'H', 0, 4, 'bay')
press('Backspace', 'H', 0, 3, 'market')
announcement('往东湾方向')

// The shared segment is reversed on the second branch.
press('ArrowDown', 'H', 1, 1, 'market')
announcement('往码头方向')
press('ArrowRight', 'H', 1, 2, 'wharf')
press('ArrowLeft', 'H', 1, 1, 'market')
announcement('往青山方向')
press('ArrowLeft', 'H', 1, 0, 'hill')
press('ArrowLeft', 'H', 1, 0, 'hill')
announcement('终点')
press('Backspace', 'H', 1, 1, 'market')
announcement('往青山方向')
press('ArrowUp', 'H', 0, 3, 'market')
press('Backspace', 'H', 1, 1, 'market')
announcement('往青山方向')
press('Backspace', 'H', 1, 2, 'wharf')
press('Backspace', 'H', 1, 1, 'market')
press('Backspace', 'H', 0, 3, 'market')

// Wrap in both directions, with just one stop at the seam.
press('ArrowUp', 'C', 0, 0, 'market')
equal('one transfer per line', status().innerText.split('港湾线').length - 1, 1)
announcement('可换乘港湾线')
press('ArrowLeft', 'C', 0, 2, 'bridge')
announcement('反向环行', '下一站公园')
press('ArrowRight', 'C', 0, 0, 'market')
announcement('正向环行', '下一站公园')
press('ArrowRight', 'C', 0, 1, 'garden')
press('ArrowRight', 'C', 0, 2, 'bridge')
press('ArrowRight', 'C', 0, 0, 'market')
equal('loop has no terminus', status().innerText.includes('终点'), false)
press('ArrowDown', 'H', 0, 3, 'market')
press('ArrowLeft', 'H', 0, 2, 'cape')
press('ArrowLeft', 'H', 0, 1, 'market')
press('ArrowDown', 'H', 1, 1, 'market')
press('Backspace', 'H', 0, 1, 'market')
announcement('往码头方向')

// Enter an unrelated route explicitly. Neither proximity nor a walking link is a service.
const island = ride.querySelector('[data-station-id="island"]')
click(island)
await waitFor('island focus', () => document.activeElement === island)
check('click', 'S', 0, 0, 'island')
press('ArrowDown', 'S', 0, 0, 'island')
press('ArrowRight', 'S', 0, 1, 'beach')
press('ArrowUp', 'S', 0, 1, 'beach')
press('ArrowRight', 'S', 0, 1, 'beach')
announcement('终点', '无换乘')
press('Backspace', 'S', 0, 0, 'island')
click(back)
await waitFor('back to the first market visit', () => document.activeElement?.dataset.stationId === 'market')
check('click back', 'H', 0, 1, 'market')

send('ArrowRight', false, { altKey: true })
check('modified key', 'H', 0, 1, 'market')
send('Tab', false)
check('Tab', 'H', 0, 1, 'market')
const outside = document.createElement('input')
document.body.append(outside)
outside.focus()
for (const key of ['ArrowRight', 'ArrowLeft', 'ArrowUp', 'ArrowDown', 'Backspace']) {
  send(key, false)
  check(key + ' outside', 'H', 0, 1, 'market', outside)
}

// The isolated stop shares a name and coordinates with a different station.
const { mountRideKeys } = await import('../src/widgets/ride-keys.js')
mountRideKeys(ride, {
  name: '渡口',
  stations: ['wharf', 'pier', 'bay'].map(id => ({ id, name: names[id], lon: 121, lat: 31 })),
  lines: [{ id: 'F', name: '渡口线', color: '#135790', paths: [[], ['pier'], ['wharf', 'bay']] }],
})
check('mount without taking focus', 'F', 1, 0, 'pier', outside)
ride.querySelector('[aria-current="step"]').focus()
for (const key of ['ArrowLeft', 'ArrowRight', 'ArrowDown', 'ArrowUp', 'Backspace']) {
  press(key, 'F', 1, 0, 'pier')
  announcement('终点', '无换乘')
}
equal('blocked moves create no history', ride.querySelector('[data-back]').disabled, true)
return 'passed'
"""


class RideKeysTest(unittest.TestCase):
    def test_gallery(self):
        args = SimpleNamespace(width=1280, height=800, print=False, timeout=40)
        handler = functools.partial(Handler, directory=WEB)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/ride-keys.html"
                with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, chromium(browser(), profile) as pipe:
                    self.assertEqual(run(pipe, url, EXERCISE, args), "passed")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
