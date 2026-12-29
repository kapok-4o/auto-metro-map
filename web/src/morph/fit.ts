import type { Map as MetroMap, Network, Point } from './model.ts'

export interface Vertex {
  from: Point
  to: Point
  at: Point
  delay: number
  dx: number
  dy: number
}

export function vertex(from: Point, to: Point): Vertex {
  return { from, to, at: [0, 0], delay: 0, dx: 0, dy: 0 }
}

// Match the projection in graph.rs, including unused stations in the mean latitude.
// Only corresponding stations take part in the fit. Intersections must not bias it.
export function fit(network: Network, map: MetroMap) {
  const source = new Map(network.stations.map(s => [s.id, s]))
  let lat = 0, count = 0
  for (const s of network.stations) {
    if (Number.isFinite(s.lat)) lat += (s.lat - lat) / ++count
  }
  const east = 111320 * Math.cos(lat * Math.PI / 180)
  const south = -110574
  // Subtract in degrees first. Computing two very large metre coordinates
  // and then taking their difference loses precision on nearby stops.
  const origin = network.stations.find(s => Number.isFinite(s.lon) && Number.isFinite(s.lat))
  function metres(lon: number, lat: number): Point {
    const dx = lon - (origin?.lon ?? 0)
    const wrapped = dx > 180 ? dx - 360 : dx < -180 ? dx + 360 : dx
    return [wrapped * east, (lat - (origin?.lat ?? 0)) * south]
  }
  const positions = map.stations.map(s => {
    const p = source.get(s.id)
    if (!origin || !p || !Number.isFinite(p.lon) || !Number.isFinite(p.lat)) return
    return vertex(metres(p.lon, p.lat), s.at)
  })

  let x = 0, y = 0, u = 0, v = 0, n = 0
  for (const p of positions) {
    if (!p) continue
    n++
    x += (p.from[0] - x) / n
    y += (p.from[1] - y) / n
    u += (p.to[0] - u) / n
    v += (p.to[1] - v) / n
  }

  // With the two centroids aligned, d(sum squared error)/d(scale) is
  // 2 * (scale * variance - dot). Rotation is fixed at zero here.
  let variance = 0, dot = 0, target = 0
  for (const p of positions) {
    if (!p) continue
    const a = p.from[0] - x, b = p.from[1] - y
    const c = p.to[0] - u, d = p.to[1] - v
    variance += a * a + b * b
    target += c * c + d * d
    dot += a * c + b * d
  }
  // For a quarter turn or more, there is no meaningful positive optimum.
  // Match rms radii in that case to avoid collapsing all the stations.
  const scale = variance === 0 ? 0 : dot > 1e-12 * Math.sqrt(target * variance)
    ? dot / variance : Math.sqrt(target / variance)
  const screen = ([a, b]: Point): Point => [u + scale * (a - x), v + scale * (b - y)]
  const nodes = positions.map((p, i) => {
    if (!p) return vertex(map.stations[i].at, map.stations[i].at)
    p.from = screen(p.from)
    return p
  })
  const project = ([lon, lat]: Point) => screen(metres(lon, lat))
  return { nodes, project }
}

export function ease(t: number): number {
  return t <= 0 ? 0 : t >= 1 ? 1 : t * t * (3 - 2 * t)
}

// Factor out a common rotation and dilation. Only interpolate the remaining
// displacement in the rotating frame, so a turning ring keeps its radius.
function pose(nodes: Vertex[]) {
  let x = 0, y = 0, u = 0, v = 0
  for (const p of nodes) {
    x += p.from[0] / nodes.length
    y += p.from[1] / nodes.length
    u += p.to[0] / nodes.length
    v += p.to[1] / nodes.length
  }
  let dot = 0, cross = 0, start = 0, end = 0, radius = 0
  for (const p of nodes) {
    const a = p.from[0] - x, b = p.from[1] - y
    const c = p.to[0] - u, d = p.to[1] - v
    dot += a * c + b * d
    cross += a * d - b * c
    start += a * a + b * b
    end += c * c + d * d
    radius = Math.max(radius, Math.hypot(c, d))
  }
  const angle = Math.atan2(cross, dot)
  const scale = start > 0 ? Math.sqrt(end / start) : 1
  return { x, y, u, v, angle, scale, radius }
}

