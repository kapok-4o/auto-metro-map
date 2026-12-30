import assert from 'node:assert/strict'
import test from 'node:test'
import { createMorph, type Frame, type Map, type Network, type Point, type Water } from '../index.ts'
import { ease, vertex } from '../fit.ts'
import { bends, spurMotion } from '../tracks.ts'

// The two layouts agree on every stop. A bend opens up past the tip of
// the horizontal spur, pulling the tip and its label towards the junction.
const points: Point[] = [[0, 0], [2, 0], [-2.5, -2], [-2.5, 2], [1.5, -1], [1.5, 1]]
const line = { id: 'L', name: 'Line', color: '#123456' }
const geographicWater: Water[] = [
  { kind: 'river', name: 'River', points: [[0, 0], [1, 0]] },
  { kind: 'area', name: 'Lake', rings: [[[0, 0], [1, 0], [0, 1], [0, 0]]] },
]
const degrees = ([x, y]: Point): Point => [x / 111320, -y / 110574]
const network: Network = {
  name: '', lines: [{ ...line, paths: [['2', '0', '3'], ['0', '1'], ['4', '5']] }],
  stations: points.map(([x, y], i) => ({
    id: String(i), name: String(i), lon: x / 111320, lat: -y / 110574,
  })),
  water: geographicWater.map(w => w.kind === 'river'
    ? { ...w, points: w.points.map(degrees) }
    : { ...w, rings: w.rings.map(ring => ring.map(degrees)) }),
}
const map: Map = {
  name: '', attribution: '', lines: [{ ...line, mode: 'metro', short: 'L' }],
  stations: points.map((at, i) => ({ id: String(i), at, lines: [0] })),
  tracks: [
    { lines: [0], points: [points[2], points[0]] },
    { lines: [0], points: [points[0], points[3]] },
    { lines: [0], points: [points[0], points[1]] },
    { lines: [0], points: [points[4], [2.5, 0], points[5]] },
  ],
  labels: [{ station: '1', text: ['Tip'], at: [2, 1], angle: 0, anchor: 'start' }],
  water: [{ kind: 'river', name: 'River', points: [[0, 0], [1, 1]] }],
}

test('only the first moving frame samples the spur', t => {
  // Only spurMotion measures the horizontal hub-to-tip vector in this fixture.
  const hypot = t.mock.method(Math, 'hypot')
  const samples = () => hypot.mock.calls.filter(({ arguments: [x, y] }) => x === -2 && y === 0).length
  const morph = createMorph(network, map)
  for (const p of [0, 0.07, 0.14, 0.86, 0.93, 1]) morph.frame(p)
  morph.frame(0.49, true)
  morph.frame(0.5, true)
  assert.equal(samples(), 0)
  morph.frame(0.68)
  const count = samples()
  assert.ok(count > 0)
  for (const p of [0.32, 0, 1, 0.5]) morph.frame(p)
  assert.equal(samples(), count)
})

// Eager reference for this geometry. Only the tip and the bend need resetting.
function eager() {
  const frame: Frame = structuredClone({ ...map, labels: [{ ...map.labels[0], opacity: 1 }] })
  const tip = frame.stations[1].at
  const path = frame.tracks[3].points
  const fixed = (at: Point) => ({ ...vertex(at, at), at })
  const bend = bends(map.tracks[3].points, path, fixed(path[0]), fixed(path[2]))
  function place(t: number) {
    tip[0] = 2
    bend(ease((t - 0.2) / 0.8))
  }
  const adjust = spurMotion(frame.tracks, place)
  return (p: number) => {
    const t = Math.max(0, Math.min(1, (p - 0.14) / 0.72))
    place(t)
    adjust(t)
    frame.labels[0].at[0] = tip[0]
    frame.labels[0].opacity = ease(1 - p / 0.14) + ease((p - 0.86) / 0.14)
    frame.water = t === 0 ? geographicWater : map.water
    return frame
  }
}

test('seeking matches eager placement and keeps the borrowed coordinates', () => {
  const expected = eager()
  assert.ok(expected(0.5).stations[1].at[0] < 2)
  const morph = createMorph(network, map)
  const frame = morph.frame(0)
  const { stations, tracks, labels, water } = frame
  const tip = stations[1].at, path = tracks[3].points, bend = path[1], label = labels[0].at
  for (const p of [0, 1, 0.68, 0.32, 0.5, 0.93, 1, 0.07, 0, 0.32, 0.68]) {
    assert.equal(morph.frame(p), frame)
    assert.deepEqual(frame, expected(p))
    assert.equal(frame.stations, stations)
    assert.equal(frame.tracks, tracks)
    assert.equal(frame.labels, labels)
    assert.equal(frame.stations[1].at, tip)
    assert.equal(frame.tracks[2].points[1], tip)
    assert.equal(frame.tracks[3].points, path)
    assert.equal(path[1], bend)
    assert.equal(frame.labels[0].at, label)
    assert.equal(frame.water, p <= 0.14 ? water : map.water)
  }
})
