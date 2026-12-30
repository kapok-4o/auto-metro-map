import type { Label, Map as MetroMap, Network, Point } from './model.ts'
import { ease, fit, motion } from './fit.ts'
import { bends, endpoints, spurMotion } from './tracks.ts'

export type * from './model.ts'

export interface Frame extends MetroMap {
  labels: (Label & { opacity: number })[]
}

export interface Morph {
  /** Borrowed until the next call. Treat all arrays as read-only. */
  frame(progress: number, reducedMotion?: boolean): Frame
}

/** Scrub in either direction. Each instance owns one reusable set of coordinates. */
export function createMorph(network: Network, map: MetroMap): Morph {
  const { nodes, project } = fit(network, map)
  const geographicWater = network.water?.map(w => w.kind === 'river'
    ? { ...w, points: w.points.map(project) }
    : { ...w, rings: w.rings.map(ring => ring.map(project)) })
  const byId = new Map(map.stations.map((s, i) => [s.id, nodes[i]]))
  for (const [primary] of map.station_groups ?? []) {
    byId.set(map.stations[primary].id, nodes[primary])
  }
  const ends = endpoints(network, map, nodes, byId)
  const move = motion(network, byId, nodes)
  const curves: ((w: number) => void)[] = []
  const tracks = map.tracks.map((track, i) => {
    const edge = ends[i]
    if (!edge) return { ...track, points: [] }
    const { a, b } = edge
    const points = track.points.map((): Point => [0, 0])
    points[0] = a.at
    points[points.length - 1] = b.at
    if (points.length > 2) curves.push(bends(track.points, points, a, b))
    return { ...track, points }
  })

  const labels = map.labels.map(label => ({ ...label, at: [0, 0] as Point, opacity: 0 }))
  const anchors = map.labels.map(label => byId.get(label.station))
  const result: Frame = {
    ...map, tracks, labels,
    stations: map.stations.map((station, i) => ({ ...station, at: nodes[i].at })),
  }

  function place(t: number) {
    move(t)
    const detail = ease((t - 0.2) / 0.8)
    for (let i = 0; i < curves.length; i++) curves[i](detail)
  }
  let adjustSpurs: ReturnType<typeof spurMotion> | undefined

  return {
    frame(progress, reducedMotion = false) {
      const p = reducedMotion ? (progress >= 0.5 ? 1 : 0)
        : progress > 0 ? Math.min(progress, 1) : 0
      // Reserve a still interval at each end. Text is invisible while it moves.
      const t = Math.max(0, Math.min(1, (p - 0.14) / 0.72))
      const opacity = ease(1 - p / 0.14) + ease((p - 0.86) / 0.14)
      // Sampling overwrites the shared coordinates. Run it before placing the requested frame.
      if (t > 0 && t < 1) adjustSpurs ??= spurMotion(tracks, place)
      place(t)
      adjustSpurs?.(t)
      const water = t === 0 ? geographicWater : map.water
      if (water) result.water = water
      else delete result.water
      for (let i = 0; i < labels.length; i++) {
        const at = labels[i].at, target = map.labels[i].at, node = anchors[i]
        labels[i].opacity = opacity
        at[0] = node && t !== 1 ? target[0] + (node.at[0] - node.to[0]) : target[0]
        at[1] = node && t !== 1 ? target[1] + (node.at[1] - node.to[1]) : target[1]
      }
      return result
    },
  }
}
