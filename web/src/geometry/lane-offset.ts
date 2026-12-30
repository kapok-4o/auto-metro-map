import type { Point, Track } from '../morph/model.ts'

/**
 * Offset a track in grid cells for a map line index. Lines run left to right
 * along the track. The miter limit (at least 1) is a multiple of the absolute
 * lane offset. Longer joins use the two bevel endpoints instead.
 */
export function laneOffset(track: Track, line: number, spacing: number, miterLimit = 4): Point[] {
  const { points, lines } = track
  const index = lines.indexOf(line)
  if (index < 0) throw new RangeError(`Track does not carry line ${line}`)
  if (!Number.isFinite(spacing) || spacing < 0) throw new RangeError('Spacing must be finite and non-negative')
  if (!Number.isFinite(miterLimit) || miterLimit < 1) throw new RangeError('Miter limit must be finite and at least one')

  const offset = (index - (lines.length - 1) / 2) * spacing
  const lane: Point[] = []
  function append([x, y]: Point, [nx, ny]: Point) {
    const u = x + offset * nx, v = y + offset * ny
    if (!Number.isFinite(u) || !Number.isFinite(v)) throw new RangeError('Lane coordinates must be finite')
    const last = lane.at(-1)
    if (!last || last[0] !== u || last[1] !== v) lane.push([u, v])
  }

  let previous: Point | undefined
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1], b = points[i]
    const dx = b[0] - a[0], dy = b[1] - a[1]
    const scale = Math.max(Math.abs(dx), Math.abs(dy))
    if (!Number.isFinite(scale)) throw new RangeError('Track segments must be finite')
    if (scale === 0) continue

    // In y-down coordinates (-dy, dx) points right. Scale first so even
    // subnormal segments and proportional reversals normalize consistently.
    const x = -dy / scale, y = dx / scale
    const length = Math.hypot(x, y)
    const normal: Point = [x / length, y / length]
    if (!previous || (previous[0] === normal[0] && previous[1] === normal[1])) {
      append(a, normal)
    } else {
      // The mean normal projects onto either unit normal by its squared
      // length. Dividing by that projection reaches both offset lines.
      const mx = (previous[0] + normal[0]) / 2, my = (previous[1] + normal[1]) / 2
      if (mx === 0 && my === 0) throw new RangeError('Track reverses direction')
      const squared = mx * mx + my * my
      if (offset === 0) {
        append(a, normal)
      } else if (1 / Math.sqrt(squared) > miterLimit) {
        append(a, previous)
        append(a, normal)
      } else {
        append(a, [mx / squared, my / squared])
      }
    }
    previous = normal
  }
  if (previous) append(points[points.length - 1], previous)
  if (lane.length < 2) throw new RangeError('Lane has zero length')
  return lane
}
