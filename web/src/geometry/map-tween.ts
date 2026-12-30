import type { Map as MetroMap, MapStation, Point, Track } from '../morph/model.ts'

export type MapTweenFrame =
  | { fade: true }
  | { fade: false; stations: MapStation[]; tracks: Track[] }

interface Edge extends Track {
  start: string
  end: string
}

function finite([x, y]: Point) {
  return Number.isFinite(x) && Number.isFinite(y)
}

function index(map: MetroMap) {
  if (new Set(map.lines.map(line => line.id)).size !== map.lines.length) return
  const stations = new Map<string, MapStation>()
  const positions = new Map<string, MapStation>()
  for (const { id, at, lines } of map.stations) {
    const key = at.join()
    if (!finite(at) || stations.has(id) || positions.has(key)) return
    const station: MapStation = { id, at: [...at], lines: [...lines] }
    stations.set(id, station)
    positions.set(key, station)
  }

  const tracks = new Map<string, Edge>()
  for (const { lines, points } of map.tracks) {
    if (points.length < 2 || !points.every(finite)) return
    const a = positions.get(points[0].join()), b = positions.get(points[points.length - 1].join())
    if (!a || !b || a === b) return
    // Line indices and the left-to-right order of services are local to each drawing.
    if (lines.some(i => !Number.isInteger(i) || !map.lines[i]) || new Set(lines).size !== lines.length) return
    const ids = lines.map(i => map.lines[i].id)
    const key = JSON.stringify([[a.id, b.id].sort(), ids.sort()])
    if (tracks.has(key)) return
    const bends = points.slice(1, -1).map((p): Point => [...p])
    tracks.set(key, { start: a.id, end: b.id, lines: [...lines], points: [a.at, ...bends, b.at] })
  }
  return { stations, tracks }
}

function lerp(a: number, b: number, t: number) {
  return a === b ? a : (1 - t) * a + t * b
}

function mix(a: Point, b: Point, t: number): Point {
  return [lerp(a[0], b[0], t), lerp(a[1], b[1], t)]
}

function collapsed([x, y]: Point, [u, v]: Point) {
  const tolerance = 8 * Number.EPSILON * Math.max(1, Math.abs(x), Math.abs(y), Math.abs(u), Math.abs(v))
  return Math.abs(x - u) <= tolerance && Math.abs(y - v) <= tolerance
}

function fractions(points: Point[]) {
  const distances = [0]
  let total = 0
  for (let i = 1; i < points.length; i++) {
    const [x, y] = points[i - 1]
    total += Math.hypot(points[i][0] - x, points[i][1] - y)
    distances.push(total)
  }
  if (!Number.isFinite(total) || total === 0) return
  return distances.map(d => d / total)
}

// The same bend can land a few ulps apart after a change of scale.
const fractionTolerance = 32 * Number.EPSILON

function sample(points: Point[], stops: number[], grid: number[]) {
  let i = 0
  return grid.map(f => {
    if (f === 1) return points[points.length - 1]
    while (stops[i] < f) i++
    if (stops[i] - f <= fractionTolerance) return points[i]
    return mix(points[i - 1], points[i], (f - stops[i - 1]) / (stops[i] - stops[i - 1]))
  })
}

function align(a: Edge, b: Edge) {
  const target = a.start === b.start ? b.points : b.points.slice().reverse()
  const x = fractions(a.points), y = fractions(target)
  if (!x || !y) return
  const grid = [0]
  for (const f of [...x, ...y].sort((u, v) => u - v)) {
    if (f - grid[grid.length - 1] > fractionTolerance && 1 - f > fractionTolerance) grid.push(f)
  }
  grid.push(1)
  return { from: sample(a.points, x, grid), to: sample(target, y, grid) }
}

interface Segment {
  a: Point
  b: Point
  left: number
  right: number
  top: number
  bottom: number
  track: number
  last: boolean
}

function side(a: Point, b: Point, p: Point) {
  const x = (b[0] - a[0]) * (p[1] - a[1]), y = (b[1] - a[1]) * (p[0] - a[0])
  return Math.abs(x - y) <= 8 * Number.EPSILON * (Math.abs(x) + Math.abs(y)) ? 0 : Math.sign(x - y)
}

function inside(s: Segment, [x, y]: Point) {
  return s.left <= x && x <= s.right && s.top <= y && y <= s.bottom
}