// A small ring can turn while a long branch dominates the city-wide fit.
// Rings sharing stops must use the same transform at their interchange.
function rings(network: Network, byId: Map<string, Vertex>) {
  const groups: Set<Vertex>[] = []
  for (const line of network.lines) {
    for (const path of line.paths) {
      if (path.length < 4 || path[0] !== path[path.length - 1]) continue
      const group = new Set<Vertex>()
      for (const id of path) {
        const p = byId.get(id)
        if (p) group.add(p)
      }
      if (group.size < 3) continue
      for (let i = groups.length - 1; i >= 0; i--) {
        if (!Array.from(group).some(p => groups[i].has(p))) continue
        for (const p of groups[i]) group.add(p)
        groups.splice(i, 1)
      }
      groups.push(group)
    }
  }
  return groups
}

// Keep a constant speed between short acceleration and braking intervals.
// Long outer branches otherwise travel too far at the peak of a cubic ease.
function travel(t: number): number {
  if (t <= 0 || t >= 1) return t <= 0 ? 0 : 1
  if (t > 0.5) return 1 - travel(1 - t)
  const ramp = 0.2
  return (t < ramp ? t * t / (2 * ramp) : t - ramp / 2) / (1 - ramp)
}

export function motion(network: Network, byId: Map<string, Vertex>, nodes: Vertex[]) {
  const city = pose(nodes)
  const cos = Math.cos(city.angle), sin = Math.sin(city.angle)
  function group(members: Vertex[], fit: ReturnType<typeof pose>) {
    const { x, y, u, v, angle, scale } = fit
    const c = Math.cos(angle), d = Math.sin(angle)
    for (const p of members) {
      const a = p.to[0] - u, b = p.to[1] - v
      p.dx = c * a + d * b - scale * (p.from[0] - x)
      p.dy = c * b - d * a - scale * (p.from[1] - y)
      // Even a direct express link from centre to rim differs by at most 5%.
      const distance = Math.hypot(p.to[0] - city.u, p.to[1] - city.v)
      p.delay = city.radius > 0 ? 0.05 * distance / city.radius : 0
    }
    // Each ring centre follows the city rotation, even if the ring itself
    // turns through a different angle.
    const endX = cos * (u - city.u) + sin * (v - city.v)
    const endY = cos * (v - city.v) - sin * (u - city.u)
    return (t: number, w: number, rc: number, rs: number) => {
      const ox = (1 - w) * (x - city.x) + w * endX
      const oy = (1 - w) * (y - city.y) + w * endY
      const cx = city.x + w * (city.u - city.x) + rc * ox - rs * oy
      const cy = city.y + w * (city.v - city.y) + rs * ox + rc * oy
      const s = 1 + (scale - 1) * w
      const ca = Math.cos(angle * w), sa = Math.sin(angle * w)
      for (let i = 0; i < members.length; i++) {
        const p = members[i]
        const local = travel((t - p.delay) / 0.95)
        const a = s * (p.from[0] - x) + local * p.dx
        const b = s * (p.from[1] - y) + local * p.dy
        p.at[0] = cx + ca * a - sa * b
        p.at[1] = cy + sa * a + ca * b
      }
    }
  }
  const circles = rings(network, byId)
  const moves = circles.map(circle => {
    const members = Array.from(circle)
    return group(members, pose(members))
  })
  const rest = nodes.filter(p => !circles.some(circle => circle.has(p)))
  if (rest.length) moves.push(group(rest, city))
  return (t: number) => {
    if (t === 0 || t === 1) {
      for (let i = 0; i < nodes.length; i++) {
        const p = nodes[i], q = t === 0 ? p.from : p.to
        p.at[0] = q[0]
        p.at[1] = q[1]
      }
      return
    }
    // Finish rotating and scaling with the local displacements.
    // Settling the transform early can sweep nearby tracks across one another.
    const w = travel(t)
    const c = Math.cos(city.angle * w), d = Math.sin(city.angle * w)
    for (let i = 0; i < moves.length; i++) moves[i](t, w, c, d)
  }
}
