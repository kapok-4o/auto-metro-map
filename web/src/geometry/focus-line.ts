import type { Map as MetroMap, Point } from '../morph/model.ts'
import { fit, fromGrid, pan, projection, zoomAt, type Box, type View } from '../view.ts'

export type Padding = { left: number; right: number; top: number; bottom: number }

export type FocusResult =
  | { kind: 'ok'; view: View; clipped: boolean }
  | { kind: 'unknown-line'; line: number }
  | { kind: 'empty-selection' | 'no-space' | 'no-geometry' }

/**
 * Centre the selected lines (indices into map.lines) within the padded viewport.
 * Padding is in pixels. If minimum zoom still clips the selection, keep it centred.
 */
export function focusLines(
  map: MetroMap, lines: Iterable<number>, box: Box, width: number, height: number, padding: Padding,
): FocusResult {
  const selected = new Set(lines)
  if (!selected.size) return { kind: 'empty-selection' }
  for (const line of selected) {
    if (!Number.isInteger(line) || !map.lines[line]) return { kind: 'unknown-line', line }
  }

  const { left, right, top, bottom } = padding
  const availableWidth = width - left - right
  const availableHeight = height - top - bottom
  if (!(availableWidth > 0 && availableHeight > 0)) return { kind: 'no-space' }

  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity
  function include([x, y]: Point) {
    minX = Math.min(minX, x)
    maxX = Math.max(maxX, x)
    minY = Math.min(minY, y)
    maxY = Math.max(maxY, y)
  }
  const matches = (line: number) => selected.has(line)
  for (const track of map.tracks) {
    if (!track.lines.some(matches)) continue
    for (const point of track.points) include(point)
  }
  for (const station of map.stations) {
    if (station.lines.some(matches)) include(station.at)
  }
  if (minX === Infinity) return { kind: 'no-geometry' }

  // A zero span leaves that axis unconstrained. For a single point zoomAt
  // clamps Infinity to the same maximum as an interactive zoom.
  const scale = projection(box, width, height, fit).scale
  const limit = Math.min(availableWidth / (maxX - minX), availableHeight / (maxY - minY)) / scale
  const zoomed = zoomAt(fit, fit, limit)
  const centre = fromGrid([(minX + maxX) / 2, (minY + maxY) / 2], projection(box, width, height, zoomed))
  const view = pan(zoomed, (left - right) / 2 - centre.x, (top - bottom) / 2 - centre.y)
  // The divisions above can round an exact fit just below minimum zoom.
  return { kind: 'ok', view, clipped: view.zoom - limit > Number.EPSILON }
}
