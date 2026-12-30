import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createTrainPose } from '../src/geometry/train-pose.ts'

// In travel order the three edges measure 2, 5 and 9 grid cells.
const map = {
  lines: [{ id: 'A' }, { id: 'B' }],
  tracks: [
    { lines: [1], points: [[5, 13], [5, 4]] },
    { lines: [0, 1], points: [[0, 0], [2, 0], [5, 4]] },
  ],
}
const trip = [{ track: 1, reverse: false }, { track: 0, reverse: true }]

test('distance determines the position and bends use the outgoing edge', () => {
  const pose = createTrainPose(map, 1, trip)
  assert.deepEqual(pose(1 / 16), { at: [1, 0], tangent: [1, 0], track: 1 })
  assert.deepEqual(pose(2 / 16), { at: [2, 0], tangent: [0.6, 0.8], track: 1 })
  assert.deepEqual(pose(4.5 / 16), { at: [3.5, 2], tangent: [0.6, 0.8], track: 1 })
  assert.deepEqual(pose(7 / 16), { at: [5, 4], tangent: [0, 1], track: 0 })
  assert.deepEqual(pose(0.5), { at: [5, 5], tangent: [0, 1], track: 0 })
})

test('reversing the trip retraces the route and leaves each bend in the new direction', () => {
  const forward = createTrainPose(map, 1, trip)
  const back = createTrainPose(map, 1, trip.toReversed().map(({ track, reverse }) => ({ track, reverse: !reverse })))
  for (const p of [0, 1 / 16, 4.5 / 16, 0.5, 1]) {
    const { at, tangent, track } = forward(p)
    assert.deepEqual(back(1 - p), { at, tangent: tangent.map(v => v === 0 ? 0 : -v), track })
  }
  assert.deepEqual(back(9 / 16), { at: [5, 4], tangent: [-0.6, -0.8], track: 1 })
  assert.deepEqual(back(14 / 16), { at: [2, 0], tangent: [-1, 0], track: 1 })
})

function drawing(...paths) {
  return { lines: [{ id: 'A' }], tracks: paths.map(points => ({ lines: [0], points })) }
}

const along = track => ({ track, reverse: false })

test('the outgoing track starts exactly at the normalized junction distance', () => {
  const route = drawing([[0, 0], [15, 0]], [[15, 0], [15, -7]])
  const pose = createTrainPose(route, 0, [along(0), along(1)])
  assert.equal(pose(15 / 22 - Number.EPSILON).track, 0)
  assert.deepEqual(pose(15 / 22), { at: [15, 0], tangent: [0, -1], track: 1 })
})

test('a loop skips repeated points and stationary legs but keeps the final arrival heading', () => {
  const loop = drawing(
    [[0, 0], [0, 0]],
    [[0, 0], [0, 0], [3, 0], [3, 0], [3, 4]],
    [[3, 4], [3, 4]],
    [[3, 4], [0, 0], [0, 0]],
  )
  const pose = createTrainPose(loop, 0, [0, 1, 2, 3, 0].map(along))
  assert.deepEqual(pose(0), { at: [0, 0], tangent: [1, 0], track: 1 })
  assert.deepEqual(pose(3 / 12), { at: [3, 0], tangent: [0, 1], track: 1 })
  assert.deepEqual(pose(7 / 12), { at: [3, 4], tangent: [-0.6, -0.8], track: 3 })
  assert.deepEqual(pose(1), { at: [0, 0], tangent: [-0.6, -0.8], track: 3 })
})

test('a train can immediately double back on the same track', () => {
  const pose = createTrainPose(map, 1, [along(1), { track: 1, reverse: true }])
  assert.deepEqual(pose(0.5), { at: [5, 4], tangent: [-0.6, -0.8], track: 1 })
  assert.deepEqual(pose(1), { at: [0, 0], tangent: [-1, 0], track: 1 })
})

test('only finite progress can be clamped', () => {
  const pose = createTrainPose(map, 1, trip)
  assert.deepEqual(pose(-2), { at: [0, 0], tangent: [1, 0], track: 1 })
  assert.deepEqual(pose(3), { at: [5, 13], tangent: [0, 1], track: 0 })
  for (const p of [NaN, Infinity, -Infinity]) assert.throws(() => pose(p), RangeError)
})

test('every leg needs a valid index, direction, line and matching start point', () => {
  assert.throws(() => createTrainPose(map, 2, trip), /line/i)
  for (const index of [-1, 0.5, 2]) {
    assert.throws(() => createTrainPose(map, 1, [along(1), along(index)]), /track/i)
  }
  assert.throws(() => createTrainPose(map, 1, [{ track: 1, reverse: 'false' }]), /direction/i)
  assert.throws(() => createTrainPose(map, 0, trip), /line/i)
  assert.throws(() => createTrainPose(map, 1, [along(1), along(0)]), /disconnect/i)
  const route = drawing([[0, 0], [1, 0]], [[2, 0], [2, 0]], [])
  assert.throws(() => createTrainPose(route, 0, [along(0), along(1)]), /disconnect/i)
  assert.throws(() => createTrainPose(route, 0, [along(0), along(2)]), /points/i)
  assert.throws(() => createTrainPose(route, 0, [along(1)]), /zero/i)
  assert.throws(() => createTrainPose(route, 0, []), /zero/i)
  assert.throws(() => createTrainPose(drawing([[0, 0], [Infinity, 0]]), 0, [along(0)]), /finite/i)
})

test('queries and edits to a returned pose leave other results unchanged', () => {
  const route = drawing([[0, 0], [0, 4], [3, 4]])
  const pose = createTrainPose(route, 0, [along(0)])
  const saved = pose(0)
  pose(1)
  pose(0.8)
  assert.deepEqual(saved, { at: [0, 0], tangent: [0, 1], track: 0 })
  saved.at[0] = 99
  saved.tangent[1] = 0
  assert.deepEqual(pose(0), { at: [0, 0], tangent: [0, 1], track: 0 })
  assert.deepEqual(route.tracks[0].points[0], [0, 0])
})

function near(actual, expected) {
  assert.ok(Math.abs(actual - expected) < 1e-10, `${actual} differs from ${expected}`)
}

test('out-of-order samples agree with walking the polyline from scratch', () => {
  const points = Array.from({ length: 65 }, (_, i) => [i - 32, i * i % 11])
  const split = 17
  const route = drawing(points.slice(0, split + 1), points.slice(split).reverse())
  const pose = createTrainPose(route, 0, [along(0), { track: 1, reverse: true }])
  const lengths = points.slice(1).map(([x, y], i) => Math.hypot(x - points[i][0], y - points[i][1]))
  const total = lengths.reduce((sum, n) => sum + n, 0)
  for (let i = 0; i < 257; i++) {
    const p = (i * 97 % 257) / 256
    const { at, tangent, track } = pose(p)
    let d = p * total, j = 0
    while (j + 1 < lengths.length && d >= lengths[j]) d -= lengths[j++]
    assert.equal(track, j < split ? 0 : 1)
    near(Math.hypot(...tangent), 1)
    for (const axis of [0, 1]) {
      const a = points[j][axis], b = points[j + 1][axis]
      near(at[axis], a + (b - a) * (d / lengths[j]))
      near(tangent[axis], (b - a) / lengths[j])
    }
  }
})
