"""Exercise the station name finder in its standalone gallery page."""

import functools
import os
from pathlib import Path
import shutil
import tempfile
import threading
from types import SimpleNamespace
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import unittest

from ui import chromium, run


HERE = Path(__file__).resolve().parent
WEB = HERE.parent


class NameFinderTest(unittest.TestCase):
    def test_search_ranking_aliases_composition_and_selection(self):
        script = r"""
const root = document.querySelector('[data-name-finder]')
const input = root.querySelector('[data-name-finder-input]')
const resultRows = () => [...root.querySelectorAll('[data-name-finder-result]')]
const setInput = value => {
  input.value = value
  input.dispatchEvent(new Event('input', { bubbles: true }))
}
const rowsFor = async (description, value, count) => {
  setInput(value)
  await waitFor(description, () => resultRows().length === count)
  return resultRows()
}

if (!root || !input) throw Error('The gallery did not mount the finder')

let rows = await rowsFor('exact and fuzzy ranking', 'Metro', 2)
if (rows.map(row => row.dataset.stationId).join(',') !== 'exact-later,fuzzy-first') {
  throw Error('Exact matches must precede one-edit matches')
}
if (rows[0].dataset.nameFinderField !== 'name' || rows[0].dataset.nameFinderText !== 'Metro') {
  throw Error('The result must expose the matched field and original text')
}

rows = await rowsFor('duplicate names', 'central', 2)
if (rows.map(row => row.dataset.stationId).join(',') !== 'central-one,central-two') {
  throw Error('Duplicate names must keep station-table order')
}

rows = await rowsFor('combining accent and spaces', ' C a f e\u0301 ', 1)
if (rows[0].dataset.stationId !== 'accented') throw Error('Combining accents must fold')

rows = await rowsFor('translated name', '河岸', 1)
if (rows[0].dataset.nameFinderField !== 'names.zh' || rows[0].dataset.nameFinderText !== '河岸') {
  throw Error('Translations must be searchable and visible')
}

rows = await rowsFor('old Chinese alias', '旧河岸', 1)
if (rows[0].dataset.nameFinderField !== 'alias' || rows[0].dataset.nameFinderText !== '旧河岸') {
  throw Error('Independent aliases must be searchable and visible')
}

rows = await rowsFor('stable duplicate selection', 'Central', 2)
const selected = []
root.addEventListener('station-select', event => selected.push(event.detail.stationId))
click(rows[1])
await waitFor('station selection event', () => selected.length === 1)
if (selected[0] !== 'central-two') throw Error('Selecting a result must emit its station id')

const beforeComposition = resultRows().map(row => row.dataset.stationId).join(',')
input.dispatchEvent(new CompositionEvent('compositionstart', { data: '中心站' }))
input.value = '中心站'
input.dispatchEvent(new Event('input', { bubbles: true }))
if (resultRows().map(row => row.dataset.stationId).join(',') !== beforeComposition) {
  throw Error('Composition input must wait for compositionend')
}
input.dispatchEvent(new CompositionEvent('compositionend', { data: '中心站' }))
await waitFor('composition search', () => resultRows().length === 1)
if (resultRows()[0].dataset.stationId !== 'central-one') throw Error('Composed input must search on completion')

setInput('')
await waitFor('empty search', () => resultRows().length === 0)
if (!root.querySelector('[data-name-finder-empty]')) throw Error('Empty search must show its empty state')

return JSON.stringify({ selected: selected[0], empty: true })
"""
        browser = os.environ.get("CHROMIUM") or next(
            (shutil.which(name) for name in ("chromium", "chrome-headless-shell", "google-chrome") if shutil.which(name)),
            None,
        )
        if not browser and os.environ.get("PLAYWRIGHT_BROWSERS_PATH"):
            root = Path(os.environ["PLAYWRIGHT_BROWSERS_PATH"])
            browser = next(
                (
                    str(path) for path in root.rglob("*")
                    if path.is_file() and path.name in {"Chromium", "chrome", "chrome-headless-shell"}
                    and path.stat().st_mode & 0o111
                ),
                None,
            )
        if not browser:
            self.skipTest("Set CHROMIUM to a Chromium or Chrome executable")
        args = SimpleNamespace(width=1280, height=800, print=False, timeout=40)

        class Handler(SimpleHTTPRequestHandler):
            def log_message(self, *_):
                pass

        with ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=WEB)) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                with tempfile.TemporaryDirectory(prefix="metro-name-finder-") as profile:
                    with chromium(browser, profile) as pipe:
                        result = run(
                            pipe,
                            f"http://127.0.0.1:{server.server_port}/gallery/name-finder.html",
                            script,
                            args,
                        )
            finally:
                server.shutdown()
                thread.join()
        self.assertEqual(result, '{"selected":"central-two","empty":true}')


if __name__ == "__main__":
    unittest.main()
