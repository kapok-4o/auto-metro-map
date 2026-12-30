import { test } from 'node:test'
import assert from 'node:assert/strict'
import { traceLine } from '../src/geometry/trace-line.ts'

const map = {
  lines: [{ id: 'A' }],
  stations: [
    { id: 'a', at: [0, 0], lines: [0] },
    { id: 'b', at: [2, 0], lines: [0] },
    { id: 'c', at: [4, 0], lines: [0] },
  ],
  tracks: [
    { points: [[2, 0], [0, 0]], lines: [0] },
    { points: [[2, 0], [4, 0]], lines: [0] },
  ],
}

test('traces a chain through tracks regardless of their written direction', () => {
  assert.deepEqual(traceLine(map, 0), [{
    tracks: [{ track: 0, reverse: true }, { track: 1, reverse: false }],
    points: [[0, 0], [2, 0], [4, 0]],
    stations: [0, 1, 2],
  }])
})

function mapWith(tracks, stations = [], lines = [{ id: 'A' }]) {
  return {
    lines,
    stations: stations.map(([id, at], index) => ({ id, at, lines: [index] })),
    tracks,
  }
}

test('splits a Y at the branch and uses every selected edge once', () => {
  const map = mapWith([
    { points: [[0, 0], [1, 0]], lines: [0] },
    { points: [[0, 1], [0, 0]], lines: [0] },
    { points: [[0, 0], [0, -1]], lines: [0] },
  ], [
    ['centre', [0, 0]], ['top', [0, -1]], ['right', [1, 0]], ['bottom', [0, 1]],
  ])

  const traces = traceLine(map, 0)
  assert.deepEqual(traces.map(trace => trace.points), [
    [[0, -1], [0, 0]],
    [[0, 0], [0, 1]],
    [[0, 0], [1, 0]],
  ])
  assert.deepEqual(traces.map(trace => trace.stations), [[1, 0], [0, 3], [0, 2]])
  assert.deepEqual(traces.flatMap(trace => trace.tracks.map(({ track }) => track)).sort((a, b) => a - b), [0, 1, 2])
})

function squareMap() {
  return mapWith([
    { points: [[1, 1], [1, 0]], lines: [0] },
    { points: [[0, 0], [0, 1]], lines: [0] },
    { points: [[1, 1], [0, 1]], lines: [0] },
    { points: [[0, 0], [1, 0]], lines: [0] },
  ], [
    ['north-west', [0, 0]], ['south-west', [0, 1]],
    ['south-east', [1, 1]], ['north-east', [1, 0]],
  ])
}

test('starts and directs a pure loop from coordinates', () => {
  const [trace] = traceLine(squareMap(), 0)
  assert.deepEqual(trace.points, [[0, 0], [0, 1], [1, 1], [1, 0], [0, 0]])
  assert.deepEqual(trace.stations, [0, 1, 2, 3, 0])
  assert.deepEqual(trace.tracks, [
    { track: 1, reverse: false }, { track: 2, reverse: true },
    { track: 0, reverse: false }, { track: 3, reverse: true },
  ])
})

test('gives a self-loop a stable direction too', () => {
  const map = mapWith([{ points: [[0, 0], [1, 0], [1, 1], [0, 0]], lines: [0] }], [['loop', [0, 0]]])
  const reversed = mapWith([{ points: [[0, 0], [1, 1], [1, 0], [0, 0]], lines: [0] }], [['loop', [0, 0]]])
  assert.deepEqual(traceLine(map, 0)[0].points, [[0, 0], [1, 0], [1, 1], [0, 0]])
  assert.deepEqual(traceLine(reversed, 0)[0].points, traceLine(map, 0)[0].points)
})

test('keeps disconnected components and crossings without endpoint joins separate', () => {
  const map = mapWith([
    { points: [[0, 0], [1, 1]], lines: [0] },
    { points: [[0, 1], [1, 0]], lines: [0] },
    { points: [[4, 0], [5, 0]], lines: [0] },
  ])
  const traces = traceLine(map, 0)
  assert.deepEqual(traces.map(trace => trace.points), [
    [[0, 0], [1, 1]], [[0, 1], [1, 0]], [[4, 0], [5, 0]],
  ])
  assert.deepEqual(traces.flatMap(trace => trace.tracks.map(({ track }) => track)).sort((a, b) => a - b), [0, 1, 2])
})

test('filters shared tracks by line and reports coincident stations as ambiguous', () => {
  const map = mapWith([
    { points: [[0, 0], [1, 0]], lines: [0, 1] },
    { points: [[1, 0], [2, 0]], lines: [1] },
  ], [
    ['a', [0, 0]], ['duplicate-a', [0, 0]], ['b', [1, 0]], ['c', [2, 0]],
  ], [{ id: 'A' }, { id: 'B' }])

  assert.deepEqual(traceLine(map, 0).map(trace => trace.tracks), [[{ track: 0, reverse: false }]])
  assert.deepEqual(traceLine(map, 1), [{
    tracks: [{ track: 0, reverse: false }, { track: 1, reverse: false }],
    points: [[0, 0], [1, 0], [2, 0]],
    stations: [undefined, 2, 3],
  }])
})

test('rejects unknown lines and empty or zero-length selected tracks', () => {
  const base = { lines: [{ id: 'A' }], stations: [], tracks: [] }
  assert.throws(() => traceLine(base, -1), /unknown line/i)
  assert.throws(() => traceLine({ ...base, tracks: [{ points: [], lines: [0] }] }, 0), /empty/i)
  assert.throws(() => traceLine({ ...base, tracks: [{ points: [[1, 1]], lines: [0] }] }, 0), /empty/i)
  assert.throws(() => traceLine({ ...base, tracks: [{ points: [[1, 1], [1, 1]], lines: [0] }] }, 0), /zero length/i)
})

test('shuffling tracks preserves loop geometry', () => {
  const map = squareMap()
  const shuffled = { ...map, tracks: [map.tracks[2], map.tracks[0], map.tracks[3], map.tracks[1]] }
  assert.deepEqual(traceLine(shuffled, 0).map(trace => trace.points), traceLine(map, 0).map(trace => trace.points))
  assert.deepEqual(traceLine(shuffled, 0)[0].tracks.map(({ track }) => shuffled.tracks[track]), [
    map.tracks[1], map.tracks[2], map.tracks[0], map.tracks[3],
  ])
})

test('reversing stored edge point lists preserves the traced geometry', () => {
  const map = squareMap()
  const rewritten = { ...map, tracks: map.tracks.map(track => ({
    ...track, points: track.points.slice().reverse(),
  })) }
  assert.deepEqual(traceLine(rewritten, 0).map(trace => trace.points), traceLine(map, 0).map(trace => trace.points))
})
