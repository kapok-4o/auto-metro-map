"""Compare draft stops and exercise the standalone history in Chromium."""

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
    raise RuntimeError("No local Chromium found")


SCRIPT = """
const { diffDrafts, mountEditHistory } = await import('/src/widgets/edit-history.js')
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': ' + JSON.stringify(actual) + ' != ' + JSON.stringify(expected))
  }
}
const draft = ids => ({
  id: 'T', short: 'T', name: 'Test', color: '#123456',
  stops: [...ids].map(id => ({ id })),
})
const positions = edits => edits.map(e => [e.kind, e.beforeIndex, e.afterIndex])
equal('insert at both ends', positions(diffDrafts(draft('AB'), draft('XABY')).edits), [
  ['insert', null, 0], ['keep', 0, 1], ['keep', 1, 2], ['insert', null, 3],
])
equal('keep the earliest visit', positions(diffDrafts(draft('ABACA'), draft('ACA')).edits), [
  ['keep', 0, 0], ['delete', 1, null], ['delete', 2, null], ['keep', 3, 1], ['keep', 4, 2],
])
equal('skip an early visit when that saves edits', positions(diffDrafts(draft('ABC'), draft('BCDA')).edits), [
  ['delete', 0, null], ['keep', 1, 0], ['keep', 2, 1], ['insert', null, 2], ['insert', null, 3],
])
// Both ABC and BAC are longest. Prefer the earlier A in the source.
equal('tied alignments', positions(diffDrafts(draft('ABAC'), draft('BABC')).edits), [
  ['insert', null, 0], ['keep', 0, 1], ['keep', 1, 2], ['delete', 2, null], ['keep', 3, 3],
])

function freeze(value) {
  if (value && typeof value === 'object') {
    Object.values(value).forEach(freeze)
    Object.freeze(value)
  }
  return value
}
const loop = draft('ABACA')
loop.stops[1] = { id: 'B', name: 'Bank', at: [3, 0] }
loop.stops[3] = { id: 'C', name: 'Cliff', at: [4, -1] }
const changed = structuredClone(loop)
changed.stops[1].name = 'West Bank'
changed.stops[3].at[1] = 2
const blue = { ...changed, color: '#0077dd' }
const history = freeze([draft(''), draft('ACA'), loop, changed, blue, { ...blue, stops: [] }])
const original = structuredClone(history)
const steps = history.slice(1).map((after, i) => diffDrafts(history[i], after))
equal('repeat visits in the new draft', positions(steps[1].edits), [
  ['keep', 0, 0], ['insert', null, 1], ['insert', null, 2], ['keep', 1, 3], ['keep', 2, 4],
])
equal('only the name or position changed', steps[2].edits.map(e => [e.kind, e.renamed, e.moved]), [
  ['keep', false, false], ['keep', true, false], ['keep', false, false],
  ['keep', false, true], ['keep', false, false],
])
equal('line color', steps[3].lineChanges, [{ field: 'color', before: '#123456', after: '#0077dd' }])
equal('color leaves the route intact', steps[3].edits.every(e => e.kind === 'keep' && !e.renamed && !e.moved), true)
equal('undo to empty', steps[4].edits.map(e => e.kind), Array(5).fill('delete'))

// Replay the script without consulting the destination draft.
function apply(before, { edits, lineChanges }) {
  const result = { ...before, stops: [] }
  for (const change of lineChanges) {
    equal('previous line field', before[change.field], change.before)
    result[change.field] = change.after
  }
  let cursor = 0
  for (const edit of edits) {
    if (edit.kind !== 'insert') {
      equal('source index', edit.beforeIndex, cursor)
      equal('source stop', edit.before, before.stops[cursor++])
    }
    if (edit.kind === 'delete') continue
    equal('destination index', edit.afterIndex, result.stops.length)
    if (edit.kind === 'insert') {
      result.stops.push(edit.after)
    } else {
      equal('retained stop', edit.kind, 'keep')
      const stop = { ...edit.before }
      if (edit.renamed) stop.name = edit.after.name
      if (edit.moved) stop.at = edit.after.at
      equal('same station', stop, edit.after)
      result.stops.push(stop)
    }
  }
  equal('consumed all stops', cursor, before.stops.length)
  return result
}
let current = history[0]
for (const [i, step] of steps.entries()) {
  current = apply(current, step)
  equal('replayed step ' + i, current, history[i + 1])
}

const root = document.querySelector('#history')
if (!root) throw Error('Missing gallery history')
const one = selector => root.querySelector(selector)
const visible = element => element.getClientRects().length > 0
const all = selector => [...root.querySelectorAll(selector)].filter(visible)
const kinds = () => all('tr[data-kind]').map(row => row.dataset.kind)
const step = () => one('[aria-pressed="true"]').dataset.step
async function choose(n) {
  click(one('[data-step="' + n + '"]'))
  await waitFor('comparison ' + n, () => step() === String(n))
  const headers = all('th').map(cell => cell.innerText)
  equal('adjacent steps', [headers[0].includes('Step ' + n), headers[2].includes('Step ' + (n + 1))], [true, true])
}
equal('available comparisons', all('[data-step]').length, 4)
equal('initial comparison', step(), '1')
const first = ['insert', 'keep', 'keep', 'keep', 'keep', 'delete', 'keep', 'insert']
equal('edits in route order', kinds(), first)
equal('summary counts changed visits once', one('output').innerText, '2 inserted · 1 deleted · 1 updated')
const updated = all('tr[data-kind]')[2]
for (const text of ['Old Pier', 'East Pier', 'Renamed', 'Moved', '(3, 2)', '(4, 1)']) {
  equal('visible edit ' + text, updated.innerText.includes(text), true)
}
const fold = () => one('button[aria-expanded]')
click(fold())
await waitFor('collapse', () => fold().getAttribute('aria-expanded') === 'false')
equal('changed visits stay visible', kinds(), ['insert', 'keep', 'delete', 'insert'])
equal('retained edit', all('tr[data-kind]')[1].innerText.includes('East Pier'), true)
equal('folded runs', all('.fold').map(row => row.innerText), ['1 unchanged stop', '2 unchanged stops', '1 unchanged stop'])
await choose(3)
equal('no station edits for color', kinds(), [])
equal('color summary', one('output').innerText, 'No stop changes')
const color = one('[data-field="color"]')
equal('both line colors', visible(color) && ['#08796e', '#7352bd'].every(c => color.innerText.includes(c)), true)
click(fold())
await waitFor('expand', () => fold().getAttribute('aria-expanded') === 'true')
equal('all visits restored', kinds(), Array(8).fill('keep'))
await choose(2)
equal('second Union visit', kinds(), ['keep', 'keep', 'keep', 'keep', 'keep', 'insert', 'keep', 'keep'])
equal('repeat has its own position', all('tr[data-kind] td:last-child')
  .filter(cell => cell.innerText.includes('Union')).map(cell => cell.dataset.index), ['1', '5'])
equal('old metadata cleared', one('[data-field]'), null)
await choose(4)
equal('undo to empty in gallery', kinds(), Array(8).fill('delete'))
equal('empty destination', all('th')[2].innerText.includes('0 stops'), true)
await choose(1)
equal('back to the first comparison', kinds(), first)

mountEditHistory(root, history)
await choose(3)
equal('separate station edits', all('tr[data-kind] td:nth-child(2)').map(cell => cell.innerText),
  ['Kept', 'Renamed', 'Kept', 'Moved', 'Kept'])
equal('read-only history', history, original)
for (const snapshots of [[], [draft('A')]]) {
  mountEditHistory(root, snapshots)
  equal('no pairs', all('button, table').length, 0)
  equal('empty hint', root.innerText.trim().length > 0, true)
}
return 'passed'
"""


class EditHistoryTest(unittest.TestCase):
    def test_gallery(self):
        options = SimpleNamespace(width=1280, height=800, print=False, timeout=40)
        handler = functools.partial(Handler, directory=WEB)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/edit-history.html"
                with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, chromium(browser(), profile) as pipe:
                    self.assertEqual(run(pipe, url, SCRIPT, options), "passed")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
