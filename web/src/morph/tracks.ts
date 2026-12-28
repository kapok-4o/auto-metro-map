import type { Map as MetroMap, Network, Point } from './model.ts'
import { vertex, type Vertex } from './fit.ts'

function intersection(a: Point, b: Point, c: Point, d: Point): Point | undefined {
  const x = b[0] - a[0], y = b[1] - a[1]
  const u = d[0] - c[0], v = d[1] - c[1]
  const det = x * v - y * u
  if (!det) return
  const s = ((c[0] - a[0]) * v - (c[1] - a[1]) * u) / det
  const t = ((c[0] - a[0]) * y - (c[1] - a[1]) * x) / det
  if (s > 0 && s < 1 && t > 0 && t < 1) return [a[0] + s * x, a[1] + s * y]
}

interface Link {
  neighbor: Vertex
  lines: number[]
}

// Follow a service through consecutive crossings, stopping at the first
// stations. Only actual hops of that service can define its geographic line.
function locate(crossings: Map<Vertex, Link[]>, network: Network, map: MetroMap, byId: Map<string, Vertex>) {
  const services = new Map(network.lines.map(line => [line.id, line.paths]))
  for (const [crossing, links] of crossings) {
    const hops: [Point, Point][] = []
    const lines = new Set(links.flatMap(link => link.lines))
    for (const index of lines) {
      const paths = services.get(map.lines[index]?.id)
      if (!paths) continue
      const reachable = new Set([crossing])
      // Set iteration includes the new junctions and visits each at most once.
      for (const p of reachable) {
        for (const { lines, neighbor } of crossings.get(p) ?? []) {
          if (lines.includes(index)) reachable.add(neighbor)
        }
      }
      for (const path of paths) {
        for (let i = 1; i < path.length; i++) {
          const a = byId.get(path[i - 1]), b = byId.get(path[i])
          if (a && b && reachable.has(a) && reachable.has(b)) hops.push([a.from, b.from])
        }
      }
    }
    for (let i = 0; i < hops.length; i++) {
      for (let j = 0; j < i; j++) {
        const hit = intersection(...hops[i], ...hops[j])
        if (hit) crossing.from = hit
      }
    }
  }
}

// A track has no endpoint ids. Share its moving endpoints by map coordinate,
// including crossings where several tracks meet without a station.
export function endpoints(network: Network, map: MetroMap, nodes: Vertex[], byId: Map<string, Vertex>) {
  const stations = new Map<string, number[]>()
  map.stations.forEach((station, i) => {
    const key = station.at.join()
    const indices = stations.get(key)
    if (indices) indices.push(i)
    else stations.set(key, [i])
  })
  const junctions = new Map<string, Vertex>()
  const crossings = new Map<Vertex, Link[]>()
  function lookup(point: Point, lines: number[]) {
    const key = point.join()
    const candidates = stations.get(key)
    if (candidates) {
      const match = candidates.find(i => lines.every(line => map.stations[i].lines.includes(line)))
      return nodes[match ?? candidates[0]]
    }
    let p = junctions.get(key)
    if (!p) {
      p = vertex(point, point)
      junctions.set(key, p)
      crossings.set(p, [])
      nodes.push(p)
    }
    return p
  }

  const ends = map.tracks.map(({ points, lines }) => {
    if (!points.length) return
    const a = lookup(points[0], lines), b = lookup(points[points.length - 1], lines)
    crossings.get(a)?.push({ neighbor: b, lines })
    crossings.get(b)?.push({ neighbor: a, lines })
    return { a, b }
  })
  if (crossings.size) locate(crossings, network, map, byId)
  return ends
}

// A winding path can nearly close up as it unfolds. Fitting that tiny chord
// to the station spacing would amplify every bend. Try starting the turns
// from either end, keeping the schedule with the largest minimum chord.
// Each turn has weight w + k*w*(1-w), monotone for |k| <= 1.
function stagger(lengths: Float64Array, angles: Float64Array, chord: number) {
  const bias = new Float64Array(angles.length)
  let first = 0, last = 0
  for (let i = 2; i < angles.length; i++) {
    if (angles[i] !== angles[i - 1]) {
      if (!first) first = i
      last = i
    }
  }
  if (first >= last) return bias
  for (let i = first; i < angles.length; i++) {
    const k = 2 * (i - first) / (last - first) - 1
    bias[i] = bias[i - 1] + k * (angles[i] - angles[i - 1])
  }
  let best = 0, direction = 0
  for (const sign of [0, 1, -1, 0.5, -0.5]) {
    let shortest = chord
    for (let j = 1; j < 64 && shortest > best; j++) {
      const w = j / 64
      let x = 0, y = 0
      for (let i = 1; i < lengths.length; i++) {
        const a = w * angles[i] + sign * w * (1 - w) * bias[i]
        x += lengths[i] * Math.cos(a)
        y += lengths[i] * Math.sin(a)
      }
      shortest = Math.min(shortest, Math.hypot(x, y))
    }
    if (shortest > best) {
      best = shortest
      direction = sign
    }
    if (best === chord) break
  }
  for (let i = 1; i < bias.length; i++) bias[i] *= direction
  return bias
}

