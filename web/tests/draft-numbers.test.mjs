import { test } from 'node:test'
import assert from 'node:assert/strict'
import { copy } from '../src/copy.ts'
import { appendStop, newLine } from '../src/editor.ts'

function freeze(value) {
  if (value && typeof value === 'object' && !Object.isFrozen(value)) {
    Object.freeze(value)
    for (const child of Object.values(value)) freeze(child)
  }
  return value
}

function linesWithGap(gap) {
  const lines = []
  for (let n = 1; n <= 17; n++) {
    if (n === gap) continue
    lines.push(n % 2 ? { id: 'N' + n, short: 'L' + n } : { id: 'L' + n, short: 'N' + n })
  }
  return [
    ...lines,
    { id: 'N01', short: 'N0' },
    { id: `N${gap}a`, short: `XN${gap}` },
    { id: `n${gap}`, short: `N${gap}-1` },
  ]
}

test('new lines fill the first exact gap across ids and short codes in either language', () => {
  for (let gap = 1; gap <= 16; gap++) {
    const map = freeze({ lines: linesWithGap(gap), stations: [] })
    const line = newLine(map, 'en')
    assert.equal(line.id, 'N' + gap)
    assert.equal(line.short, 'N' + gap)
    assert.equal(line.name, copy.en.newLine(gap))
    assert.deepEqual(line.stops, [])
    assert.deepEqual(newLine(map, 'zh'), { ...line, name: copy.zh.newLine(gap) })
  }
})

function addAndCheck(map, draft, locale, at) {
  const taken = new Set([...map.stations, ...draft.stops].map(stop => stop.id))
  let n = 1
  while (taken.has(`${draft.id}-${n}`)) n++

  const next = appendStop(map, freeze(draft), locale, undefined, freeze(at))
  const stop = { id: `${draft.id}-${n}`, name: copy[locale].newStop(n), at }
  assert.deepEqual(next, { ...draft, stops: [...draft.stops, stop] })
  return next
}

test('repeated additions skip both old stations and draft stops regardless of map order', () => {
  const lines = linesWithGap(4)
  const stations = ['N4-7', 'N4-1', 'N4-11', 'N4-4', 'N4-03', 'N40-3', 'N4-3a', 'N3-3'].map(id => ({ id }))
  const stops = [6, 2, 14, 9].map(n => ({ id: 'N4-' + n, name: 'Draft ' + n, at: [n, 0] }))

  function extend(map) {
    let draft = { ...newLine(map, 'en'), stops }
    assert.equal(draft.id, 'N4')
    for (let i = 1; i <= 16; i++) {
      draft = addAndCheck(map, draft, i % 2 ? 'en' : 'zh', [i, 1])
    }
    return draft
  }

  const forward = extend(freeze({ lines, stations }))
  const backward = extend(freeze({ lines: lines.toReversed(), stations: stations.toReversed() }))
  assert.deepEqual(backward, forward)
})

test('branches and undo reuse the first free number even when the language changes', () => {
  const map = freeze({
    lines: linesWithGap(1),
    stations: [{ id: 'N1-2' }, { id: 'N1-4' }, { id: 'N1-01' }, { id: 'N10-1' }],
  })
  const base = addAndCheck(map, newLine(map, 'en'), 'en', [0, 0])
  const east = addAndCheck(map, base, 'en', [1, 0])
  const end = addAndCheck(map, east, 'en', [2, 0])
  const west = addAndCheck(map, base, 'zh', [-1, 0])
  assert.equal(west.stops.at(-1).id, east.stops.at(-1).id)

  const undone = { ...end, stops: end.stops.slice(0, -1) }
  const translated = addAndCheck(map, undone, 'zh', [2, 0])
  assert.equal(translated.stops.at(-1).id, end.stops.at(-1).id)
  assert.notEqual(translated.stops.at(-1).name, end.stops.at(-1).name)
})
