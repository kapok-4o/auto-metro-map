import { test } from 'node:test'
import assert from 'node:assert/strict'
import { pickMap } from '../src/geometry/map-pick.ts'
import { fit, fromGrid, projection, toGrid } from '../src/view.ts'

const transform = projection({ x: -50, y: -50, width: 100, height: 100, cell: 10 }, 100, 100, fit)

test('the closest station within tolerance beats a direct track hit, breaking ties by id', () => {
  const map = {
    stations: [
      { id: 'a', at: [0, 2], lines: [0] },
      { id: 'z', at: [-1, 0], lines: [1] },
      { id: 'b', at: [1, 0], lines: [2, 0] },
    ],
    tracks: [{ points: [[-1, 0], [1, 0]], lines: [0] }],
  }
  const point = { x: 0, y: 0 }
  assert.deepEqual(pickMap(map, transform, point, 20), {
    kind: 'station', station: 'b', lines: [2, 0], at: [1, 0], distancePx: 10,
  })
  assert.equal(pickMap(map, transform, point, 10).station, 'b')
  assert.equal(pickMap(map, transform, point, 9.99).track, 0)
})

test('a diagonal after a bend and repeated vertex keeps all shared lines', () => {
  const map = {
    stations: [],
    tracks: [{ points: [[-2, 0], [0, 0], [0, 0], [4, 4]], lines: [2, 0, 1] }],
  }
  const point = { x: 12, y: 18 }
  const distancePx = Math.hypot(3, 3)
  assert.deepEqual(pickMap(map, transform, point, distancePx), {
    kind: 'track', track: 0, lines: [2, 0, 1], at: [1.5, 1.5], distancePx,
  })
  assert.equal(pickMap(map, transform, point, distancePx - 0.001), undefined)
})

test('projections beyond either end clamp to the segment, including the tolerance boundary', () => {
  const map = { stations: [], tracks: [{ points: [[0, 0], [3, 0]], lines: [1] }] }
  for (const [point, at] of [[{ x: -3, y: -4 }, [0, 0]], [{ x: 33, y: 4 }, [3, 0]]]) {
    assert.deepEqual(pickMap(map, transform, point, 5), {
      kind: 'track', track: 0, lines: [1], at, distancePx: 5,
    })
    assert.equal(pickMap(map, transform, point, 4.99), undefined)
  }
})

test('a zero-length segment can be picked as a point, an empty track cannot', () => {
  const point = { x: 20, y: -10 }
  const map = { stations: [], tracks: [{ points: [], lines: [0] }] }
  assert.equal(pickMap(map, transform, point, 0), undefined)
  map.tracks.push({ points: [[2, -1], [2, -1]], lines: [1] })
  assert.deepEqual(pickMap(map, transform, point, 0), {
    kind: 'track', track: 1, lines: [1], at: [2, -1], distancePx: 0,
  })
})

test('a crossing selects the lowest tied track index without merging its neighbours', () => {
  const map = {
    stations: [],
    tracks: [
      { points: [[-2, 1], [2, 1]], lines: [0] },
      { points: [[-2, -2], [2, 2]], lines: [2, 1] },
      { points: [[0, -2], [0, 2]], lines: [0] },
    ],
  }
  assert.deepEqual(pickMap(map, transform, { x: 0, y: 0 }, 10), {
    kind: 'track', track: 1, lines: [2, 1], at: [0, 0], distancePx: 0,
  })
  assert.equal(pickMap(map, transform, { x: 0, y: 5 }, 10).track, 2)
})

test('invalid pixel tolerances throw even on an empty map', () => {
  const map = { stations: [], tracks: [] }
  for (const tolerance of [-1, NaN, Infinity, -Infinity]) {
    assert.throws(() => pickMap(map, transform, { x: 0, y: 0 }, tolerance), RangeError)
  }
})

