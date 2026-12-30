import assert from 'node:assert/strict'
import { test } from 'node:test'
import { defaults } from '../src/engine.ts'
import { rememberLine, replayLine } from '../src/replay.ts'

function freeze(value) {
  if (value && typeof value === 'object' && !Object.isFrozen(value)) {
    Object.values(value).forEach(freeze)
    Object.freeze(value)
  }
  return value
}

function drawing(start, a, b, c) {
  return freeze({
    stations: [{ id: 'start', at: start }, { id: 'a', at: a }, { id: 'b', at: b }, { id: 'c', at: c }],
    tracks: [],
  })
}

function addition(map, at, level = 2) {
  return freeze({ ...map, stations: [...map.stations, { id: 'new', at }], level })
}

function savedLine(base = drawing([6, 1], [2, 0], [3, 0], [2, 4])) {
  const draft = freeze({
    id: 'branch', short: 'B7', name: 'Branch', color: '#3070aa',
    stops: [{ id: 'start' }, { id: 'new', name: 'Park', at: [1.25, 1] }],
  })
  const preview = addition(base, [1, 1])
  return freeze(rememberLine(base, preview, draft, preview.level))
}

function engineReturning(...results) {
  const calls = []
  return {
    calls,
    addLine(map, line, options) {
      calls.push(structuredClone({ map, line, options }))
      return results[calls.length - 1]
    },
  }
}

const options = freeze({ ...defaults, target_aspect_ratio: 1.78 })
const translated = drawing([16, 21], [12, 20], [13, 20], [12, 24])
const extra = 0.000001

function checkCall(call, map, line, at) {
  assert.deepEqual(call.map, map)
  assert.deepEqual(call.options, options)
  assert.deepEqual(call.line.stops, [line.stops[0], { ...line.stops[1], at }])
}

function accept(map, line, at, next) {
  const engine = engineReturning(next)
  assert.deepEqual(replayLine(engine, map, line, options), next)
  assert.equal(engine.calls.length, 1)
  checkCall(engine.calls[0], map, line, at)
}

function reject(map, line, at, next) {
  const engine = engineReturning(next)
  assert.throws(() => replayLine(engine, map, line, options), { code: 'replay', field: line.short })
  assert.equal(engine.calls.length, 1)
  checkCall(engine.calls[0], map, line, at)
}

test('replay translates the confirmed station and rotates its offset a quarter turn', () => {
  const line = savedLine()
  assert.deepEqual(line.stops[1].at, [1, 1])
  assert.deepEqual(line.stops[1].anchors, [
    { station: 'a', offset: [-1, 1] },
    { station: 'b', offset: [-2, 1] },
    { station: 'c', offset: [-1, -3] },
  ])
  accept(translated, line, [11, 21], addition(translated, [11, 21]))
  const rotated = drawing([9, 26], [10, 22], [10, 23], [6, 22])
  accept(rotated, line, [9, 21], addition(rotated, [9, 21]))
})

test('replay accepts exactly half a cell of drift and rejects any more', () => {
  const line = savedLine()
  const at = [11, 21]
  accept(translated, line, at, addition(translated, [11.5 - extra, 21]))
  accept(translated, line, at, addition(translated, [11.5, 21]))
  reject(translated, line, at, addition(translated, [11.5 + extra, 21]))
  // Diagonal drift is measured by Euclidean distance.
  accept(translated, line, at, addition(translated, [11.25, 21.375]))
  reject(translated, line, at, addition(translated, [11.375, 21.375]))
})

for (const [was, limit] of [[1, 0.75], [5, 3]]) {
  test(`a ${was}-cell interval can grow or shrink by exactly ${limit} cells`, () => {
    // Only the reused station moves. The three closer anchors and the frame stay fixed.
    function spaced(distance) {
      return freeze({
        ...drawing([1 + distance, 1], [0.5, 0.5], [1.5, 0.5], [0.5, 1.5]),
        tracks: [{ points: [[0, 0], [10, 10]] }],
      })
    }
    const line = savedLine(spaced(was))
    assert.deepEqual(line.placement.intervals, [was])
    for (const sign of [-1, 1]) {
      const inside = spaced(was + sign * (limit - extra))
      const edge = spaced(was + sign * limit)
      const beyond = spaced(was + sign * (limit + extra))
      accept(inside, line, [1, 1], addition(inside, [1, 1]))
      accept(edge, line, [1, 1], addition(edge, [1, 1]))
      reject(beyond, line, [1, 1], addition(beyond, [1, 1]))
    }
  })
}

test('replay accepts the saved preview level or better and rejects one level worse', () => {
  const line = savedLine()
  assert.equal(line.placement.level, 2)
  accept(translated, line, [11, 21], addition(translated, [11, 21], 1))
  accept(translated, line, [11, 21], addition(translated, [11, 21], 2))
  reject(translated, line, [11, 21], addition(translated, [11, 21], 3))
})

// The projected station sets the small map's left edge. A 60 by 80 track
// envelope gives the large map a 100-cell diagonal and a four-cell margin.
const large = freeze({ ...translated, tracks: [{ points: [[-20, -20], [40, 60]] }] })
for (const [side, map, point] of [
  ['left', translated, d => [9 - d, 21]],
  ['bottom', translated, d => [11, 26 + d]],
  ['right', large, d => [44 + d, 21]],
  ['top', large, d => [11, -24 - d]],
]) {
  test(`replay allows a track up to the ${side} margin but no farther`, () => {
    const line = savedLine()
    const next = addition(map, [11, 21])
    const detour = d => freeze({
      ...next, tracks: [...map.tracks, { points: [[16, 21], point(d), [11, 21]] }],
    })
    accept(map, line, [11, 21], detour(-extra))
    accept(map, line, [11, 21], detour(0))
    reject(map, line, [11, 21], detour(extra))
  })
}

for (const missing of ['b', 'c']) {
  test(`a missing auxiliary anchor ${missing} fails before addLine`, () => {
    const line = savedLine()
    const map = freeze({ ...translated, stations: translated.stations.filter(s => s.id !== missing) })
    const engine = engineReturning(addition(map, [11, 21]))
    assert.throws(() => replayLine(engine, map, line, options), { code: 'replay', field: line.short })
    assert.equal(engine.calls.length, 0)
  })
}

test('retrying a rejected replay with the same inputs and engine matches a fresh replay', () => {
  const line = savedLine()
  const next = addition(translated, [11.5, 21])
  const engine = engineReturning(addition(translated, [11.5 + extra, 21]), next)
  assert.throws(() => replayLine(engine, translated, line, options), { code: 'replay', field: line.short })
  assert.equal(engine.calls.length, 1)
  const retry = replayLine(engine, translated, line, options)
  assert.equal(engine.calls.length, 2)
  assert.deepEqual(engine.calls[1], engine.calls[0])

  const map = freeze(structuredClone(translated))
  const fresh = engineReturning(addition(map, [11.5, 21]))
  const result = replayLine(fresh, map, savedLine(), freeze({ ...options }))
  assert.deepEqual(result, next)
  assert.deepEqual(retry, result)
  assert.deepEqual(fresh.calls, [engine.calls[1]])
})
