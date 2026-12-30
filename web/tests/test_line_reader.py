"""Read the gallery's itineraries and check what Chromium exposes to a screen reader."""

import functools
from http.server import ThreadingHTTPServer
import json
from pathlib import Path
import tempfile
import threading
from types import SimpleNamespace
import unittest

from test_wipe_view import browser
from ui import Handler, chromium, run


WEB = Path(__file__).resolve().parents[1]


EXERCISE = """
const reader = document.querySelector('#reader')
if (!reader?.querySelector('ol')) throw Error('The gallery did not mount the line reader')
const all = selector => [...reader.querySelectorAll(selector)]
const [line, direction] = all('select')
const [next, start] = all('button')
const status = reader.querySelector('[role="status"]')
const stops = () => all('ol > li')
const names = () => all('ol').map(list => [...list.querySelectorAll('h4')].map(h => h.textContent))

function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': expected ' + JSON.stringify(expected) + ', got ' + JSON.stringify(actual))
  }
}
function choose(select, text) {
  select.focus()
  const option = [...select.options].find(item => item.textContent === text)
  if (!option) throw Error('Missing option ' + text)
  select.value = option.value
  select.dispatchEvent(new Event('change', { bubbles: true }))
  equal('selection keeps focus', document.activeElement === select, true)
  equal('reset position', stops().indexOf(reader.querySelector('[aria-current="step"]')), 0)
  const title = line.selectedOptions[0].text + ' · ' + direction.selectedOptions[0].text
  equal('selected itinerary', reader.querySelector('h2').textContent, title)
  equal('reset progress', status.textContent.startsWith(title) && status.textContent.includes('Stop 1 of '), true)
}
function transfers(index, expected) {
  equal('transfers at visit ' + index,
    [...stops()[index].querySelectorAll('p')].map(p => p.textContent), expected)
}
async function jump(button, index, progress) {
  button.scrollIntoView({ block: 'center' })
  click(button)
  await waitFor(progress, () => status.textContent.includes(progress))
  equal('focus after ' + progress, document.activeElement === stops()[index], true)
  equal('only current stop', all('[aria-current="step"]').map(li => stops().indexOf(li)), [index])
}

const trunk = ['Pier', 'Slipway', 'Market (west)', 'Junction']
const bay = [[...trunk, 'Beacon'], [...trunk, 'Bluff']]
equal('heading hierarchy in reading order',
  [...document.querySelectorAll('h1, h2, h3, h4')].map(h => h.tagName),
  ['H1', 'H2', ...bay.flatMap(path => ['H3', ...path.map(() => 'H4')])])
equal('separate branch itineraries', names(), bay)
equal('branch headings', all('h3').map(h => h.textContent),
  ['Branch 1 · Pier to Beacon', 'Branch 2 · Pier to Bluff'])
equal('branch note on the common trunk', stops()[3].innerText.includes('Shared by branches 1 and 2.'), true)
equal('no branch note past the fork', stops()[4].innerText.includes('Shared'), false)
transfers(0, ['No transfers.'])
transfers(2, ['Walk to Wharf for Quay Tram.'])
transfers(3, ['Transfer to Ring Line and Quay Tram.', 'Walk to Court for Hillside Line.'])
transfers(7, ['Walk to Wharf for Quay Tram.'])
transfers(9, ['Transfer to Hillside Line.'])
await jump(next, 2, 'Branch 1. Stop 3 of 5. Market (west)')
await jump(next, 3, 'Branch 1. Stop 4 of 5. Junction')
await jump(next, 7, 'Branch 2. Stop 3 of 5. Market (west)')
await jump(start, 0, 'Branch 1. Stop 1 of 5. Pier')

choose(direction, 'Reverse')
equal('reverse each branch independently', names(), bay.map(path => [...path].reverse()))
equal('reverse headings', all('h3').map(h => h.textContent),
  ['Branch 1 · Beacon to Pier', 'Branch 2 · Bluff to Pier'])
await jump(next, 1, 'Branch 1. Stop 2 of 5. Junction')
await jump(start, 0, 'Branch 1. Stop 1 of 5. Beacon')

choose(line, 'Ring Line')
equal('new line starts forward', direction.selectedOptions[0].textContent, 'Forward')
equal('one lap', names(), [['Junction', 'Museum', 'Market (east)', 'Gardens']])
equal('loop heading', all('h3')[0].textContent, 'Loop from Junction via Museum')
equal('explicit return', stops()[3].innerText.includes('Loop returns to Junction.'), true)
transfers(0, ['Transfer to Bay Line and Quay Tram.', 'Walk to Court for Hillside Line.'])
transfers(2, ['Transfer to Hillside Line.'])
await jump(next, 2, 'Stop 3 of 4. Market (east)')
await jump(next, 3, 'Stop 4 of 4. Gardens')
await jump(next, 3, 'No more transfers.')
await jump(start, 0, 'Stop 1 of 4. Junction')
choose(direction, 'Reverse')
equal('reverse from the same origin', names(), [['Junction', 'Gardens', 'Market (east)', 'Museum']])
equal('reverse loop heading', all('h3')[0].textContent, 'Loop from Junction via Gardens')
equal('reverse return', stops()[3].innerText.includes('Loop returns to Junction.'), true)

choose(line, 'Hillside Line')
const hillside = ['Bluff', 'Market (east)', 'Tower', 'Market (east)', 'Court']
equal('turnback keeps both visits', names(), [hillside])
equal('turnback at Tower', stops()[2].innerText.includes('Turns back here.'), true)
transfers(1, ['Transfer to Ring Line.'])
transfers(3, ['Transfer to Ring Line.'])
transfers(4, ['Walk to Junction for Bay Line, Ring Line, and Quay Tram.'])
await jump(next, 1, 'Stop 2 of 5. Market (east)')
await jump(next, 3, 'Stop 4 of 5. Market (east)')
await jump(next, 4, 'Stop 5 of 5. Court')
choose(direction, 'Reverse')
equal('reverse retains both visits', names(), [hillside.reverse()])
await jump(next, 1, 'Stop 2 of 5. Market (east)')

choose(line, 'Quay Tram')
equal('an out-and-back keeps the final visit', names(),
  [['Wharf', 'Junction', 'Gardens', 'Junction', 'Wharf']])
equal('return trip heading', all('h3')[0].textContent, 'Return trip from Wharf via Junction')
transfers(0, ['Walk to Market (west) for Bay Line.'])
transfers(4, ['Walk to Market (west) for Bay Line.'])
await jump(next, 1, 'Stop 2 of 5. Junction')
await jump(next, 2, 'Stop 3 of 5. Gardens')
await jump(next, 3, 'Stop 4 of 5. Junction')
await jump(next, 4, 'Stop 5 of 5. Wharf')
await jump(next, 4, 'No more transfers.')
choose(line, 'Bay Line')
equal('forward after changing lines', names(), bay)
await jump(next, 2, 'Branch 1. Stop 3 of 5. Market (west)')
return 'passed'
"""