function contact(s: Segment, t: Segment) {
  const { a, b } = s, { a: c, b: d } = t
  const ac = side(a, b, c), ad = side(a, b, d)
  if (ac * ad > 0) return
  const ca = side(c, d, a), cb = side(c, d, b)
  if (ca * cb > 0) return

  if (!ac && !ad && !ca && !cb) {
    if (Math.min(s.right, t.right) > Math.max(s.left, t.left)
      || Math.min(s.bottom, t.bottom) > Math.max(s.top, t.top)) return 'overlap'
  }
  // Adjacent segments may meet at their shared vertex, but never double back over it.
  if (a === c || a === d || b === c || b === d) return
  // Count a contact at a bend once, on its outgoing segment.
  if ((!s.last && cb === 0 && inside(t, b)) || (!t.last && ad === 0 && inside(s, d))) return
  return 'point'
}

function contacts(paths: Point[][]) {
  const segments: Segment[] = []
  for (const [track, points] of paths.entries()) {
    for (let i = 1; i < points.length; i++) {
      const a = points[i - 1], b = points[i]
      segments.push({
        a, b, track, last: i === points.length - 1,
        left: Math.min(a[0], b[0]), right: Math.max(a[0], b[0]),
        top: Math.min(a[1], b[1]), bottom: Math.max(a[1], b[1]),
      })
    }
  }
  segments.sort((a, b) => a.left - b.left)
  const counts = new Map<string, number>()
  for (let i = 0; i < segments.length; i++) {
    const s = segments[i]
    for (let j = i + 1; j < segments.length; j++) {
      const t = segments[j]
      if (t.left > s.right) break
      if (t.top > s.bottom || t.bottom < s.top) continue
      const kind = contact(s, t)
      if (!kind) continue
      const key = [Math.min(s.track, t.track), Math.max(s.track, t.track), kind].join()
      counts.set(key, (counts.get(key) ?? 0) + 1)
    }
  }
  return counts
}

function prepare(from: MetroMap, to: MetroMap) {
  const a = index(from), b = index(to)
  if (!a || !b || a.stations.size !== b.stations.size || a.tracks.size !== b.tracks.size) return
  for (const id of a.stations.keys()) if (!b.stations.has(id)) return
  const pairs = []
  for (const [key, edge] of a.tracks) {
    const other = b.tracks.get(key)
    if (!other) return
    const pair = align(edge, other)
    if (!pair) return
    pairs.push(pair)
  }
  // Compare both inputs in the same track order, even if a crossing lies on a new vertex.
  const allowed = contacts(pairs.map(p => p.from))
  for (const [key, n] of contacts(pairs.map(p => p.to))) {
    allowed.set(key, Math.max(n, allowed.get(key) ?? 0))
  }
  return { a, b, pairs, allowed }
}

/**
 * Scrub in either direction. Interior frames use the first map's ordering and line indices.
 * A fade asks the caller to crossfade the originals without drawing an intermediate path.
 */
export function createMapTween(from: MetroMap, to: MetroMap) {
  const plan = prepare(from, to)
  return {
    frame(progress: number, reducedMotion = false): MapTweenFrame {
      if (!plan || !Number.isFinite(progress)) return { fade: true }
      const t = reducedMotion ? (progress < 0.5 ? 0 : 1) : Math.max(0, Math.min(1, progress))
      const { a, b, pairs, allowed } = plan
      const base = t === 1 ? b : a
      const moving = t > 0 && t < 1
      const positions = new Map<string, Point>()
      const stations: MapStation[] = []
      for (const { id, at, lines } of base.stations.values()) {
        const point: Point = moving ? mix(at, b.stations.get(id)!.at, t) : [...at]
        if (!finite(point)) return { fade: true }
        positions.set(id, point)
        stations.push({ id, at: point, lines: [...lines] })
      }
      if (new Set(stations.map(s => s.at.join())).size !== stations.length) return { fade: true }

      const tracks: Track[] = []
      for (const edge of base.tracks.values()) {
        const start = positions.get(edge.start)!, end = positions.get(edge.end)!
        if (moving && collapsed(start, end)) return { fade: true }
        const pair = pairs[tracks.length]
        const path = moving ? pair.from : edge.points
        const points = [start]
        for (let i = 1; i < path.length - 1; i++) {
          points.push(moving ? mix(path[i], pair.to[i], t) : [...path[i]])
        }
        points.push(end)
        if (moving && points.some((p, i) => !finite(p) || (i > 0 && collapsed(points[i - 1], p)))) {
          return { fade: true }
        }
        tracks.push({ points, lines: [...edge.lines] })
      }
      if (moving) {
        for (const [key, n] of contacts(tracks.map(track => track.points))) {
          if (n > (allowed.get(key) ?? 0)) return { fade: true }
        }
      }
      return { fade: false, stations, tracks }
    },
  }
}
