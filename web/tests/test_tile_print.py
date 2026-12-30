"""Exercise the poster printer on its standalone gallery page."""

from functools import partial
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory
from threading import Thread
from types import SimpleNamespace

import ui


WEB = Path(__file__).resolve().parents[1]


def browser():
    if path := os.environ.get("CHROMIUM"):
        return path
    if cache := os.environ.get("PLAYWRIGHT_BROWSERS_PATH"):
        for name in ("chrome-headless-shell", "headless_shell", "chrome", "Chromium"):
            for path in sorted(Path(cache).glob(f"chromium*/**/{name}"), reverse=True):
                if path.is_file() and os.access(path, os.X_OK):
                    return str(path)
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if path := shutil.which(name):
            return path
    raise RuntimeError("No local Chromium found")


HELPERS = """
const one = selector => document.querySelector(selector)
const pages = () => [...document.querySelectorAll('#poster .tile-page')]
const input = name => one('input[name="' + name + '"]')
function check(condition, message) {
  if (!condition) throw Error(message)
}
function near(actual, expected, message, tolerance = .001) {
  check(Math.abs(actual - expected) < tolerance, message + ': expected ' + expected + ', got ' + actual)
}
function set(values) {
  for (const [name, value] of Object.entries(values)) {
    input(name).value = value
    input(name).dispatchEvent(new Event('input', { bubbles: true }))
  }
}
check(one('#poster .tile-controls'), 'Mount the poster printer on the gallery page')
"""


SCREEN = HELPERS + """
const portrait = one('[data-orientation=portrait]')
const landscape = one('[data-orientation=landscape]')
const submit = one('.tile-submit')
const summary = one('output')
function orientation(active, other, width, height, sheets) {
  check(active.getAttribute('aria-pressed') === 'true' && other.getAttribute('aria-pressed') === 'false',
    'Announce the selected orientation')
  check(input('paperWidth').valueAsNumber === width && input('paperHeight').valueAsNumber === height,
    'Swap the sheet dimensions')
  check(pages().length === sheets && summary.textContent.includes(sheets + ' sheets'), 'Update the preview count')
  const rect = pages()[0].getBoundingClientRect()
  near(rect.width / rect.height, width / height, 'Preview aspect ratio')
  check(one('.tile-guide').getBoundingClientRect().height > 0, 'Show the seam in the preview')
}
orientation(portrait, landscape, 210, 297, 2)
click(landscape)
await waitFor('landscape preview', () => pages().length === 4)
orientation(landscape, portrait, 297, 210, 4)
let prints = 0
window.print = () => { prints++ }
click(submit)
await waitFor('print action', () => prints === 1)
function rejected(message) {
  check(submit.disabled && !pages().length && summary.textContent.includes(message), 'Reject ' + message)
  submit.click()
  check(prints === 1, 'Never print a stale plan')
}
set({ overlap: 186 })
rejected('Overlap')
set({ overlap: 187 })
rejected('Overlap')
click(portrait)
await waitFor('portrait width', () => input('paperWidth').valueAsNumber === 210)
rejected('Overlap')
set({ overlap: 8, margin: 105 })
rejected('margins')
set({ margin: 12, cellSize: 0 })
rejected('cell size')
set({ cellSize: 10, overlap: -1 })
rejected('overlap')
set({ overlap: 8 })
check(!submit.disabled, 'Resume printing after a correction')
orientation(portrait, landscape, 210, 297, 2)
return 'Preview, orientation and validation passed'
"""


