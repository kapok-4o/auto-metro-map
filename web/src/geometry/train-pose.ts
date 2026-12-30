import type { Map as MetroMap, Point } from '../morph/model.ts'

export interface TrainLeg {
  track: number
  reverse: boolean
}

export interface TrainPose {
  at: Point
  tangent: Point
  track: number
}

interface Segment extends TrainPose {
  start: number
}

/**
 * Prepare a trip using map line and track indices in travel order.
 * Reverse legs run from the last point to the first. Each query returns
 * a fresh grid position and unit tangent at a fraction of the total length.
 */
export function createTrainPose(map: MetroMap, line: number, legs: readonly TrainLeg[]) {
  if (!Number.isInteger(line) || !map.lines[line]) throw new RangeError(`Unknown line ${line}`)

  const segments: Segment[] = []
  let total = 0
  let last: Point | undefined
  for (const { track, reverse } of legs) {
    const path = map.tracks[track]
    if (!Number.isInteger(track) || !path) throw new RangeError(`Unknown track ${track}`)
    if (typeof reverse !== 'boolean') throw new TypeError(`Invalid direction for track ${track}`)
    if (!path.lines.includes(line)) throw new RangeError(`Track ${track} does not carry line ${line}`)

    const { points } = path
    const first = reverse ? points.length - 1 : 0
    const step = reverse ? -1 : 1
    let a = points[first]
    if (!a) throw new RangeError(`Track ${track} has no points`)
    if (last && (a[0] !== last[0] || a[1] !== last[1])) {
      throw new RangeError(`Disconnected track ${track}`)
    }
    for (let i = first + step; i >= 0 && i < points.length; i += step) {
      const b = points[i]
      const dx = b[0] - a[0], dy = b[1] - a[1]
      const length = Math.hypot(dx, dy)
      if (length === 0) continue
      segments.push({ track, start: total, at: [...a], tangent: [dx / length, dy / length] })
      total += length
      a = b
    }
    last = a
  }
  if (!last || total === 0) throw new RangeError('Train route has zero length')
  if (!Number.isFinite(total)) throw new RangeError('Train route length must be finite')
  const end: Point = [...last]

  // Multiplying progress by total can round an exact bend onto the preceding edge.
  for (const segment of segments) segment.start /= total
  return (progress: number): TrainPose => {
    if (!Number.isFinite(progress)) throw new RangeError('Train progress must be finite')
    const p = Math.max(0, Math.min(1, progress))

    // The last start at or before p selects the outgoing edge, even at a reversal.
    let low = 0, high = segments.length
    while (low + 1 < high) {
      const mid = Math.floor((low + high) / 2)
      if (segments[mid].start <= p) low = mid
      else high = mid
    }
    const { start, at, tangent, track } = segments[low]
    const distance = (p - start) * total
    return {
      at: p === 1 ? [...end] : [at[0] + distance * tangent[0], at[1] + distance * tangent[1]],
      tangent: [...tangent],
      track,
    }
  }
}
