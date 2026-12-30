import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createMapTween } from '../src/geometry/map-tween.ts'

function drawing(stops, ...paths) {
  return {
    lines: [{ id: 'red' }],
    stations: Object.entries(stops).map(([id, at]) => ({ id, at, lines: [0] })),
    tracks: paths.map(points => ({ points, lines: [0] })),
    labels: [], water: [],
  }
}

const from = drawing(
  { A: [0, 0], B: [2, 6], C: [6, 6] },
  [[0, 0], [2, 0], [2, 6]],
  [[2, 6], [6, 6]],
)
const to = drawing(
  { C: [6, 8], A: [0, 2], B: [2, 8] },
  [[6, 8], [2, 8]],
  [[2, 8], [2, 6], [0, 6], [0, 2]],
)

test('match reversed tracks by station and keep bends from both arc-length grids', () => {
  const tween = createMapTween(from, to)
  const frame = tween.frame(0.5)
  assert.equal(frame.fade, false)
  // From A to B the source bends at 1/4 and the destination at 1/2 and 3/4.
  assert.deepEqual(frame.tracks[0].points, [[0, 1], [1, 2], [1, 4], [2, 5], [2, 7]])
  assert.deepEqual(frame.tracks[1].points, [[2, 7], [6, 7]])
  assert.strictEqual(frame.tracks[0].points.at(-1), frame.stations[1].at)
  assert.strictEqual(frame.tracks[1].points[0], frame.stations[1].at)
})

function exact(frame, { stations, tracks }) {
  assert.deepEqual(frame, { fade: false, stations, tracks })
  for (const { points } of frame.tracks) {
    for (const end of [points[0], points.at(-1)]) {
      assert.ok(frame.stations.some(s => s.at === end))
    }
  }
}

const steps = Array.from({ length: 33 }, (_, i) => i / 32)

test('every sample can be replayed backwards, including exact input order at both ends', () => {
  const saved = structuredClone([from, to])
  const tween = createMapTween(from, to)
  const back = createMapTween(to, from)
  const frames = steps.map(t => tween.frame(t))
  for (let i = steps.length - 1; i >= 0; i--) {
    const t = steps[i], frame = frames[i]
    assert.deepEqual(tween.frame(t), frame)
    const reverse = back.frame(1 - t)
    exact(tween.frame(t, true), t < 0.5 ? from : to)
    if (t === 0 || t === 1) {
      exact(frame, t ? to : from)
      exact(reverse, t ? to : from)
      continue
    }
    assert.equal(frame.fade, false)
    assert.deepEqual(frame.stations.map(s => s.at), [[0, 2 * t], [2, 6 + 2 * t], [6, 6 + 2 * t]])
    assert.deepEqual(frame.tracks[0].points, [
      [0, 2 * t], [2 - 2 * t, 4 * t], [2 - 2 * t, 2 + 4 * t], [2, 4 + 2 * t], [2, 6 + 2 * t],
    ])
    assert.deepEqual(frame.tracks[1].points, [[2, 6 + 2 * t], [6, 6 + 2 * t]])
    assert.strictEqual(frame.tracks[0].points.at(-1), frame.stations[1].at)
    assert.strictEqual(frame.tracks[1].points[0], frame.stations[1].at)
    assert.deepEqual(reverse.tracks.map(track => track.points.toReversed()).reverse(),
      frame.tracks.map(track => track.points))
  }
  exact(tween.frame(-1), from)
  exact(tween.frame(2), to)
  frames[0].stations[0].at[0] = 99
  frames.at(-1).tracks[1].points[1][0] = 99
  frames[1].tracks[0].lines.push(1)
  frames[1].stations[0].lines.push(1)
  assert.deepEqual([from, to], saved)
  exact(tween.frame(0), from)
  exact(tween.frame(1), to)
})

test('a translated scale change does not split a single bend through roundoff', () => {
  const a = drawing({ A: [0, 0], B: [1, 2] }, [[0, 0], [1, 0], [1, 2]])
  const b = drawing({ A: [1, 1], B: [1.1, 1.2] }, [[1, 1], [1.1, 1], [1.1, 1.2]])
  const tween = createMapTween(a, b)
  for (const t of steps) {
    const frame = tween.frame(t)
    assert.equal(frame.fade, false)
    assert.deepEqual(frame.tracks[0].points, [
      frame.stations[0].at, [frame.stations[1].at[0], frame.stations[0].at[1]], frame.stations[1].at,
    ])
  }
})

test('use Euclidean lengths and keep repeated input vertices only at the original ends', () => {
  const a = drawing({ A: [0, 0], B: [6, 4] }, [[0, 0], [3, 4], [3, 4], [6, 4]])
  const b = drawing({ A: [0, 0], B: [8, 0] }, [[8, 0], [0, 0]])
  const tween = createMapTween(a, b)
  exact(tween.frame(0), a)
  exact(tween.frame(1), b)
  // The diagonal measures five cells, putting the bend at 5/8 of the path.
  for (const t of steps.slice(1, -1)) {
    assert.deepEqual(tween.frame(t).tracks[0].points, [[0, 0], [3 + 2 * t, 4 - 4 * t], [6 + 2 * t, 4 - 4 * t]])
  }
})

