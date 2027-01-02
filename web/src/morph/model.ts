// JSON field names and defaults follow model.rs. Coordinates are in grid cells, y down.
export type Point = [number, number]
export type Mode = 'metro' | 'rail' | 'tram' | 'monorail'
export type Anchor = 'start' | 'middle' | 'end'

export interface Network {
  name: string
  names?: Record<string, string>
  stations: Station[]
  lines: Line[]
  links?: [string, string][]
  attribution?: string
  water?: Water[]
}

export interface Station {
  id: string
  name: string
  names?: Record<string, string>
  lon: number
  lat: number
}

export interface Line {
  id: string
  name: string
  short?: string
  color: string
  mode?: Mode
  paths: string[][]
}

type WaterName = { name: string; names?: Record<string, string> }
export type Water = WaterName & ({ kind: 'river'; points: Point[]; width_m?: number } | { kind: 'area'; rings: Point[][] })

export interface Map {
  stop_marker?: 'tick' | 'dot'
  style?: 'schematic' | 'classic' | 'transit'
  name: string
  attribution: string
  lines: MapLine[]
  stations: MapStation[]
  links?: [number, number][]
  /** Indices into stations. Markers share an ID, the first owns the label. */
  station_groups?: number[][]
  tracks: Track[]
  labels: Label[]
  water?: Water[]
  aspect?: { target: number; actual: number; relative_error: number }
  label_coverage?: { labelled: number; stations: number }
  paper_omissions?: {
    termini: [station: string, line: string][]
    walks: [from: string, to: string][]
  }
}

export interface MapLine {
  id: string
  name: string
  short: string
  color: string
  mode: Mode
}

export interface MapStation {
  id: string
  at: Point
  lines: number[]
}

export interface Track {
  points: Point[]
  lines: number[]
}

export interface Label {
  font_scale?: number
  bilingual?: boolean
  station: string
  text: string[]
  at: Point
  angle: number
  anchor: Anchor
}