// Network supplies only stops, so a geographic hop is a straight segment.
// Sample it at the normalized arc lengths of *all* target vertices. This
// preserves every corner and even repeated points, without oversampling.
export function bends(points: Point[], output: Point[], a: Vertex, b: Vertex) {
  const lengths = new Float64Array(points.length)
  const angles = new Float64Array(points.length)
  let last: number | undefined, angle = 0, min = 0, max = 0
  for (let i = 1; i < points.length; i++) {
    const x = points[i][0] - points[i - 1][0], y = points[i][1] - points[i - 1][1]
    lengths[i] = Math.hypot(x, y)
    if (!lengths[i]) {
      angles[i] = angle
      continue
    }
    const heading = Math.atan2(y, x)
    const turn = heading - (last ?? heading)
    // Unwrap adjacent headings, so even a backwards-running segment grows
    // out of a turn instead of shrinking to zero and reversing direction.
    angle += Math.atan2(Math.sin(turn), Math.cos(turn))
    angles[i] = angle
    min = Math.min(min, angle)
    max = Math.max(max, angle)
    last = heading
  }

  const chord = Math.hypot(b.to[0] - a.to[0], b.to[1] - a.to[1])
  // Within a semicircle, pairwise heading differences only increase, so
  // the unfolded chord cannot be shorter than the target chord.
  const bias = chord && max - min > Math.PI ? stagger(lengths, angles, chord) : undefined
  const total = chord ? 0 : lengths.reduce((sum, l) => sum + l, 0)
  return (w: number) => {
    if (w === 1 || chord === 0) {
      let distance = 0
      for (let i = 1; i < points.length - 1; i++) {
        distance += lengths[i]
        const f = total ? distance / total : i / (points.length - 1)
        for (let k = 0; k < 2; k++) {
          output[i][k] = w === 1 ? points[i][k]
            : a.at[k] + f * (b.at[k] - a.at[k]) + w * (points[i][k] - a.to[k])
        }
      }
      return
    }

    // Integrate the partial turns, using the output as scratch space. With
    // zero turns each prefix is just its arc length. A single similarity
    // then places both ends exactly and keeps all length ratios intact.
    let x = 0, y = 0
    for (let i = 1; i < points.length; i++) {
      const theta = w * angles[i] + (bias ? w * (1 - w) * bias[i] : 0)
      x += lengths[i] * Math.cos(theta)
      y += lengths[i] * Math.sin(theta)
      if (i < points.length - 1) {
        output[i][0] = x
        output[i][1] = y
      }
    }
    const u = b.at[0] - a.at[0], v = b.at[1] - a.at[1]
    const norm = x * x + y * y
    const c = norm ? (x * u + y * v) / norm : 0
    const s = norm ? (x * v - y * u) / norm : 0
    for (let i = 1; i < points.length - 1; i++) {
      const q = output[i], dx = q[0], dy = q[1]
      q[0] = a.at[0] + c * dx - s * dy
      q[1] = a.at[1] + s * dx + c * dy
    }
  }
}

// A one-hop spur can swing across a branch that passes its tip as the city
// opens up. Sample once at preparation time. Pull only the free end towards
// its junction, so neither through service nor the junction changes course.
export function spurMotion(tracks: MetroMap['tracks'], place: (t: number) => void) {
  const degree = new Map<Point, number>()
  for (const { points } of tracks) {
    if (points.length < 2) continue
    for (const p of [points[0], points[points.length - 1]]) degree.set(p, (degree.get(p) ?? 0) + 1)
  }
  const spurs = []
  for (const { points } of tracks) {
    if (points.length !== 2) continue
    for (let i = 0; i < 2; i++) {
      const hub = points[i], tip = points[1 - i]
      if (degree.get(tip) === 1 && (degree.get(hub) ?? 0) > 2) spurs.push({ hub, tip, pull: 0 })
    }
  }
  if (spurs.length) {
    for (let step = 1; step < 16; step++) {
      const t = step / 16
      place(t)
      for (const spur of spurs) {
        const { hub, tip } = spur
        const length = Math.hypot(hub[0] - tip[0], hub[1] - tip[1])
        if (!length) continue
        for (const { points } of tracks) {
          for (let j = 1; j < points.length; j++) {
            if (points[j - 1] === hub || points[j] === hub) continue
            const hit = intersection(hub, tip, points[j - 1], points[j])
            if (!hit) continue
            const depth = Math.hypot(hit[0] - tip[0], hit[1] - tip[1]) / length
            // Only correct obstructions within a cell of the tip. Pulling
            // back a whole suburban branch would introduce a large jump.
            if (depth * length > 1) continue
            spur.pull = Math.max(spur.pull, Math.min(0.65, 1 / length, (depth + 0.1) / (4 * t * (1 - t))))
          }
        }
      }
    }
  }
  const moving = spurs.filter(s => s.pull > 0)
  return (t: number) => {
    if (t === 0 || t === 1) return
    for (const { hub, tip, pull } of moving) {
      const weight = 4 * t * (1 - t) * pull
      tip[0] += weight * (hub[0] - tip[0])
      tip[1] += weight * (hub[1] - tip[1])
    }
  }
}
