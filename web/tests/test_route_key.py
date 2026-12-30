"""Check the route key in the standalone gallery with headless Chromium."""

import functools
from http.server import ThreadingHTTPServer
import json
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
        for binary in ("chrome-headless-shell", "chrome", "Chromium"):
            for path in Path(cache).glob(f"chromium*/*/{binary}"):
                if path.is_file() and os.access(path, os.X_OK):
                    return str(path)
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if path := shutil.which(name):
            return path
    raise RuntimeError("No installed Chromium found")


CHECKS = """
const key = document.querySelector('#key')
if (!key?.querySelector('button[aria-expanded]')) throw Error('Route key did not mount')
const all = selector => [...key.querySelectorAll(selector)]
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': got ' + JSON.stringify(actual) + ', expected ' + JSON.stringify(expected))
  }
}
const groups = all('[data-mode]')
const rows = group => [...group.querySelectorAll('button[data-line-id]')]
const order = group => rows(group).map(button => button.dataset.lineId)
"""

GALLERY = CHECKS + """
equal('nonempty modes', groups.map(group => group.dataset.mode), ['metro', 'rail', 'tram'])
equal('natural order including missing mode', order(groups[0]), ['harbor', 'market', 'loop'])
equal('rail', order(groups[1]), ['airport'])
equal('tram', order(groups[2]), ['quay'])
equal('route labels and unique stops', all('button[data-line-id]').map(button => [
  button.querySelector('.short').textContent, button.querySelector('.name').textContent,
  button.querySelector('.stops').textContent,
]), [
  ['2', 'Harbor', '5 stops'],
  ['2', 'Market Street', '4 stops'],
  ['10', 'Old Town Loop', '8 stops'],
  ['R2', 'Bayhaven International Airport & North Shore', '4 stops'],
  ['T1', 'Quayside', '3 stops'],
])
for (const row of all('[data-line-id]')) {
  const stripe = row.querySelector('.swatch')
  const path = document.querySelector('[data-line="' + row.dataset.lineId + '"]')
  equal('visible swatch', stripe.offsetWidth > 0 && stripe.offsetHeight > 0, true)
  equal('line color', getComputedStyle(stripe).backgroundColor, getComputedStyle(path).stroke)
}

const toggles = all('button[aria-expanded]')
equal('named disclosures', toggles.map(button => button.textContent), ['Metro', 'Rail', 'Tram'])
function expanded(button) {
  const list = document.getElementById(button.getAttribute('aria-controls'))
  const visible = list.checkVisibility()
  equal('disclosure state', button.getAttribute('aria-expanded'), String(visible))
  equal('controlled list', list.querySelector('[data-line-id]') !== null, true)
  return visible
}
equal('initial groups', toggles.map(expanded), [true, true, true])
const events = []
document.addEventListener('line-select', event => events.push(event.detail.lineId))
const selection = () => all('[data-line-id][aria-pressed=true]').map(row => row.dataset.lineId)
const [harbor, market] = rows(groups[0])
click(market)
await waitFor('select second 2', () => events.length)
equal('unique id', events, ['market'])
equal('selection', selection(), ['market'])
equal('map highlight', [...document.querySelectorAll('[data-line]')]
  .filter(path => getComputedStyle(path).opacity === '1').map(path => path.dataset.line), ['market'])
click(toggles[1])
await waitFor('collapse rail', () => !expanded(toggles[1]))
equal('independent groups', toggles.map(expanded), [true, false, true])

// Activate sort without moving focus to it. The focused and selected lines differ.
harbor.focus()
key.querySelector('[data-sort=stops]').click()
equal('most stops first', order(groups[0]), ['loop', 'harbor', 'market'])
equal('focused line after moving', document.activeElement === harbor, true)
equal('selected line after moving', selection(), ['market'])
equal('collapsed group after moving', expanded(toggles[1]), false)
const number = key.querySelector('[data-sort=number]')
click(number)
await waitFor('number sort', () => number.getAttribute('aria-pressed') === 'true')
equal('number order', order(groups[0]), ['harbor', 'market', 'loop'])
equal('focus stays on sort control', document.activeElement === number, true)
equal('no extra selections', events, ['market'])

toggles[0].focus()
window.keyState = () => [
  document.activeElement.dataset.lineId || document.activeElement.textContent,
  toggles.map(expanded), selection(), events,
]
return 'passed'
"""

