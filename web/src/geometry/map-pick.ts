import type { Map as MetroMap, MapStation, Point as GridPoint } from '../morph/model.ts'
import { fromGrid, toGrid, type Point, type projection } from '../view.ts'

export type MapPick = {
  at: GridPoint
  distancePx: number
  /** Indices into map.lines, in the order used by the station or track. */
  lines: number[]
} & ({ kind: 'station'; station: string } | { kind: 'track'; track: number })

function closestPoint([x, y]: GridPoint, a: GridPoint, b: GridPoint): GridPoint {
  const dx = b[0] - a[0], dy = b[1] - a[1]
  const lengthSquared = dx * dx + dy * dy
  if (lengthSquared === 0) return a
  const t = ((x - a[0]) * dx + (y - a[1]) * dy) / lengthSquared
  if (t <= 0) return a
  if (t >= 1) return b
  return [a[0] + t * dx, a[1] + t * dy]
}

/** Pick a station first, then a track, using pixels relative to the viewport centre. */
export function pickMap(
  map: MetroMap, transform: ReturnType<typeof projection>, point: Point, tolerancePx: number,
): MapPick | undefined {
  if (!Number.isFinite(tolerancePx) || tolerancePx < 0) {
    throw new RangeError('Pixel tolerance must be finite and non-negative')
  }

  function distance(at: GridPoint) {
    const { x, y } = fromGrid(at, transform)
    return Math.hypot(point.x - x, point.y - y)
  }

  let nearest = tolerancePx
  let station: MapStation | undefined
  for (const candidate of map.stations) {
    const d = distance(candidate.at)
    if (d < nearest || (d === nearest && (!station || candidate.id < station.id))) {
      station = candidate
      nearest = d
    }
  }
  if (station) {
    return { kind: 'station', station: station.id, lines: [...station.lines], at: [...station.at], distancePx: nearest }
  }

  // The projection scales both axes equally, so the perpendicular foot is the
  // same in grid space. Compare distances in pixels to include the boundary.
  const click = toGrid(point, transform)
  let hit: MapPick | undefined
  for (const [track, { points, lines }] of map.tracks.entries()) {
    for (let i = 1; i < points.length; i++) {
      const at = closestPoint(click, points[i - 1], points[i])
      const d = distance(at)
      // Iteration order keeps the lower track index on ties.
      if (d < nearest || (d === nearest && !hit)) {
        hit = { kind: 'track', track, lines: [...lines], at: [...at], distancePx: d }
        nearest = d
      }
    }
  }
  return hit
}
