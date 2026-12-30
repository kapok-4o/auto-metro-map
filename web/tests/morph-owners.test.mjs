import assert from 'node:assert/strict'
import test from 'node:test'
import { createMorph } from '../src/morph/index.ts'

function deepFreeze(value) {
  if (value && typeof value === 'object' && !Object.isFrozen(value)) {
    Object.freeze(value)
    for (const child of Object.values(value)) deepFreeze(child)
  }
  return value
}

function drawing(positions, bends) {
  const line = { id: 'L', name: 'Lake', color: '#006699' }
  const stations = [
    { id: 'a', name: 'Pier', lon: 0, lat: 0 },
    { id: 'b', name: 'Park', lon: 0.03, lat: 0.01 },
    { id: 'c', name: 'Hill', lon: 0.05, lat: -0.02 },
  ]
  const network = {
    name: 'Lake', stations, lines: [{ ...line, paths: [stations.map(s => s.id)] }],
  }
  const map = {
    name: 'Lake', attribution: '', lines: [{ ...line, short: 'L', mode: 'metro' }],
    stations: stations.map(({ id }, i) => ({ id, at: positions[i], lines: [0] })),
    tracks: bends.map((corners, i) => ({
      points: [positions[i], ...corners, positions[i + 1]], lines: [0],
    })),
    labels: stations.map(({ id, name }, i) => ({
      station: id, text: [name], anchor: 'start', angle: 0,
      at: [positions[i][0] + 0.3, positions[i][1] - 0.2],
    })),
  }
  return deepFreeze([network, map])
}

const lake = drawing(
  [[0, 0], [6, 2], [10, -2]],
  [[[2, 0], [4, 2]], [[8, 2], [8, -2]]],
)

const detour = drawing(
  [[1, 3], [7, -1], [12, 2]],
  [[[2, 3], [6, -1]], [[8, -1], [11, 2]]],
)

// A takes the even turns, B the odd ones. Hold each frame across a long
// scrub first, then alternate single seeks through both label fades.
const turns = [
  [0.43], [0.22, 0.74, 0.07, 1],
  [0.62, 0.93, 0.28, 1], [0.54],
  [0.07], [0.93], [0], [0.22], [0.43], [0],
  [0.81], [0.07], [0.93], [0.54], [0.28], [1],
]

function solo(input, side) {
  const morph = createMorph(...input)
  const steps = turns.filter((_, i) => i % 2 === side).flat()
  return steps.map(p => structuredClone(morph.frame(p)))
}

function checkOwners(first, second) {
  const expected = [solo(first, 0), solo(second, 1)]
  const morphs = [createMorph(...first), createMorph(...second)]
  let borrowed, saved
  for (const [i, steps] of turns.entries()) {
    const side = i % 2
    let frame
    for (const p of steps) {
      frame = morphs[side].frame(p)
      if (borrowed) assert.deepEqual(borrowed, saved, `turn ${i} at ${p} changed the other frame`)
      assert.deepEqual(frame, expected[side].shift(), `turn ${i} at ${p} differs from solo playback`)
    }
    borrowed = frame
    saved = structuredClone(borrowed)
  }
}

test('morphs sharing the same frozen network and map own their frames', () => {
  checkOwners(lake, lake)
})

test('morphs with matching station IDs and different bends own their frames', () => {
  checkOwners(lake, detour)
})
