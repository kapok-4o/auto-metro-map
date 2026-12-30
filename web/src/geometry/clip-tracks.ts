import type { Point, Track } from '../morph/model.ts'
import type { Box } from '../view.ts'

export interface ClippedTrack extends Track {
  track: number
  /** Distance in grid cells from the original track's first point. */
  start: number
}

// Intersect the segment's parameter interval [0, 1] with each axis in turn.
function clipSegment(a: Point, b: Point, min: Point, max: Point): [number, number] | undefined {
  let enter = 0, exit = 1
  for (let axis = 0; axis < 2; axis++) {
    const delta = b[axis] - a[axis]
    if (delta === 0) {
      if (a[axis] < min[axis] || a[axis] > max[axis]) return
      continue
    }
    const t0 = (min[axis] - a[axis]) / delta
    const t1 = (max[axis] - a[axis]) / delta
    enter = Math.max(enter, Math.min(t0, t1))
    exit = Math.min(exit, Math.max(t0, t1))
    if (enter >= exit) return
  }
  return [enter, exit]
}

/** Clip to a closed rectangle. Both the rectangle and margin are in grid cells. */
export function clipTracks(
  rect: Pick<Box, 'x' | 'y' | 'width' | 'height'>, margin: number, tracks: readonly Track[],
): ClippedTrack[] {
  if (!Number.isFinite(margin) || margin < 0) {
    throw new RangeError('Margin must be finite and non-negative')
  }
  const { x, y, width, height } = rect
  const min: Point = [x - margin, y - margin]
  const max: Point = [x + width + margin, y + height + margin]
  if (![x, y, width, height, ...min, ...max].every(Number.isFinite) || width <= 0 || height <= 0) {
    throw new RangeError('Invalid viewport rectangle')
  }

  function pointAt(a: Point, b: Point, t: number): Point {
    if (t === 0) return [...a]
    if (t === 1) return [...b]
    // Roundoff at an intersection can put the point just outside the edge.
    return [
      Math.max(min[0], Math.min(max[0], a[0] + t * (b[0] - a[0]))),
      Math.max(min[1], Math.min(max[1], a[1] + t * (b[1] - a[1]))),
    ]
  }

  const result: ClippedTrack[] = []
  for (const [track, { points, lines }] of tracks.entries()) {
    let distance = 0
    let run: Point[] | undefined
    for (let i = 1; i < points.length; i++) {
      const a = points[i - 1], b = points[i]
      const length = Math.hypot(b[0] - a[0], b[1] - a[1])
      if (length === 0) continue
      const offset = distance
      distance += length
      if (!Number.isFinite(distance)) throw new RangeError('Track length must be finite')

      const interval = clipSegment(a, b, min, max)
      if (!interval) {
        run = undefined
        continue
      }
      const [enter, exit] = interval
      if (!run) {
        run = [pointAt(a, b, enter)]
        result.push({ track, lines: [...lines], start: offset + enter * length, points: run })
      }
      run.push(pointAt(a, b, exit))
      // Only a shared original vertex can connect two visible segments.
      if (exit < 1) run = undefined
    }
  }
  return result
}
