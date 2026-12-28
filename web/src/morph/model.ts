// JSON field names and defaults follow model.rs. Coordinates are in grid cells, y down.
export type Point = [number, number]
export type Mode = 'metro' | 'rail' | 'tram' | 'monorail'
export type Anchor = 'start' | 'middle' | 'end'

export interface Network {
  name: string
  stations: Station[]
  lines: Line[]
  links?: [string, string][]
  attribution?: string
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

export interface Map {
  name: string
  attribution: string
  lines: MapLine[]
  stations: MapStation[]
  tracks: Track[]
  labels: Label[]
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
  station: string
  text: string[]
  at: Point
  angle: number
  anchor: Anchor
}