test('parallel routes between the same stations match by line id, independent of line order', () => {
  function routes(height) {
    const map = drawing({ A: [0, 0], B: [6, 0] },
      [[0, 0], [3, height], [6, 0]], [[6, 0], [3, -height], [0, 0]])
    map.lines.push({ id: 'blue' }, { id: 'green' })
    for (const s of map.stations) s.lines = [0, 1, 2]
    map.tracks[0].lines = [0, 1]
    map.tracks[1].lines = [2]
    return map
  }
  const a = routes(2), b = routes(4)
  b.lines.reverse()
  b.tracks.reverse()
  b.tracks[0].lines = [0]
  b.tracks[1].lines = [1, 2]
  const tween = createMapTween(a, b)
  assert.deepEqual(tween.frame(0.5).tracks, routes(3).tracks)
  exact(tween.frame(1), b)
})

function passing(x, horizontal) {
  const A = [-2, 0], B = [2, 0]
  const C = horizontal ? [x - 1, 0] : [x, -1]
  const D = horizontal ? [x + 1, 0] : [x, 1]
  return drawing({ A, B, C, D }, [A, B], [C, D])
}

test('only frames with new crossings, touches or collinear overlaps request a fade', () => {
  for (const horizontal of [false, true]) {
    const a = passing(-4, horizontal), b = passing(4, horizontal)
    const tween = createMapTween(a, b)
    for (const t of [...steps, ...steps.toReversed()]) {
      const x = 8 * t - 4
      const frame = tween.frame(t)
      if (Math.abs(x) <= (horizontal ? 3 : 2)) assert.deepEqual(frame, { fade: true })
      else exact(frame, passing(x, horizontal))
    }
    exact(tween.frame(0.5, true), b)
  }
})

test('an existing crossing survives reordering and a new bend at the crossing', () => {
  const a = passing(-1, false), b = passing(1, false)
  b.tracks[0].points.splice(1, 0, [0, 0])
  b.tracks.reverse()
  const tween = createMapTween(a, b)
  for (const t of steps) assert.equal(tween.frame(t).fade, false)
})

test('an existing crossing does not excuse a new overlap or a second crossing', () => {
  const rotate = y => drawing({ A: [-3, 0], B: [3, 0], C: [-1, y], D: [1, -y] },
    [[-3, 0], [3, 0]], [[-1, y], [1, -y]])
  assert.deepEqual(createMapTween(rotate(1), rotate(-1)).frame(0.5), { fade: true })
  const slide = x => drawing({ A: [-3, 0], B: [3, 0], C: [x - 2, 1], D: [x + 2, 1] },
    [[-3, 0], [3, 0]], [[x - 2, 1], [x, -1], [x + 2, 1]])
  const tween = createMapTween(slide(-3), slide(3))
  assert.deepEqual(tween.frame(0.5), { fade: true })
  assert.equal(tween.frame(0.1).fade, false)
})

test('a track touching a bend from outside the other path is unsafe even when collinear', () => {
  const move = y => drawing({ A: [0, 2], B: [4, 0], C: [-1, y], D: [0, y] },
    [[0, 2], [0, 0], [2, 0], [4, 0]], [[-1, y], [0, y]])
  const tween = createMapTween(move(-3), move(3))
  assert.deepEqual(tween.frame(0.5), { fade: true })
})

test('exchanging station positions collapses even a bent interval, and a single leg can collapse', () => {
  const a = drawing({ A: [0, 0], B: [4, 0] }, [[0, 0], [2, 3], [4, 0]])
  const b = drawing({ A: [4, 0], B: [0, 0] }, [[4, 0], [2, 3], [0, 0]])
  const tween = createMapTween(a, b)
  for (const t of steps) {
    if (t === 0.5) assert.deepEqual(tween.frame(t), { fade: true })
    else exact(tween.frame(t), drawing({ A: [4 * t, 0], B: [4 - 4 * t, 0] },
      [[4 * t, 0], [2, 3], [4 - 4 * t, 0]]))
  }
  const elbow = x => drawing({ A: [0, 0], B: [x, 4] }, [[0, 0], [x, 0], [x, 4]])
  assert.deepEqual(createMapTween(elbow(2), elbow(-2)).frame(0.5), { fade: true })
  const straight = (x, y) => drawing({ A: [x, 0], B: [y, 0] }, [[x, 0], [y, 0]])
  assert.deepEqual(createMapTween(straight(0.1, 0.5), straight(0.5, 0.1)).frame(0.5), { fade: true })
  assert.deepEqual(createMapTween(straight(0, 1), straight(2, 0)).frame(1 / 3), { fade: true })
})

test('unmatched or ambiguous endpoints and topology changes never emit partial tracks', () => {
  const junction = drawing({ A: [-2, 0], B: [2, 0], C: [0, -2], D: [0, 2] },
    [[-2, 0], [0, 0]], [[0, 0], [2, 0]], [[0, -2], [0, 0]], [[0, 0], [0, 2]])
  assert.deepEqual(createMapTween(junction, junction).frame(0.5), { fade: true })
  for (const change of [
    m => { m.stations[0].id = 'other' },
    m => { m.stations[0].id = 'A' },
    m => { m.stations[0].at = [0, 2] },
    m => { m.tracks[0].points[1] = [0, 2] },
    m => { m.tracks[0].points = [] },
    m => { m.tracks[1].points[1][0] = NaN },
    m => { m.lines[0].id = 'other' },
    m => { m.tracks[0].lines = [1] },
    m => m.tracks.pop(),
    m => m.tracks.push(m.tracks[0]),
  ]) {
    const bad = structuredClone(to)
    change(bad)
    const saved = structuredClone(bad)
    for (const tween of [createMapTween(from, bad), createMapTween(bad, from)]) {
      for (const t of steps) assert.deepEqual(tween.frame(t), { fade: true })
    }
    assert.deepEqual(bad, saved)
  }
})