PRINT = HELPERS + """
check(matchMedia('print').matches, 'Expected print media')
for (const selector of ['header', '.tile-controls', '.tile-guide']) {
  check(getComputedStyle(one(selector)).display === 'none', 'Hide ' + selector + ' on paper')
}
const px = 96 / 25.4
function inspect(columns, rows, width, height, margin, cell, overlap) {
  const sheets = pages()
  check(sheets.length === columns * rows, 'Expected ' + columns + ' by ' + rows + ' sheets')
  const rule = one('style[media=print]').sheet.cssRules[0]
  check(rule instanceof CSSPageRule && rule.style.size === width + 'mm ' + height + 'mm'
    && rule.style.margin === '0px', 'Match the selected physical paper without extra margins')
  const boxes = []
  let covered = 0
  for (const [i, paper] of sheets.entries()) {
    const col = i % columns, row = Math.floor(i / columns)
    const rect = paper.getBoundingClientRect()
    near(rect.width, width * px, 'Paper width', .02)
    near(rect.height, height * px, 'Paper height', .02)
    const style = getComputedStyle(paper)
    check(style.breakInside === 'avoid' && style.breakAfter === (i + 1 === sheets.length ? 'auto' : 'page'),
      'Break only between sheets, page ' + (i + 1))
    const number = paper.querySelector('.tile-number'), source = paper.querySelector('.tile-source')
    check(number.textContent === 'Page ' + (i + 1) + ' / ' + sheets.length, 'Row-major page number')
    check(source.textContent === 'Linden Bay Metro · Fictional network', 'Credit on every page')
    for (const text of [source, number]) {
      const r = text.getBoundingClientRect()
      check(r.width > 0 && r.left >= rect.left && r.right <= rect.right && r.top >= rect.top
        && r.bottom <= rect.bottom, 'Visible caption: ' + text.textContent)
    }

    const map = paper.querySelector('svg')
    check(map.dataset.origin === '-8 -4' && map.dataset.cell === '32' && getComputedStyle(map).overflow === 'hidden',
      'Preserve the drawing frame and clip the map')
    const b = map.viewBox.baseVal
    const scale = cell / 32
    const w = b.width * scale, h = b.height * scale
    const left = (b.x + 576) * scale, top = (b.y + 384) * scale
    const right = left + w, bottom = top + h
    check(w > 0 && h > 0 && w <= width - 2 * margin + .001 && h <= height - 2 * margin + .001,
      'Each crop fits inside its margins')
    near(map.width.baseVal.value, w, 'Crop width at requested scale')
    near(map.height.baseVal.value, h, 'Crop height at requested scale')
    near(map.x.baseVal.value, margin, 'Left margin')
    near(map.y.baseVal.value, margin, 'Top margin')
    // The same station must project to the same poster position through every crop.
    const station = map.querySelector('[data-station="Central"]').getBoundingClientRect()
    near((station.x + station.width / 2 - rect.x) / px - margin + left, 14 * cell, 'Station x', .03)
    near((station.y + station.height / 2 - rect.y) / px - margin + top, 10 * cell, 'Station y', .03)

    const joins = paper.querySelectorAll('.tile-join')
    function seam(edge, neighbor, position, vertical) {
      const tick = paper.querySelector('.tile-join[data-edge=' + edge + ']')
      check(tick && Number(tick.dataset.neighbor) === neighbor && tick.getTotalLength() > 0, edge + ' neighbor')
      const start = tick.getPointAtLength(0), end = tick.getPointAtLength(tick.getTotalLength())
      for (const point of [start, end]) near((vertical ? point.x : point.y) - margin, position, edge + ' alignment')
      const bounds = tick.getBBox()
      const low = vertical ? bounds.y : bounds.x
      const span = vertical ? bounds.height : bounds.width
      check(low <= margin && low + span >= margin + (vertical ? h : w) - .001, 'Ticks at both map edges')
    }
    check(joins.length === (col > 0) + (col + 1 < columns) + (row > 0) + (row + 1 < rows), 'Only internal seams')
    if (col) {
      const prev = boxes[i - 1]
      near(prev.right - left, overlap, 'Horizontal overlap')
      near(prev.top, top, 'Same row start')
      near(prev.bottom, bottom, 'Same row end')
      seam('left', i, overlap / 2, true)
    } else near(left, 0, 'Negative x origin')
    if (row) {
      const prev = boxes[i - columns]
      near(prev.bottom - top, overlap, 'Vertical overlap')
      near(prev.left, left, 'Same column start')
      near(prev.right, right, 'Same column end')
      seam('top', i + 1 - columns, overlap / 2, false)
    } else near(top, 0, 'Negative y origin')
    if (col + 1 === columns) near(right, 36 * cell, 'Last column ends at map edge')
    else {
      near(w, width - 2 * margin, 'Full column')
      seam('right', i + 2, w - overlap / 2, true)
    }
    if (row + 1 === rows) near(bottom, 24 * cell, 'Last row ends at map edge')
    else {
      near(h, height - 2 * margin, 'Full row')
      seam('bottom', i + 1 + columns, h - overlap / 2, false)
    }
    // Adjacent rows and columns align, so each sheet adds only its lower-right remainder.
    covered += (w - (col ? overlap : 0)) * (h - (row ? overlap : 0))
    boxes.push({ left, top, right, bottom })
  }
  near(covered, 36 * 24 * cell ** 2, 'Area of the union in square mm', .02)
}
inspect(2, 1, 210, 297, 12, 10, 8)
one('[data-orientation=landscape]').click()
inspect(2, 2, 297, 210, 12, 10, 8)
// Exactly 128 + 116 + 116 by 126 + 114 mm, then just beyond both boundaries.
set({ paperWidth: 144, paperHeight: 142, margin: 8, overlap: 12 })
inspect(3, 2, 144, 142, 8, 10, 12)
set({ cellSize: 10.01 })
inspect(4, 3, 144, 142, 8, 10.01, 12)
set({ paperWidth: 196, paperHeight: 136, cellSize: 10, overlap: 0 })
inspect(2, 2, 196, 136, 8, 10, 0)
set({ cellSize: 5 })
inspect(1, 1, 196, 136, 8, 5, 0)
// Borderless custom stock. Both quotients round just above an integer in binary.
set({ margin: 0, cellSize: 3.1, overlap: 5.2, paperWidth: 58.4, paperHeight: 39.8 })
inspect(2, 2, 58.4, 39.8, 0, 3.1, 5.2)
return 'Printed geometry, joins, attribution and page breaks passed'
"""


def main():
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(ui.Handler, directory=WEB)) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/gallery/tile-print.html"
            with TemporaryDirectory(prefix="metro-print-") as profile, ui.chromium(browser(), profile) as pipe:
                for media, script in [(False, SCREEN), (True, PRINT)]:
                    args = SimpleNamespace(width=1280, height=900, print=media, timeout=30)
                    print(ui.run(pipe, url, script, args))
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError) as error:
        raise SystemExit(f"Tile print failed: {error}") from None
