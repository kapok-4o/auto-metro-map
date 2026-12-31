import type { Engine, NewLine, Options, Stop } from './engine.ts'
import type { Map as Drawing, Point } from './morph/index.ts'
import type { Problem } from './network.ts'

export type Anchor = { station: string; offset: Point }
export type Placement = { level: number; intervals: number[] }

const positions = (map: Drawing) => new Map(map.stations.map(s => [s.id, s.at]))
const diff = (a: Point, b: Point): Point => [a[0] - b[0], a[1] - b[1]]
const length = ([x, y]: Point) => Math.hypot(x, y)
const dist = (a: Point, b: Point) => length(diff(a, b))

export function rememberLine(base: Drawing, preview: Drawing, line: NewLine, level: number): NewLine {
  const placed = positions(preview)
  const stops = line.stops.map(stop => {
    const at = placed.get(stop.id)
    if (!stop.at || !at) return stop
    const nearest = base.stations.map(s => ({ station: s.id, offset: diff(at, s.at) }))
    nearest.sort((a, b) => length(a.offset) - length(b.offset) || (a.station < b.station ? -1 : 1))
    const [first] = nearest
    if (!first) return stop
    const local = Math.max(5, 2 * length(first.offset) + 1)
    const anchors = [first, ...nearest.slice(1).filter(ref =>
      dist(ref.offset, first.offset) >= 0.75 && length(ref.offset) <= local).slice(0, 2)]
    return { ...stop, at, anchors }
  })
  const intervals = stops.slice(1).map((stop, i) => dist(placed.get(stops[i].id)!, placed.get(stop.id)!))
  return { ...line, stops, placement: { level, intervals } }
}

function projectStop(stop: Stop, nodes: Map<string, Point>): Point | undefined {
  const [first, second] = stop.anchors ?? []
  const centre = first && nodes.get(first.station)
  if (!centre || !stop.at) return
  let [x, y] = first.offset
  if (second) {
    const there = nodes.get(second.station)
    if (!there) return
    const [a, b] = diff(first.offset, second.offset)
    const [c, d] = diff(there, centre)
    const norm = Math.hypot(a, b) * Math.hypot(c, d)
    if (!(norm > 0.1)) return
    const cos = (a * c + b * d) / norm, sin = (a * d - b * c) / norm
    const rotated: Point = [cos * x - sin * y, sin * x + cos * y]
    x = rotated[0]
    y = rotated[1]
  }
  const at: Point = [centre[0] + x, centre[1] + y]
  for (const anchor of stop.anchors ?? []) {
    const station = nodes.get(anchor.station)
    const expected = length(anchor.offset)
    if (!station || Math.abs(dist(at, station) - expected) > Math.max(1.25, expected * 0.5)) return
  }
  return dist(at, stop.at) < 1e-8 ? stop.at : at
}

function bounds(map: Drawing, extra: Point[] = []) {
  const min: Point = [Infinity, Infinity], max: Point = [-Infinity, -Infinity]
  function include([x, y]: Point) {
    min[0] = Math.min(min[0], x)
    min[1] = Math.min(min[1], y)
    max[0] = Math.max(max[0], x)
    max[1] = Math.max(max[1], y)
  }
  for (const s of map.stations) include(s.at)
  for (const t of map.tracks) for (const p of t.points) include(p)
  extra.forEach(include)
  return { min, max }
}

export function replayLine(engine: Engine, map: Drawing, line: NewLine, options: Options) {
  if (map.station_groups?.length) throw { code: 'split', field: '' } satisfies Problem
  if (!line.placement) return engine.addLine(map, line, options)
  const failure = (): never => { throw { code: 'replay', field: line.short } satisfies Problem }
  const nodes = positions(map)
  const points: Point[] = []
  const stops = line.stops.map(stop => {
    if (!stop.at) return stop
    const at = projectStop(stop, nodes) ?? failure()
    if (!at.every(Number.isFinite)) failure()
    points.push(at)
    return { ...stop, at }
  })
  let next
  try {
    next = engine.addLine(map, { ...line, stops }, options)
  } catch {
    return failure()
  }
  // A new paper shape can need more bends to reach the same blank point.
  // Allow the first routing relaxation only if every draft remains exact.
  const extraBends = next.level > line.placement.level
  if (extraBends && (next.level !== 1 || !points.length)) failure()
  const tolerance = extraBends ? 1e-7 : 0.5
  const placed = positions(next)
  for (const [i, stop] of stops.entries()) {
    const at = placed.get(stop.id)
    if (!at || (stop.at && dist(at, stop.at) > tolerance)) failure()
    if (i > 0 && (stop.at || stops[i - 1].at)) {
      const a = placed.get(stops[i - 1].id)
      const was = line.placement.intervals[i - 1]
      const now = a && at ? dist(a, at) : Infinity
      if (Math.abs(now - was) > Math.max(0.75, was * 0.6)) failure()
    }
  }
  const expected = bounds(map, points), actual = bounds(next)
  const margin = Math.max(2, dist(expected.max, expected.min) * 0.04)
  if (actual.min.some((x, k) => !Number.isFinite(x) || x < expected.min[k] - margin) ||
      actual.max.some((x, k) => !Number.isFinite(x) || x > expected.max[k] + margin)) failure()
  return next
}
