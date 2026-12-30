"""Check the standalone station-name comparison in a local Chromium."""

import functools
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import tempfile
import threading
from types import SimpleNamespace
import unittest

import ui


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
    raise RuntimeError("No local Chromium found")


SCRIPT = r"""
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': got ' + JSON.stringify(actual) + ', expected ' + JSON.stringify(expected))
  }
}
const root = document.querySelector('[data-name-switch]')
if (!root) throw Error('The gallery did not mount the station-name comparison')
const one = selector => root.querySelector(selector)
const ids = selector => [...root.querySelectorAll(selector)].map(node => node.dataset.stationId)
const rows = () => ids('tbody tr:not([hidden])')
const row = id => one(`tbody [data-station-id="${id}"]`)
const marker = id => one(`.diagram [data-station-id="${id}"]`)
const label = id => marker(id).querySelector('bdi')
const columns = () => [...root.querySelectorAll('select')].map(select => select.value)
const languages = () => [...one('select').options].map(option => option.value)
const names = id => [...row(id).querySelectorAll('td bdi')].map(node => node.textContent)
const same = id => row(id).cells[0].innerText.includes('同文')
const missing = (id, column) => row(id).cells[column].innerText.includes('缺译 · 回退原文')
function selection(...expected) {
  equal('current map station', ids('.diagram [aria-current=true]'), expected)
  equal('current table station', ids('tbody [aria-current=true]'), expected)
}
function inView(target) {
  const { x, y, width, height } = target.getBoundingClientRect()
  const hit = document.elementFromPoint(x + width / 2, y + height / 2)
  equal('selected station in view', target.contains(hit), true)
}
function choose(control, value) {
  control.value = value
  control.dispatchEvent(new Event('change', { bubbles: true }))
  equal('selected option', control.value, value)
}
function search(value) {
  const input = one('input[type=search]')
  input.value = value
  input.dispatchEvent(new Event('input', { bubbles: true }))
}
async function press(target, description, done) {
  target.scrollIntoView({ block: 'center' })
  click(target)
  await waitFor(description, done)
}

const city = document.querySelector('#city')
const [left, right] = root.querySelectorAll('select')
const differences = one('input[type=checkbox]')
const stops = ['A01', 'A02', 'A03', 'A04', 'A05', 'B01', 'B02', 'B03', 'B04']
equal('all stations', rows(), stops)
equal('map stations', ids('.diagram button'), stops)
equal('distinct codes, excluding blank keys', languages(), ['', 'ar', 'en', 'en-GB', 'local'])
equal('initial languages', columns(), ['', 'en'])
equal('local and translated names', names('A01'), ['灯塔', 'Lighthouse'])
equal('whitespace falls back', names('B01'), ['海堤', '海堤'])
equal('fallback status', [same('B01'), missing('B01', 1), missing('B01', 2)], [true, false, true])
equal('identical explicit translation', [same('A05'), missing('A05', 2)], [true, false])
equal('no translations', names('B04'), ['旧港', '旧港'])
selection()
choose(left, 'local')
equal('local key is distinct from original', names('A01'), ['燈塔', 'Lighthouse'])
choose(left, '')
choose(right, 'en-GB')
equal('exact region', names('A01'), ['灯塔', 'Beacon'])
equal('no implicit base language', names('A02'), ['北埠', '北埠'])
equal('region fallback marked', missing('A02', 2), true)

choose(right, 'en')
equal('duplicate translations', [names('A02'), names('A04')], [['北埠', 'Harbour'], ['南埠', 'Harbour']])
await press(row('A02').cells[2], 'table to map', () => marker('A02').ariaCurrent === 'true')
selection('A02')
inView(marker('A02'))
await press(marker('A04'), 'map to table', () => row('A04').ariaCurrent === 'true')
selection('A04')
inView(row('A04'))
equal('selected original name', one('figure output').innerText, 'A04 原名 南埠')
choose(right, 'ar')
selection('A04')
equal('Arabic translation', names('A04'), ['南埠', 'الميناء الجنوبي'])
equal('isolated RTL text', getComputedStyle(row('A04').cells[2].querySelector('bdi')).direction, 'rtl')
await press(one('.swap'), 'exchange languages', () => left.value === 'ar')
selection('A04')
equal('exchanged controls', columns(), ['ar', ''])
equal('exchanged headings', [...root.querySelectorAll('thead th')].slice(1).map(th => th.innerText),
  [left.selectedOptions[0].text, '原名'])
equal('exchanged names', names('A04'), ['الميناء الجنوبي', '南埠'])
equal('map follows left column', [label('A04').innerText, getComputedStyle(label('A04')).direction],
  ['الميناء الجنوبي', 'rtl'])
equal('left fallback', [missing('B02', 1), missing('B02', 2)], [true, false])

choose(left, 'en')
choose(right, 'en-GB')
equal('two translations', names('A01'), ['Lighthouse', 'Beacon'])
equal('both missing', [missing('B04', 1), missing('B04', 2)], [true, true])
await press(differences, 'only differences', () => differences.checked)
equal('compare displayed values including fallback', rows(), ['A01', 'A02', 'A04', 'B02', 'B03'])
selection('A04')
choose(left, '')
equal('recompute differences after language change', rows(), ['A01', 'A03'])
selection('A04')
await press(marker('B01'), 'reveal filtered station', () => !row('B01').hidden)
equal('clear conflicting filter', differences.checked, false)
selection('B01')
inView(row('B01'))
search('harbour')
equal('search only the current names', rows(), [])
choose(left, 'en')
equal('matching duplicate translations', rows(), ['A02', 'A04'])
await press(row('A04'), 'select second matching station', () => marker('A04').ariaCurrent === 'true')
selection('A04')

choose(city, 'cape')
selection()
equal('new city rows', rows(), ['A04', 'A06', 'A07'])
equal('new city map', ids('.diagram button'), rows())
equal('new language choices', languages(), ['', 'de-AT', 'ja'])
equal('fresh defaults', columns(), ['', 'de-AT'])
equal('cleared query', one('input[type=search]').value, '')
equal('reused ID with literal markup', names('A04'), ['松桥 <West>', 'Kiefernsteg'])
equal('map original', label('A04').innerText, '松桥 <West>')
await press(marker('A04'), 'new city selection', () => row('A04').ariaCurrent === 'true')
selection('A04')
equal('selected text', one('figure output').innerText, 'A04 原名 松桥 <West>')
const query = '<img src=x> & <em>station</em>'
search(query)
equal('no results', rows(), [])
equal('query shown literally', one('.listing output').innerText.includes(query), true)
equal('no elements from data or query', one('west, img, em'), null)
await press(marker('A06'), 'reveal a station outside the search', () => !row('A06').hidden)
selection('A06')
equal('clear conflicting search', one('input[type=search]').value, '')
choose(city, 'bay')
selection()
equal('restored defaults', columns(), ['', 'en'])
equal('restored stations', rows(), stops)
return 'passed'
"""


class NameSwitchTest(unittest.TestCase):
    def test_gallery(self):
        handler = functools.partial(ui.Handler, directory=WEB)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/name-switch.html"
                with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, ui.chromium(browser(), profile) as pipe:
                    for width, height in [(1280, 800), (360, 640)]:
                        with self.subTest(width=width):
                            args = SimpleNamespace(width=width, height=height, print=False, timeout=40)
                            self.assertEqual(ui.run(pipe, url, SCRIPT, args), "passed")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
