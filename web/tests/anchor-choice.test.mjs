import { test } from 'node:test'
import assert from 'node:assert/strict'
import { rememberLine } from '../src/replay.ts'

function save(stations, added, stops) {
  const base = { stations }
  const preview = { stations: [...structuredClone(stations), ...added] }
  const line = { id: 'new', name: 'New', short: 'N', color: '#009988', stops }
  const before = structuredClone({ base, preview, line })
  const saved = rememberLine(base, preview, line, 3)
  assert.deepEqual({ base, preview, line }, before)
  return saved
}

test('equal distances from the preview point break ties by station ID in either base order', () => {
  // S1, S10, S2 and s0 are five units away. A is closer to the draft but six from the preview.
  const stations = [
    { id: 'S2', at: [10, 5] },
    { id: 'S1', at: [13, 14] },
    { id: 'A', at: [16, 10] },
    { id: 's0', at: [5, 10] },
    { id: 'S10', at: [6, 13] },
  ]
  const added = [{ id: 'fixed', at: [10, 10] }]
  const stops = [{ id: 'A' }, { id: 'fixed', name: 'Fixed', at: [15, 10] }]
  const saved = save(stations, added, stops)
  assert.deepEqual(saved.stops[1], {
    id: 'fixed', name: 'Fixed', at: [10, 10],
    anchors: [
      { station: 'S1', offset: [-3, -4] },
      { station: 'S10', offset: [4, -3] },
      { station: 'S2', offset: [0, 5] },
    ],
  })
  assert.deepEqual(saved.placement, { level: 3, intervals: [6] })
  assert.deepEqual(save(stations.toReversed(), added, stops), saved)
})

// Keep the thresholds and both neighbouring values exactly representable.
const step = 2 ** -30
for (const [distance, radius] of [[1, 5], [3.25, 7.5]]) {
  const first = { id: 'first', at: [distance, 0] }
  const firstAnchor = { station: 'first', offset: [-distance, 0] }
  const added = [{ id: 'fixed', at: [0, 0] }]
  const stops = [{ id: 'first' }, { id: 'fixed', name: 'Fixed', at: [0, 1] }]

  for (const [side, delta] of [['just below', -step], ['at', 0], ['just above', step]]) {
    test(`candidate ${side} 0.75 from the first anchor (radius ${radius})`, () => {
      const gap = 0.75 + delta
      const saved = save([
        { id: 'far', at: [0, -4] },
        { id: 'next', at: [distance, 1] },
        { id: 'candidate', at: [distance, gap] },
        first,
      ], added, stops)
      // Only separation from first matters, even though next is close to candidate.
      const next = { station: 'next', offset: [-distance, -1] }
      assert.deepEqual(saved.stops[1].anchors, delta < 0
        ? [firstAnchor, next, { station: 'far', offset: [0, 4] }]
        : [firstAnchor, { station: 'candidate', offset: [-distance, -gap] }, next])
    })

    test(`candidate ${side} radius ${radius} from the preview when the nearest is ${distance} away`, () => {
      const reach = radius + delta
      const saved = save([{ id: 'candidate', at: [-reach, 0] }, first], added, stops)
      assert.deepEqual(saved.stops[1].anchors, delta > 0
        ? [firstAnchor]
        : [firstAnchor, { station: 'candidate', offset: [reach, 0] }])
    })
  }
}

test('without base stations, fixed stops keep their draft points but intervals use the preview', () => {
  const stops = [
    { id: 'west', name: 'West', at: [-8, 0] },
    { id: 'east', name: 'East', at: [4, 0] },
  ]
  const saved = save([], [{ id: 'east', at: [3, 4] }, { id: 'west', at: [2, 3] }], stops)
  assert.deepEqual(saved.stops, stops)
  assert.deepEqual(saved.placement, { level: 3, intervals: [Math.SQRT2] })
})

test('automatic and existing stops contribute preview intervals without becoming fixed', () => {
  const stations = [{ id: 'hub', at: [-3, 4] }, { id: 'end', at: [0, -11] }]
  const added = [{ id: 'auto', at: [0, -4] }, { id: 'fixed', at: [0, 0] }]
  const saved = save(stations, added, [
    { id: 'hub' },
    { id: 'fixed', name: 'Fixed', at: [1, -10] },
    { id: 'auto', name: 'Auto' },
    { id: 'end' },
  ])
  assert.deepEqual(saved.stops, [
    { id: 'hub' },
    {
      id: 'fixed', name: 'Fixed', at: [0, 0],
      anchors: [
        { station: 'hub', offset: [3, -4] },
        { station: 'end', offset: [0, 11] },
      ],
    },
    { id: 'auto', name: 'Auto' },
    { id: 'end' },
  ])
  assert.deepEqual(saved.placement, { level: 3, intervals: [5, 4, 7] })
})