const box = { x: -120, y: -80, width: 400, height: 200, origin: [-8, -6], cell: 20 }
const scene = {
  stations: [
    { id: 'east', at: [0, -5], lines: [0] },
    { id: 'west', at: [-5, -4], lines: [1, 0] },
  ],
  tracks: [
    { points: [[-5, -4], [-3, -6], [-1, -6], [0, -5]], lines: [0] },
    { points: [[-5, -4], [-5, -2], [-2, -1]], lines: [1, 2] },
  ],
}

test('the same station stays five pixels away across margins, pan and zoom without mutating inputs', () => {
  // The station is 20 SVG units left and 20 down from the viewBox centre.
  for (const [width, height, view, centre] of [
    [300, 600, { x: 13, y: -18, zoom: 0.5 }, { x: 5.5, y: -10.5 }],
    [900, 300, { x: -34, y: 17, zoom: 2 }, { x: -94, y: 77 }],
  ]) {
    const mapping = projection(box, width, height, view)
    const point = { x: centre.x + 3, y: centre.y + 4 }
    const before = structuredClone([scene, mapping, point])
    const hit = pickMap(scene, mapping, point, 5)
    assert.deepEqual(hit, { kind: 'station', station: 'west', lines: [1, 0], at: [-5, -4], distancePx: 5 })
    assert.equal(pickMap(scene, mapping, centre, 0).station, 'west')
    hit.at[0]++
    hit.lines.reverse()
    assert.deepEqual([scene, mapping, point], before)
  }
})

// Reference search: enumerate and sort candidates in screen space. Measure
// along each segment in pixels before converting the winning point to cells.
function screenPick(map, mapping, point, tolerance) {
  const hits = []
  function add(candidate, position) {
    const distancePx = Math.hypot(point.x - position.x, point.y - position.y)
    if (distancePx <= tolerance) hits.push({ ...candidate, position, distancePx })
  }
  for (const { id, at, lines } of map.stations) {
    add({ kind: 'station', station: id, lines }, fromGrid(at, mapping))
  }
  if (!hits.length) {
    for (const [track, { points, lines }] of map.tracks.entries()) {
      const path = points.map(at => fromGrid(at, mapping))
      for (let i = 1; i < path.length; i++) {
        const a = path[i - 1], b = path[i]
        const length = Math.hypot(b.x - a.x, b.y - a.y)
        const ux = (b.x - a.x) / (length || 1), uy = (b.y - a.y) / (length || 1)
        const along = (point.x - a.x) * ux + (point.y - a.y) * uy
        const offset = Math.max(0, Math.min(length, along))
        add({ kind: 'track', track, lines }, { x: a.x + ux * offset, y: a.y + uy * offset })
      }
    }
  }
  hits.sort((a, b) => a.distancePx - b.distancePx || (a.kind === 'station'
    ? a.station.localeCompare(b.station) : a.track - b.track))
  if (!hits.length) return
  const { position, ...hit } = hits[0]
  return { ...hit, at: toGrid(position, mapping) }
}

test('picks agree with an exhaustive screen-space search across the viewport', () => {
  for (const zoom of [0.5, 1.35, 2]) {
    const mapping = projection(box, 511, 393, { x: 27, y: -16, zoom })
    const before = structuredClone([scene, mapping])
    for (let y = -180; y <= 180; y += 13) {
      for (let x = -240; x <= 240; x += 11) {
        const point = { x, y }
        const expected = screenPick(scene, mapping, point, 14)
        const actual = pickMap(scene, mapping, point, 14)
        if (!expected) {
          assert.equal(actual, undefined)
          continue
        }
        const { at, distancePx, ...target } = actual
        const { at: grid, distancePx: pixels, ...reference } = expected
        assert.deepEqual(target, reference)
        assert.ok(Math.hypot(at[0] - grid[0], at[1] - grid[1]) < 1e-9)
        assert.ok(Math.abs(distancePx - pixels) < 1e-9)
      }
    }
    assert.deepEqual([scene, mapping], before)
  }
})
