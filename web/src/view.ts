export type Point = { x: number; y: number }
export type View = Point & { zoom: number }
export const fit: View = { x: 0, y: 0, zoom: 1 }

export function pan(view: View, dx: number, dy: number): View {
  return { ...view, x: view.x + dx, y: view.y + dy }
}

// Coordinates are relative to the viewport centre. Keep the same point under
// the pointer even when a wheel or pinch reaches the zoom limit.
export function zoomAt(view: View, origin: Point, factor: number): View {
  const zoom = Math.min(16, Math.max(0.25, view.zoom * factor))
  const ratio = zoom / view.zoom
  return {
    zoom,
    x: origin.x + (view.x - origin.x) * ratio,
    y: origin.y + (view.y - origin.y) * ratio,
  }
}

export function gesture(view: View, before: Point[], after: Point[]): View {
  if (!before.length || before.length !== after.length) return view
  if (before.length === 1) return pan(view, after[0].x - before[0].x, after[0].y - before[0].y)
  const mid = ([a, b]: Point[]) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 })
  const span = ([a, b]: Point[]) => Math.hypot(a.x - b.x, a.y - b.y)
  const a = mid(before)
  const b = mid(after)
  const factor = span(before) > 0 && span(after) > 0 ? span(after) / span(before) : 1
  return pan(zoomAt(view, a, factor), b.x - a.x, b.y - a.y)
}

export const pixelsPerCell = 40
export type Box = { x: number; y: number; width: number; height: number; origin?: [number, number]; cell?: number }

export function bounds(svg: string): Box {
  const values = /viewBox="([^"]+)"/.exec(svg)?.[1].split(' ').map(Number)
  if (!values || values.length !== 4 || !values.every(Number.isFinite) || values[2] <= 0 || values[3] <= 0) {
    throw new Error('Invalid view box')
  }
  const [x, y, width, height] = values
  const root = svg.slice(0, svg.indexOf('>'))
  const origin = /data-origin="([^"]+)"/.exec(root)?.[1].split(' ').map(Number)
  const cell = Number(/data-cell="([^"]+)"/.exec(root)?.[1])
  return { x, y, width, height,
    ...(origin?.length === 2 && origin.every(Number.isFinite) && { origin: [origin[0], origin[1]] }),
    ...(cell > 0 && Number.isFinite(cell) && { cell }),
  }
}

// Express a fixed viewBox or a camera endpoint in the current paint frame.
export function reframe(box: Box, frame: Box): Box {
  const [x, y] = box.origin ?? [0, 0]
  const [u, v] = frame.origin ?? [0, 0]
  const cell = frame.cell ?? pixelsPerCell
  const factor = cell / (box.cell ?? pixelsPerCell)
  return { ...frame, x: box.x * factor + (x - u) * cell, y: box.y * factor + (y - v) * cell,
    width: box.width * factor, height: box.height * factor }
}

// The SVG uses xMidYMid meet. Include the margins on the short axis,
// the possibly negative viewBox origin, and the user's pan and zoom.
export function projection(box: Box, width: number, height: number, view: View) {
  const scale = Math.min(width / box.width, height / box.height) * view.zoom
  const x = view.x - (box.x + box.width / 2) * scale
  const y = view.y - (box.y + box.height / 2) * scale
  return { x, y, scale: scale * (box.cell ?? pixelsPerCell), origin: box.origin ?? [0, 0] }
}

export function toGrid(p: Point, transform: ReturnType<typeof projection>): [number, number] {
  const [x, y] = transform.origin
  return [x + (p.x - transform.x) / transform.scale, y + (p.y - transform.y) / transform.scale]
}

export function fromGrid(at: [number, number], transform: ReturnType<typeof projection>): Point {
  return { x: transform.x + (at[0] - transform.origin[0]) * transform.scale,
    y: transform.y + (at[1] - transform.origin[1]) * transform.scale }
}
