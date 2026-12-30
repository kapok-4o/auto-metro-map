import type { Map as MetroMap } from '../morph/model.ts'
import { fromGrid, type projection } from '../view.ts'

export type ArrowDirection = 'up' | 'down' | 'left' | 'right'

export interface ArrowOptions {
  /** Require at least one line that stops at both stations. */
  sameLine?: boolean
  /** Require this index into map.lines to serve both stations. */
  line?: number
  /** Inclusive screen bounds in pixels relative to the viewport centre. */
  viewport?: { x: number; y: number; width: number; height: number }
}

export interface ArrowCandidate {
  station: string
  scorePx: number
}

/** Rank stations strictly ahead by forward distance plus twice the sideways distance. */
export function arrowCandidates(
  map: MetroMap, current: string, transform: ReturnType<typeof projection>, direction: ArrowDirection,
  { sameLine, line, viewport }: ArrowOptions = {},
): ArrowCandidate[] {
  const start = map.stations.find(station => station.id === current)
  if (!start) throw new RangeError(`Unknown station ${current}`)
  const horizontal = direction === 'left' || direction === 'right'
  if (!horizontal && direction !== 'up' && direction !== 'down') throw new RangeError('Invalid direction')
  if (line !== undefined) {
    if (!Number.isInteger(line) || !map.lines[line]) throw new RangeError(`Unknown line ${line}`)
    if (!start.lines.includes(line)) return []
  }
  if (transform.scale === 0) return []

  const sign = direction === 'left' || direction === 'up' ? -1 : 1
  const candidates: ArrowCandidate[] = []
  for (const { id, at, lines } of map.stations) {
    if (id === current) continue
    const dx = at[0] - start.at[0], dy = at[1] - start.at[1]
    const forward = sign * (horizontal ? dx : dy)
    if (forward <= 0) continue
    if (line !== undefined && !lines.includes(line)) continue
    if (sameLine && !lines.some(index => start.lines.includes(index))) continue
    if (viewport) {
      const { x, y } = fromGrid(at, transform)
      if (x < viewport.x || x > viewport.x + viewport.width ||
          y < viewport.y || y > viewport.y + viewport.height) continue
    }

    // Both axes share a scale. Scale the sum once so fractional pan and zoom preserve ties.
    const sideways = Math.abs(horizontal ? dy : dx)
    candidates.push({ station: id, scorePx: (forward + 2 * sideways) * transform.scale })
  }
  return candidates.sort((a, b) => a.scorePx - b.scorePx ||
    (a.station < b.station ? -1 : a.station > b.station ? 1 : 0))
}

export function nextStation(
  map: MetroMap, current: string, transform: ReturnType<typeof projection>, direction: ArrowDirection,
  options?: ArrowOptions,
): string | undefined {
  return arrowCandidates(map, current, transform, direction, options)[0]?.station
}