NARROW = CHECKS + """
const longName = key.querySelector('[data-line-id=airport] .name')
equal('long name wraps', longName.offsetHeight > parseFloat(getComputedStyle(longName).lineHeight), true)
equal('no clipping', longName.scrollWidth <= longName.clientWidth, true)
equal('no horizontal scrolling', document.documentElement.scrollWidth <= innerWidth, true)

const { mountRouteKey } = await import('/src/widgets/route-key.js')
const map = {
  lines: [
    { id: 'outer', mode: 'monorail', short: 'A10', name: 'Outer', color: '#234567' },
    { id: 'local', mode: 'monorail', short: 'A2', name: 'Local', color: '#765432' },
    { id: 'inner', mode: 'monorail', short: 'A2', name: 'Inner', color: '#334455' },
  ],
  stations: [
    { id: 'pier', lines: [1, 2] }, { id: 'pier', lines: [1] }, { id: 'hill', lines: [2] },
  ],
  tracks: [{ lines: [0, 1, 2] }],
}
const before = structuredClone(map)
mountRouteKey(key, map)
equal('omit empty groups', all('[data-mode]').map(group => group.dataset.mode), ['monorail'])
equal('split markers and passing service', all('.stops').map(span => span.textContent),
  ['1 stop', '2 stops', '0 stops'])
key.querySelector('[data-sort=stops]').click()
equal('sort split stops', order(key), ['inner', 'local', 'outer'])
key.querySelector('[data-sort=number]').click()
equal('restore tied badges in source order', order(key), ['local', 'inner', 'outer'])
equal('source unchanged', map, before)
mountRouteKey(key, { lines: [
  { id: 'B', name: 'Branch', color: '#438087', paths: [['x', 'y', 'z', 'x'], ['x', 'y', 'w']] },
] })
equal('missing fields and overlapping paths', [
  key.querySelector('[data-mode]').dataset.mode, key.querySelector('.short').textContent,
  key.querySelector('.stops').textContent,
], ['metro', 'B', '4 stops'])
mountRouteKey(key, { lines: [] })
equal('empty network', [all('button').length, key.textContent.trim()], [0, 'No lines to show.'])
return 'passed'
"""


def press_keys(pipe, url, keys):
    """ui.run binds only mouse clicks. Send real key presses to the same page."""
    session = None
    sequence = 0
    pending = bytearray()

    def call(method, **params):
        nonlocal pending, sequence
        sequence += 1
        command = dict(id=sequence, method=method, params=params)
        if session:
            command["sessionId"] = session
        pipe.sendall(json.dumps(command).encode() + b"\0")
        while True:
            while 0 not in pending:
                data = pipe.recv(65536)
                if not data:
                    raise RuntimeError("Chromium closed the debugging pipe")
                pending.extend(data)
            record, _, pending = pending.partition(b"\0")
            reply = json.loads(record)
            if reply.get("id") == sequence:
                if "error" in reply:
                    raise RuntimeError(reply["error"]["message"])
                return reply["result"]

    target = next(t for t in call("Target.getTargets")["targetInfos"] if t["url"] == url)
    session = call("Target.attachToTarget", targetId=target["targetId"], flatten=True)["sessionId"]
    for code in keys:
        key, number, text = {"Enter": ("Enter", 13, "\r"), "Tab": ("Tab", 9, ""), "Space": (" ", 32, " ")}[code]
        for action in ("keyDown", "keyUp"):
            call("Input.dispatchKeyEvent", type=action, key=key, code=code, windowsVirtualKeyCode=number,
                 text=text if action == "keyDown" else "")
        result = call("Runtime.evaluate", expression="window.keyState()", returnByValue=True)
        if "exceptionDetails" in result:
            raise RuntimeError(result["exceptionDetails"]["exception"]["description"])
        yield result["result"]["value"]


class RouteKeyTest(unittest.TestCase):
    def test_gallery(self):
        args = SimpleNamespace(width=1280, height=900, print=False, timeout=40)
        with ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=WEB)) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/route-key.html"
                with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, chromium(browser(), profile) as pipe:
                    self.assertEqual(run(pipe, url, GALLERY, args), "passed")
                    both_closed = [False, False, True]
                    rail_open = [False, True, True]
                    picked = ["market"]
                    keys = ["Enter", "Tab", "Space", "Tab", "Enter", "Tab", "Tab", "Space"]
                    self.assertEqual(list(press_keys(pipe, url, keys)), [
                        ["Metro", both_closed, picked, picked],
                        ["Rail", both_closed, picked, picked],
                        ["Rail", rail_open, picked, picked],
                        ["airport", rail_open, picked, picked],
                        ["airport", rail_open, ["airport"], ["market", "airport"]],
                        ["Tram", rail_open, ["airport"], ["market", "airport"]],
                        ["quay", rail_open, ["airport"], ["market", "airport"]],
                        ["quay", rail_open, ["quay"], ["market", "airport", "quay"]],
                    ])
                    args.width = 360
                    self.assertEqual(run(pipe, url, NARROW, args), "passed")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
