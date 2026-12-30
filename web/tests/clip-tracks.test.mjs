import { test } from 'node:test'
import assert from 'node:assert/strict'
import { clipTracks } from '../src/geometry/clip-tracks.ts'

const rect = { x: 0, y: 0, width: 6, height: 8 }

test('a diagonal crosses the viewport with both ends outside', () => {
  const tracks = [
    { points: [[-4, 0], [-4, 8]], lines: [0] },
    { points: [[-3, -4], [9, 12]], lines: [2, 0, 1] },
  ]
  assert.deepEqual(clipTracks(rect, 0, tracks), [
    { track: 1, lines: [2, 0, 1], start: 5, points: [[0, 0], [6, 8]] },
  ])
})

test('the expanded edges are visible, including a bend at a negative origin', () => {
  const box = { x: -5, y: -3, width: 3, height: 4 }
  const tracks = [
    { lines: [3], points: [[-7.5, -3.5], [-1.5, -3.5], [-1.5, 4.5]] },
    { lines: [1], points: [[-1.5, 1.5], [-7.5, 1.5]] },
  ]
  assert.deepEqual(clipTracks(box, 0, tracks), [])
  assert.deepEqual(clipTracks(box, 0.5, tracks), [
    { track: 0, lines: [3], start: 2, points: [[-5.5, -3.5], [-1.5, -3.5], [-1.5, 1.5]] },
    { track: 1, lines: [1], start: 0, points: [[-1.5, 1.5], [-5.5, 1.5]] },
  ])
})

test('a single contact or a stationary track has no visible length', () => {
  const paths = [
    [[-2, 2], [2, -2]], [[6, 8], [9, 8]], [[3, -1], [3, 0], [3, -2]],
    [], [[1, 1]], [[2, 2], [2, 2]],
  ]
  assert.deepEqual(clipTracks(rect, 0, paths.map(points => ({ points, lines: [0] }))), [])
  const tiny = { lines: [1], points: [[0, 0], [1e-12, 0]] }
  assert.deepEqual(clipTracks(rect, 0, [tiny]), [{ ...tiny, track: 0, start: 0 }])
})

test('repeated points preserve a run, excursions split it even on return to the same point', () => {
  const tracks = [{
    lines: [4, 1],
    points: [[1, 1], [3, 1], [3, 1], [3, 10], [5, 10], [5, 2], [8, 2], [4, 2]],
  }]
  const before = structuredClone(tracks)
  const parts = clipTracks(rect, 0, tracks)
  // The detour beyond y = 8 adds 2 + 2 + 2 cells, the one beyond x = 6 adds 2 + 2.
  assert.deepEqual(parts, [
    { track: 0, lines: [4, 1], start: 0, points: [[1, 1], [3, 1], [3, 8]] },
    { track: 0, lines: [4, 1], start: 15, points: [[5, 8], [5, 2], [6, 2]] },
    { track: 0, lines: [4, 1], start: 26, points: [[6, 2], [4, 2]] },
  ])
  parts[0].points[0][0]++
  parts[0].points[1][1]++
  parts[0].lines.reverse()
  assert.deepEqual(parts[1].lines, [4, 1])
  assert.deepEqual(tracks, before)
})

test('invalid rectangles and margins throw even without tracks', () => {
  for (const key of ['x', 'y', 'width', 'height']) {
    for (const value of [NaN, Infinity, -Infinity, null, true]) {
      assert.throws(() => clipTracks({ ...rect, [key]: value }, 0, []), RangeError)
    }
  }
  for (const key of ['width', 'height']) {
    for (const value of [0, -1]) {
      assert.throws(() => clipTracks({ ...rect, [key]: value }, 2, []), RangeError)
    }
  }
  for (const margin of [-1, NaN, Infinity, -Infinity]) {
    assert.throws(() => clipTracks(rect, margin, []), RangeError)
  }
  const huge = { ...rect, width: Number.MAX_VALUE }
  assert.throws(() => clipTracks(huge, Number.MAX_VALUE, []), RangeError)
})

test('non-finite segment lengths cannot define a distance along the track', () => {
  for (const x of [NaN, Infinity, -Infinity]) {
    const path = { points: [[1, 1], [x, 3], [4, 5]], lines: [1] }
    assert.throws(() => clipTracks(rect, 0, [path]), RangeError)
  }
})

function edges(points, start = 0) {
  return points.slice(1).map((b, i) => {
    const a = points[i]
    const length = Math.hypot(b[0] - a[0], b[1] - a[1])
    const edge = { a, b, start, length }
    start += length
    return edge
  })
}

function at({ a, b }, t) {
  return a.map((v, i) => v + (b[i] - v) * t)
}

test('seeded samples match the original path by distance and reversal preserves visible length', () => {
  let seed = 12345
  function random() {
    seed = (Math.imul(1664525, seed) + 1013904223) >>> 0
    return seed / 2 ** 32
  }
  const box = { x: -4, y: -3, width: 7, height: 5 }
  for (let trial = 0; trial < 80; trial++) {
    const margin = random()
    const inside = ([x, y]) => x >= -4 - margin && x <= 3 + margin && y >= -3 - margin && y <= 2 + margin
    const points = Array.from({ length: 12 }, () => [16 * random() - 8, 16 * random() - 8])
    const before = structuredClone(points)
    const clip = path => clipTracks(box, margin, [{ points: path, lines: [1] }])
      .flatMap(part => edges(part.points, part.start))
    const visible = clip(points)
    for (const { a, b, length } of visible) {
      assert.ok(length > 0 && inside(a) && inside(b))
    }
    for (const edge of edges(before)) {
      for (let i = 0; i < 16; i++) {
        const t = random()
        const [x, y] = at(edge, t)
        const distance = edge.start + t * edge.length
        const hit = visible.find(e => e.start <= distance && distance <= e.start + e.length)
        assert.equal(Boolean(hit), inside([x, y]))
        if (hit) {
          const [u, v] = at(hit, (distance - hit.start) / hit.length)
          assert.ok(Math.hypot(x - u, y - v) < 1e-9)
        }
      }
    }
    const total = path => path.reduce((sum, edge) => sum + edge.length, 0)
    assert.ok(Math.abs(total(visible) - total(clip(points.toReversed()))) < 1e-9)
    assert.deepEqual(points, before)
  }
})