def accessible_nodes(pipe, url):
    """Inspect computed names on the same page after the last jump."""
    pending = bytearray()

    def request(number, method, session=None, **params):
        message = dict(id=number, method=method, params=params)
        if session:
            message["sessionId"] = session
        pipe.sendall(json.dumps(message).encode() + b"\0")
        while True:
            while 0 not in pending:
                data = pipe.recv(65536)
                if not data:
                    raise RuntimeError("Chromium closed before returning the accessibility tree")
                pending.extend(data)
            raw, _, rest = pending.partition(b"\0")
            pending[:] = rest
            reply = json.loads(raw)
            if reply.get("id") == number:
                if "error" in reply:
                    raise RuntimeError(reply["error"]["message"])
                return reply["result"]

    targets = request(1, "Target.getTargets")["targetInfos"]
    page = next(target for target in targets if target["url"] == url)
    session = request(2, "Target.attachToTarget", targetId=page["targetId"], flatten=True)["sessionId"]
    tree = request(3, "Accessibility.getFullAXTree", session)
    return [node for node in tree["nodes"] if not node["ignored"]]


class LineReaderTest(unittest.TestCase):
    def test_gallery(self):
        args = SimpleNamespace(width=1100, height=800, timeout=40, print=False)
        handler = functools.partial(Handler, directory=WEB)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/line-reader.html"
                with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, chromium(browser(), profile) as pipe:
                    self.assertEqual(run(pipe, url, EXERCISE, args), "passed")
                    nodes = accessible_nodes(pipe, url)
            finally:
                server.shutdown()
                thread.join()

        def names(role):
            return [node["name"]["value"] for node in nodes if node["role"]["value"] == role]

        self.assertEqual(names("combobox"), ["Line", "Direction"])
        self.assertEqual(names("button"), ["Next transfer", "Back to start"])
        self.assertEqual(names("status"), ["Reading progress"])
        status = next(node for node in nodes if node["role"]["value"] == "status")
        properties = {p["name"]: p["value"]["value"] for p in status["properties"]}
        self.assertEqual(properties["live"], "polite")
        self.assertTrue(properties["atomic"])
        self.assertEqual(names("list"), ["Branch 1 · Pier to Beacon", "Branch 2 · Pier to Bluff"])
        self.assertIn("Bay Line · Forward", names("heading"))
        focused = [node for node in nodes if node["role"]["value"] == "listitem"
                   and any(p["name"] == "focused" and p["value"]["value"] for p in node["properties"])]
        self.assertEqual([node["name"]["value"] for node in focused], ["Market (west)"])
        self.assertIn("Walk to Wharf for Quay Tram.", focused[0]["description"]["value"])


if __name__ == "__main__":
    unittest.main()
