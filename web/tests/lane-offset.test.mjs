import { test } from 'node:test'
import assert from 'node:assert/strict'
import { laneOffset } from '../src/geometry/lane-offset.ts'

function near(actual, expected) {
  assert.ok(Number.isFinite(actual) && Math.abs(actual - expected) < 1e-12, `${actual} differs from ${expected}`)
}

function checkPath(actual, expected) {
  assert.equal(actual.length, expected.length)
  for (const [i, [x, y]] of actual.entries()) {
    near(x, expected[i][0])
    near(y, expected[i][1])
  }
}

// Signed perpendicular distance in the map's y-down coordinates.
function distance([x, y], [a, b], [c, d]) {
  return ((c - a) * (y - b) - (d - b) * (x - a)) / Math.hypot(c - a, d - b)
}

test('lines run left to right in travel order, with odd and even lane counts', () => {
  const east = { points: [[1, 2], [5, 2]], lines: [9, 0, 4] }
  for (const [i, y] of [1.5, 2, 2.5].entries()) {
    assert.deepEqual(laneOffset(east, east.lines[i], 0.5), [[1, y], [5, y]])
  }
  const south = { points: [[3, 1], [3, 7]], lines: [8, 6, 1, 3] }
  for (const [i, x] of [6, 4, 2, 0].entries()) {
    assert.deepEqual(laneOffset(south, south.lines[i], 2), [[x, 1], [x, 7]])
  }
})

test('the two shifted segments meet at a single right-angle corner', () => {
  const track = { points: [[0, 0], [5, 0], [5, 4]], lines: [7, 3] }
  assert.deepEqual(laneOffset(track, 7, 2, Math.SQRT2), [[0, -1], [6, -1], [6, 4]])
  assert.deepEqual(laneOffset(track, 3, 2), [[0, 1], [4, 1], [4, 4]])
})

test('a straight diagonal has the same offset at repeated and very close vertices', () => {
  const t = Number.MIN_VALUE
  const points = [[0, 0], [t, t], [1, 1], [1, 1], [2, 2]]
  const lane = laneOffset({ points, lines: [3, 6] }, 3, 2 * Math.SQRT2)
  assert.deepEqual(lane, [[1, -1], [2, 0], [3, 1]])
})

test('a 45-degree join stays one cell from both supporting lines', () => {
  const points = [[0, 0], [4, 0], [8, 4]]
  const lane = laneOffset({ points, lines: [3, 6] }, 6, 2)
  checkPath(lane, [[0, 1], [5 - Math.SQRT2, 1], [8 - Math.SQRT1_2, 4 + Math.SQRT1_2]])
  for (let i = 0; i < 2; i++) {
    near(distance(lane[i], points[i], points[i + 1]), 1)
    near(distance(lane[i + 1], points[i], points[i + 1]), 1)
  }
})

test('an acute bend bevels when its miter exceeds the limit times the offset', () => {
  const points = [[0, 0], [10, 0], [2, 6]]
  const track = { points, lines: [3, 6] }
  // The intersection is sqrt(6² + 2²) cells from the corner, or sqrt(10) offsets.
  checkPath(laneOffset(track, 3, 4, 3.5), [[0, -2], [16, -2], [3.2, 7.6]])
  const lane = laneOffset(track, 3, 4, 3)
  checkPath(lane, [[0, -2], [10, -2], [11.2, 1.6], [3.2, 7.6]])
  near(distance(lane[1], points[0], points[1]), -2)
  near(distance(lane[2], points[1], points[2]), -2)
  for (const [x, y] of lane.slice(1, 3)) assert.ok(Math.hypot(x - 10, y) <= 3 * 2)
})

test('reversing both orders retraces every lane through miters and bevels', () => {
  const points = [[0, 0], [10, 0], [10, 0], [2, 6], [6, 10], [6, 15]]
  const lines = [5, 2, 8, 4]
  const reversed = { points: points.toReversed(), lines: lines.toReversed() }
  for (const line of lines) {
    const lane = laneOffset({ points, lines }, line, 0.16, 2)
    checkPath(laneOffset(reversed, line, 0.16, 2).reverse(), lane)
  }
})

test('single lines and zero spacing return independent points without consecutive duplicates', () => {
  const points = [[0, 0], [0, 0], [2, 0], [5, 0], [5, 0], [5, 2], [5, 2]]
  const original = structuredClone(points)
  for (const [lines, spacing] of [[[4], 2], [[4, 8], 0]]) {
    const lane = laneOffset({ points, lines }, 4, spacing, 1)
    assert.deepEqual(lane, [[0, 0], [2, 0], [5, 0], [5, 2]])
    for (const point of lane) point[0] = 99
    assert.deepEqual(points, original)
  }
})

test('tiny edges survive and a near reversal bevels to finite endpoints', () => {
  const t = 1e-200
  const tiny = { points: [[0, 0], [t, 0], [t, 2 * t]], lines: [4, 9] }
  assert.deepEqual(laneOffset(tiny, 4, 2 * t), [[0, -t], [2 * t, -t], [2 * t, 2 * t]])
  const sharp = { points: [[0, 0], [5, 0], [0, 1e-10]], lines: [4, 9] }
  checkPath(laneOffset(sharp, 4, 2), [[0, -1], [5, -1], [5 + 2e-11, 1], [2e-11, 1 + 1e-10]])
})

test('missing lines, tracks without length and reversals are errors even on the centreline', () => {
  const track = { points: [[0, 0], [1, 1]], lines: [2] }
  assert.throws(() => laneOffset(track, 0, 1), /line/i)
  for (const points of [[], [[2, 1]], [[2, 1], [2, 1]]]) {
    assert.throws(() => laneOffset({ points, lines: [2] }, 2, 1), /length/i)
  }
  const points = [[1, 1], [4, 5], [4, 5], [-2, -3]]
  assert.throws(() => laneOffset({ points, lines: [2] }, 2, 0), /revers/i)
})

test('invalid geometry cannot produce non-finite coordinates', () => {
  const track = { points: [[0, 0], [1, 0]], lines: [1, 2] }
  for (const bad of [NaN, Infinity, -1]) {
    assert.throws(() => laneOffset(track, 1, bad), RangeError)
    assert.throws(() => laneOffset(track, 1, 1, bad), RangeError)
  }
  assert.throws(() => laneOffset({ ...track, points: [[0, 0], [Infinity, 0]] }, 1, 1), RangeError)
})
