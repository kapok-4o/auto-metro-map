import assert from 'node:assert/strict'
import test from 'node:test'
import { readdirSync, readFileSync } from 'node:fs'
import { spawnSync } from 'node:child_process'
import { createMorph, type Frame, type Map, type Network, type Point } from '../index.ts'

function near(actual: number, expected: number, tolerance = 1e-9) {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected}`)
}

function fixture(source: Point[], target: Point[], closed = false): [Network, Map] {
  const stations = source.map(([x, y], i) => ({
    id: String(i), name: String(i), lon: x / 111320, lat: -y / 110574,
  }))
  const path = stations.map(s => s.id)
  if (closed) path.push('0')
  const line = { id: '0', color: '#123456', name: 'line' }
  return [
    { name: '', stations, lines: [{ ...line, paths: [path] }] },
    {
      name: '', attribution: '', lines: [{ ...line, short: 'L', mode: 'metro' }],
      stations: target.map((at, i) => ({ id: String(i), at, lines: [0] })),
      tracks: path.slice(1).map((id, i) => ({ points: [target[i], target[+id]], lines: [0] })),
      labels: target.map(([x, y], i) => ({
        station: String(i), text: [String(i)], at: [x + 0.2, y - 0.3], anchor: 'start', angle: 0,
      })),
    },
  ]
}

function checkTarget(frame: Frame, map: Map) {
  assert.deepEqual(frame, { ...map, labels: map.labels.map(l => ({ ...l, opacity: 1 })) })
}

test('north-up least squares by station id, exact map, reversible seeks and still labels', () => {
  // Centered dot product 12, sum of squared radii 4. Translation is (10, 20).
  const [network, map] = fixture([[-1, 0], [1, 0], [0, -1], [0, 1]],
    [[8, 19], [12, 21], [11, 16], [9, 24]])
  network.stations.reverse()
  const original = structuredClone(map)
  const m = createMorph(network, map)
  const start = structuredClone(m.frame(0))
  assert.deepEqual(start.stations.map(s => s.at), [[7, 20], [13, 20], [10, 17], [10, 23]])
  const fade = m.frame(0.07)
  assert.deepEqual(fade.stations, start.stations)
  assert.deepEqual(fade.labels[0].at, start.labels[0].at)
  near(fade.labels[0].opacity, 0.5)
  const mid = structuredClone(m.frame(0.45))
  assert.ok(mid.labels.every(l => l.opacity === 0))
  assert.deepEqual(m.frame(0.93).stations, map.stations)
  checkTarget(m.frame(1), map)
  assert.deepEqual(m.frame(0.45), mid)
  assert.deepEqual(m.frame(0.49, true), start)
  checkTarget(m.frame(0.5, true), map)
  assert.deepEqual(m.frame(-1), start)
  checkTarget(m.frame(Infinity), map)
  assert.deepEqual(m.frame(NaN), start)
  assert.deepEqual(map, original)
})

function side(a: Point, b: Point, c: Point) {
  return (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

function intersects(a: Point, b: Point, c: Point, d: Point) {
  return side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0
}

// Check the two translation and one scale normal equations independently of
// the implementation. East and south must share one positive scale.
function checkFit(network: Network, map: Map, frame: Frame) {
  const stations = new globalThis.Map(network.stations.map(s => [s.id, s]))
  const lat = network.stations.reduce((sum, s) => sum + s.lat, 0) / network.stations.length
  const east = 111320 * Math.cos(lat * Math.PI / 180)
  const first = stations.get(frame.stations[0].id)!
  const [x, y] = frame.stations[0].at
  let dx = 0, dy = 0, dot = 0, norm = 0, scale = 0
  for (let i = 0; i < frame.stations.length; i++) {
    const station = frame.stations[i], p = stations.get(station.id)!
    const [u, v] = station.at, [a, b] = map.stations[i].at
    const lon = (p.lon - first.lon) * east, lat = (first.lat - p.lat) * 110574
    dx += u - a
    dy += v - b
    dot += (u - x) * (u - a) + (v - y) * (v - b)
    norm += (u - x) ** 2 + (v - y) ** 2
    if (scale === 0 && lon !== 0) scale = (u - x) / lon
    if (scale === 0 && lat !== 0) scale = (v - y) / lat
    near(u - x, scale * lon)
    near(v - y, scale * lat)
  }
  assert.ok(scale > 0)
  near(dx / frame.stations.length, 0)
  near(dy / frame.stations.length, 0)
  near(dot / norm, 0)
}

// Test an affine distortion as well as the real output. It moves every city
// even when the current route stage is just a uniform scale of geography.
// The positive determinant keeps the set of crossings unchanged at the ends.
function distort(map: Map): Map {
  const transform = ([x, y]: Point): Point => [3 + 1.08 * x - 0.32 * y, 2 + 0.44 * x + 0.87 * y]
  return {
    ...map,
    stations: map.stations.map(s => ({ ...s, at: transform(s.at) })),
    labels: map.labels.map(l => ({ ...l, at: transform(l.at) })),
    tracks: map.tracks.map(t => ({ ...t, points: t.points.map(transform) })),
  }
}

function crossingPairs(map: Map) {
  const pairs = new Set<number>()
  const tracks = map.tracks
  // Disjoint bounding boxes cannot contribute a proper crossing. Most
  // tracks in a full city never come close to one another.
  const bounds = tracks.map(({ points }) => {
    const x = points.map(p => p[0]), y = points.map(p => p[1])
    return { left: Math.min(...x), right: Math.max(...x), top: Math.min(...y), bottom: Math.max(...y) }
  })
  for (let i = 0; i < tracks.length; i++) {
    const a = tracks[i].points
    for (let j = 0; j < i; j++) {
      const p = bounds[i], q = bounds[j]
      if (p.right < q.left || q.right < p.left || p.bottom < q.top || q.bottom < p.top) continue
      const b = tracks[j].points
      for (let k = 1; k < a.length; k++) {
        for (let l = 1; l < b.length; l++) {
          if (intersects(a[k - 1], a[k], b[l - 1], b[l])) pairs.add(i * tracks.length + j)
        }
      }
    }
  }
  return pairs
}

// At 120 equal steps bound every point's travel, not just that of the stops.
// Compare coordinates in place so retaining a borrowed frame cannot mask a jump.
function sweep(network: Network, map: Map, limit: number, city = false) {
  const m = createMorph(network, map)
  const frame = m.frame(0)
  const allowed = city ? new Set([...crossingPairs(frame), ...crossingPairs(map)]) : undefined
  if (city) checkFit(network, map, frame)
  const points = [
    ...frame.stations.map(s => s.at),
    ...frame.tracks.flatMap(t => t.points),
    ...frame.labels.map(l => l.at),
  ]
  const previous = structuredClone(points)
  let max = 0
  for (let i = 1; i <= 120; i++) {
    assert.equal(m.frame(i / 120), frame)
    if (allowed) {
      for (const pair of crossingPairs(frame)) {
        assert.ok(allowed.has(pair), `new crossing at step ${i}, pair ${pair}`)
      }
    }
    for (let j = 0; j < points.length; j++) {
      const p = points[j], last = previous[j]
      max = Math.max(max, Math.hypot(last[0] - p[0], last[1] - p[1]))
      last[0] = p[0]
      last[1] = p[1]
    }
    for (const { points: path } of frame.tracks) {
      for (let j = 1; j < path.length; j++) {
        for (let k = j + 2; k < path.length; k++) {
          assert.ok(!intersects(path[j - 1], path[j], path[k - 1], path[k]))
        }
      }
    }
  }
  assert.ok(max <= limit, `step ${max} exceeds ${limit}`)
  checkTarget(frame, map)
  return max
}

test('arc length preserves bends, reversed edges, duplicates and live endpoints', () => {
  const [network, map] = fixture([[0, 0], [6, 0]], [[0, 0], [6, 0]])
  map.tracks[0].points = [[6, 0], [6, 2], [6, 2], [0, 2], [0, 0]]
  const m = createMorph(network, map)
  const points = m.frame(0).tracks[0].points
  near(points[1][0], 4.8)
  near(points[3][0], 1.2)
  assert.ok(points.every(p => p[1] === 0))
  assert.equal(m.frame(0.5).tracks[0].points, points)
  assert.equal(points[0], m.frame(0.5).stations[1].at)
  assert.deepEqual(points[1], points[2])
  assert.ok(points[1][1] > 0 && points[1][1] < 2)
  sweep(network, map, 0.07)
})

function ring(count: number, angle: number) {
  const circle = (a: number): Point => [Math.cos(a) * 10, Math.sin(a) * 10]
  const angles = Array.from({ length: count }, (_, i) => i * 2 * Math.PI / count)
  return fixture(angles.map(circle), angles.map(a => circle(a + angle)), true)
}

test('a rotating ring never contracts below its fitted radius or folds over', () => {
  const [network, map] = ring(24, Math.PI / 3)
  const m = createMorph(network, map)
  let last = 5
  for (let i = 0; i <= 120; i++) {
    const { stations } = m.frame(i / 120)
    const radius = Math.hypot(...stations[0].at)
    assert.ok(radius >= last - 1e-9)
    for (let j = 0; j < stations.length; j++) {
      const p = stations[j].at, q = stations[(j + 1) % stations.length].at
      near(Math.hypot(...p), radius)
      assert.ok(side([0, 0], p, q) > 0)
    }
    last = radius
  }
  sweep(network, map, 0.3)
})

test('a crossing shared by two services starts at the geographic intersection', () => {
  const [network, map] = fixture([[-2, 0], [2, 0], [0, -2], [0, 2]],
    [[-2, 0], [2, 0], [0, -2], [0, 2]])
  network.lines[0].paths = [['0', '1'], ['2', '3']]
  map.tracks = map.stations.map(s => ({ points: [s.at, [0.5, 0.25]], lines: [0] }))
  const m = createMorph(network, map)
  assert.deepEqual(m.frame(0).tracks[0].points[1], [0, 0])
  const { tracks } = m.frame(0.5)
  assert.ok(tracks.every(t => t.points[1] === tracks[0].points[1]))
  sweep(network, map, 0.02)
})

test('empty, missing and coincident data are finite', () => {
  const [network, map] = fixture([], [])
  checkTarget(createMorph(network, map).frame(1), map)
  const [partial, odd] = fixture([[0, 0], [0, 0]], [[0, 0], [0, 0], [1, 1]])
  odd.tracks.push({ lines: [], points: [] }, { lines: [], points: [[1, 1]] })
  odd.tracks[0].points.push([0, 0])
  sweep(partial, odd, 0.01)
})

test('500 moving stations with labels and two bends per track', t => {
  const [network, map] = ring(500, 0.8)
  for (const track of map.tracks) {
    const [a, b] = track.points
    track.points = [a, [a[0] + 0.03, a[1]], [b[0] + 0.03, b[1]], b]
  }
  const m = createMorph(network, map)
  for (let i = 0; i < 500; i++) m.frame((i % 121) / 120)
  const times = new Float64Array(3000)
  // Wall time includes scheduler pauses. Check the thread's own work on
  // every frame as well, and keep wall-time outliers in the report.
  const cpu = typeof process.threadCpuUsage === 'function' ? new Float64Array(times.length) : undefined
  let over = 0, peak = 0
  for (let i = 0; i < times.length; i++) {
    const before = process.threadCpuUsage?.()
    const start = performance.now()
    m.frame(0.15 + 0.7 * (i % 121) / 120)
    times[i] = performance.now() - start
    if (before && cpu) {
      const elapsed = process.threadCpuUsage(before)
      cpu[i] = (elapsed.user + elapsed.system) / 1000
    }
    if (times[i] >= 2) over++
    if (times[i] > times[peak]) peak = i
  }
  const peakCpu = cpu?.[peak]
  times.sort()
  const mean = times.reduce((sum, ms) => sum + ms) / times.length
  const max = times[times.length - 1]
  t.diagnostic(
    `500 stations, ms/frame: mean ${mean.toFixed(4)}, p99 ${times[2970].toFixed(4)}, ` +
    `max ${max.toFixed(4)}, ${over} wall times >= 2 ms`,
  )
  if (cpu && peakCpu !== undefined) {
    const maxCpu = Math.max(...cpu)
    t.diagnostic(`Thread CPU: ${peakCpu.toFixed(4)} ms at slowest wall time, max ${maxCpu.toFixed(4)} ms`)
    assert.ok(maxCpu < 2)
  } else {
    assert.ok(max < 2)
  }
  assert.ok(times[2970] < 2)
})

test('all example networks through the current Rust layout', t => {
  const files = readdirSync('examples').filter(s => s.endsWith('.json')).sort()
  const result = spawnSync(process.execPath, [
    '--experimental-strip-types', 'web/src/morph/tests/export.mts', ...files.map(f => 'examples/' + f),
  ], { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 })
  assert.equal(result.status, 0, result.stderr)
  const maps = result.stdout.trim().split('\n')
  const reports = result.stderr.split('\n').filter(s => s.startsWith('{'))
  assert.equal(maps.length, files.length)
  assert.equal(reports.length, files.length)
  files.forEach((file, i) => {
    const network: Network = JSON.parse(readFileSync('examples/' + file, 'utf8'))
    const map: Map = JSON.parse(maps[i])
    const quality = JSON.parse(reports[i])
    assert.equal(quality.missing_stations, 0)
    assert.equal(quality.stations, map.stations.length)
    const max = sweep(network, map, 1, true)
    const warped = sweep(network, distort(map), 1, true)
    t.diagnostic(
      `${file}: ${quality.stations} stations, ${quality.hops} hops, ${quality.labelled} labels, ` +
      `${quality.bends} bends, max step ${max.toExponential(2)}, distorted ${warped.toFixed(4)}`,
    )
  })
})

test('a backward leg unfolds without collapsing, even across the angle cut', () => {
  const [network, map] = fixture([[0, 0], [3, 0]], [[0, 0], [3, 0]])
  map.tracks[0].points = [[0, 0], [0, 1], [-2, 1], [-2, 2], [3, 2], [3, 0]]
  const m = createMorph(network, map)
  for (let i = 0; i <= 120; i++) {
    const points = m.frame(i / 120).tracks[0].points
    const [a, b, c] = points
    const first = Math.hypot(b[0] - a[0], b[1] - a[1])
    const second = Math.hypot(c[0] - b[0], c[1] - b[1])
    assert.ok(first >= 3 / 11 - 1e-9)
    near(second, 2 * first)
    assert.ok(side(a, b, c) >= -1e-9)
  }
  sweep(network, map, 0.25)
})

test('a local ring keeps its size even when outer branches do not rotate', () => {
  const [network, map] = ring(16, 2 * Math.PI / 3)
  const [other, outer] = fixture([[-200, 0], [200, 0]], [[-200, 0], [200, 0]])
  for (let i = 0; i < 2; i++) {
    const id = 'outside' + i
    network.stations.push({ ...other.stations[i], id })
    map.stations.push({ ...outer.stations[i], id })
    network.lines[0].paths.push([id, String(8 * (1 - i))])
    map.tracks.push({ lines: [0], points: [outer.stations[i].at, map.stations[8 * (1 - i)].at] })
  }
  const m = createMorph(network, map)
  const radius = Math.hypot(...m.frame(0).stations[0].at)
  for (let i = 0; i <= 120; i++) {
    const { stations } = m.frame(i / 120)
    for (let j = 0; j < 16; j++) {
      const p = stations[j].at, q = stations[(j + 1) % 16].at
      assert.ok(Math.hypot(...p) >= radius - 1e-9)
      assert.ok(side([0, 0], p, q) > 0)
    }
  }
  sweep(network, map, 0.5)
})

test('turns on a winding track do not stretch its legs past their final lengths', () => {
  const [network, map] = fixture([[0, 0], [1, -1]], [[0, 0], [1, -1]])
  map.tracks[0].points = [[0, 0], [2, 0], [2, -2], [-2, -2], [-2, -1], [1, -1]]
  const m = createMorph(network, map)
  for (let i = 0; i <= 120; i++) {
    const [a, b] = m.frame(i / 120).tracks[0].points
    assert.ok(Math.hypot(b[0] - a[0], b[1] - a[1]) <= 2 + 1e-9)
  }
  sweep(network, map, 0.4)
})

test('consecutive crossings follow line ids through intermediate junctions', () => {
  const geo: Point[] = [[-3, 0], [3, 0], [-1, -1], [-1, 1], [1, -1], [1, 1]]
  const [network, map] = fixture(geo, geo)
  network.lines = [2, 1, 0].map(i => ({
    ...network.lines[0], id: String(i), paths: [[String(2 * i), String(2 * i + 1)]],
  }))
  map.lines = [0, 1, 2].map(i => ({ ...map.lines[0], id: String(i) }))
  const c: Point = [-1.1, -0.2], d: Point = [1.2, 0.1]
  map.tracks = [
    { lines: [0], points: [geo[0], c] }, { lines: [0], points: [c, d] },
    { lines: [0], points: [d, geo[1]] }, { lines: [1], points: [geo[2], c] },
    { lines: [1], points: [c, geo[3]] }, { lines: [2], points: [geo[4], d] },
    { lines: [2], points: [d, geo[5]] },
  ]
  const m = createMorph(network, map)
  const [a, b] = m.frame(0).tracks[1].points
  near(a[0], -1)
  near(b[0], 1)
  near(a[1], 0)
  near(b[1], 0)
  sweep(network, map, 0.01)
})

test('a half turn preserves north at the start and does not flatten the ring', () => {
  const [network, map] = ring(12, Math.PI)
  const m = createMorph(network, map)
  const first = m.frame(0).stations[0].at
  near(first[0], 10)
  near(first[1], 0)
  for (let i = 0; i <= 120; i++) {
    for (const s of m.frame(i / 120).stations) near(Math.hypot(...s.at), 10)
  }
  checkTarget(m.frame(1), map)
})

test('coincident station markers on different services use distinct geographic stops', () => {
  const [network, map] = fixture([[-3, 0], [-1, 0], [1, 0], [3, 0]], [[-3, 0], [0, 0], [0, 0], [3, 0]])
  map.lines.push({ ...map.lines[0], id: '1' })
  network.lines[0].paths = [['0', '1']]
  network.lines.push({ ...network.lines[0], id: '1', paths: [['2', '3']] })
  map.stations[2].lines = [1]
  map.stations[3].lines = [1]
  map.tracks[2].lines = [1]
  map.tracks.splice(1, 1)
  const m = createMorph(network, map)
  const { tracks, stations } = m.frame(0)
  assert.equal(tracks[0].points[1], stations[1].at)
  assert.equal(tracks[1].points[0], stations[2].at)
  assert.ok(stations[1].at[0] < stations[2].at[0])
  checkTarget(m.frame(1), map)
})
