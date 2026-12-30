import type { Map as MetroMap, Point } from '../morph/model.ts'

export interface DirectedTrack {
  track: number
  reverse: boolean
}

export interface LineTrace {
  tracks: DirectedTrack[]
  points: Point[]
  /** Station indices at the graph vertices, or undefined when there is no unique station. */
  stations: (number | undefined)[]
}

interface Node {
  key: string
  at: Point
  edges: number[]
}

interface Edge {
  track: number
  points: Point[]
  a: Node
  b: Node
}

function pointKey([x, y]: Point) {
  return `${x},${y}`
}

function compareNumber(a: number, b: number) {
  return a < b ? -1 : a > b ? 1 : 0
}

function comparePoint(a: Point, b: Point) {
  return compareNumber(a[0], b[0]) || compareNumber(a[1], b[1])
}

function comparePoints(a: readonly Point[], b: readonly Point[]) {
  const length = Math.min(a.length, b.length)
  for (let i = 0; i < length; i++) {
    const comparison = comparePoint(a[i], b[i])
    if (comparison) return comparison
  }
  return compareNumber(a.length, b.length)
}

function compareEdgeFrom(a: Edge, b: Edge, node: Node) {
  return comparePoints(orientedPoints(a, node), orientedPoints(b, node))
}

function isReverse(edge: Edge, from: Node) {
  if (edge.a !== edge.b) return edge.b === from
  return comparePoints(edge.points, edge.points.slice().reverse()) > 0
}

function orientedPoints(edge: Edge, from: Node) {
  const reverse = isReverse(edge, from)
  const points = reverse ? edge.points.slice().reverse() : edge.points
  return points
}

function otherEnd(edge: Edge, node: Node) {
  return edge.a === node ? edge.b : edge.a
}

function direction(edge: Edge, from: Node): DirectedTrack {
  return { track: edge.track, reverse: isReverse(edge, from) }
}

function uniqueEdges(node: Node, edges: readonly Edge[]) {
  return [...new Set(node.edges)].sort((a, b) => compareEdgeFrom(edges[a], edges[b], node))
}

function stationNumbers(map: MetroMap) {
  const byPoint = new Map<string, number[]>()
  for (const [index, station] of map.stations.entries()) {
    const key = pointKey(station.at)
    const indices = byPoint.get(key)
    if (indices) indices.push(index)
    else byPoint.set(key, [index])
  }
  return (node: Node) => {
    const indices = byPoint.get(node.key)
    return indices?.length === 1 ? indices[0] : undefined
  }
}

function makeTrace(
  edgesByTrack: ReadonlyMap<number, Edge>, nodes: readonly Node[], legs: readonly DirectedTrack[],
  stationAt: (node: Node) => number | undefined,
): LineTrace {
  const points: Point[] = []
  for (const [i, leg] of legs.entries()) {
    const edge = edgesByTrack.get(leg.track)!
    const path = leg.reverse ? edge.points.slice().reverse() : edge.points
    for (const [j, point] of path.entries()) {
      if (i && j === 0) continue
      points.push([...point])
    }
  }
  return {
    tracks: legs.map(({ track, reverse }) => ({ track, reverse })),
    points,
    stations: nodes.map(stationAt),
  }
}

function traceFrom(
  start: Node, firstEdge: number, edges: readonly Edge[], degree: ReadonlyMap<Node, number>,
  used: Set<number>, closed: boolean,
) {
  const nodes = [start]
  const legs: DirectedTrack[] = []
  let node = start
  let edgeIndex = firstEdge

  while (true) {
    if (used.has(edgeIndex)) throw new Error('Track graph traversal reused an edge')
    used.add(edgeIndex)
    const edge = edges[edgeIndex]
    legs.push(direction(edge, node))
    node = otherEnd(edge, node)
    nodes.push(node)

    if (closed ? node === start : degree.get(node) !== 2) break

    const next = uniqueEdges(node, edges).find(candidate => !used.has(candidate))
    if (next === undefined) throw new Error('Track graph ended before reaching a boundary')
    edgeIndex = next
  }
  return { nodes, legs }
}

/**
 * Extract maximal geometric traces for one rendered map line.
 * Tracks are joined only when their endpoint coordinates are equal.
 */
export function traceLine(map: MetroMap, line: number): LineTrace[] {
  if (!Number.isInteger(line) || !map.lines[line]) throw new RangeError(`Unknown line ${line}`)

  const nodes = new Map<string, Node>()
  const edges: Edge[] = []
  for (const [track, source] of map.tracks.entries()) {
    if (!source.lines.includes(line)) continue
    if (!Array.isArray(source.points) || source.points.length < 2) {
      throw new RangeError(`Track ${track} has an empty segment`)
    }
    for (const point of source.points) {
      if (!Array.isArray(point) || point.length !== 2 || !point.every(Number.isFinite)) {
        throw new RangeError(`Track ${track} has invalid points`)
      }
    }
    if (source.points.every((point, i) => i === 0 || (point[0] === source.points[0][0] && point[1] === source.points[0][1]))) {
      throw new RangeError(`Track ${track} has zero length`)
    }

    const first = source.points[0], last = source.points[source.points.length - 1]
    function getNode(at: Point) {
      const key = pointKey(at)
      let node = nodes.get(key)
      if (!node) {
        node = { key, at: [...at], edges: [] }
        nodes.set(key, node)
      }
      return node
    }
    const edge: Edge = { track, points: source.points, a: getNode(first), b: getNode(last) }
    const edgeIndex = edges.push(edge) - 1
    edge.a.edges.push(edgeIndex)
    edge.b.edges.push(edgeIndex)
  }

  const degree = new Map<Node, number>([...nodes.values()].map(node => [node, node.edges.length]))
  const used = new Set<number>()
  const traces: { nodes: Node[]; legs: DirectedTrack[] }[] = []
  const boundaries = [...nodes.values()]
    .filter(node => degree.get(node) !== 2)
    .sort((a, b) => comparePoint(a.at, b.at))

  for (const node of boundaries) {
    for (const edge of uniqueEdges(node, edges)) {
      if (!used.has(edge)) traces.push(traceFrom(node, edge, edges, degree, used, false))
    }
  }

  const stationAt = stationNumbers(map)
  while (used.size < edges.length) {
    const start = [...nodes.values()]
      .filter(candidate => candidate.edges.some(edge => !used.has(edge)))
      .sort((a, b) => comparePoint(a.at, b.at))[0]

    const choices = uniqueEdges(start, edges).filter(edge => !used.has(edge))
    choices.sort((a, b) => compareEdgeFrom(edges[a], edges[b], start))
    traces.push(traceFrom(start, choices[0], edges, degree, used, true))
  }

  if (used.size !== edges.length) throw new Error('Track graph traversal left an edge unused')
  const edgesByTrack = new Map(edges.map(edge => [edge.track, edge]))
  const result = traces.map(({ nodes, legs }) => makeTrace(edgesByTrack, nodes, legs, stationAt))
  result.sort((a, b) => comparePoints(a.points, b.points))
  return result
}

export const traceTracks = traceLine
