export type Point = [number, number]
export type Mode = 'metro' | 'rail' | 'tram' | 'monorail'
export type Style = 'schematic' | 'classic' | 'transit'

interface Named {
  name: string
  names?: Record<string, string>
}

export interface Station extends Named {
  id: string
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

export type Water = Named & (
  | { kind: 'river'; points: Point[]; width_m?: number }
  | { kind: 'area'; rings: Point[][] }
)

export interface Network extends Omit<Named, 'name'> {
  name?: string
  data_date?: string
  stations: Station[]
  lines: Line[]
  links?: [string, string][]
  attribution?: string
  water?: Water[]
}

export interface LayoutOptions {
  style?: Style
  stop_marker?: 'tick' | 'dot'
  language?: string
  bilingual?: boolean
  text_size?: number
  spread?: number
  target_aspect_ratio?: number
  fold_aspect_ratio?: number
  fold_tails?: boolean
  label_scales?: number[]
  cuts?: { line: string; station: string; toward: string }[]
  important_links?: [string, string][]
}

export interface RenderOptions {
  style?: Style
  stop_marker?: 'tick' | 'dot'
  dark?: boolean
  text_size?: number
}

export interface Label {
  station: string
  text: string[]
  at: Point
  angle: number
  anchor: 'start' | 'middle' | 'end'
  font_scale?: number
  bilingual?: boolean
}

export interface Map {
  style?: Style
  stop_marker?: 'tick' | 'dot'
  name: string
  attribution: string
  legend?: {
    local?: string
    english?: string
    date?: string
    termini?: Record<string, [string, string][]>
  }
  lines: (Required<Omit<Line, 'paths'>> & { added?: boolean })[]
  stations: { id: string; at: Point; lines: number[] }[]
  tracks: { points: Point[]; lines: number[] }[]
  labels: Label[]
  links: [number, number][]
  water?: Water[]
  aspect?: { target: number; actual: number; relative_error: number }
  continuations?: {
    station: string
    line: number
    toward: string
    text: string
    shaft: [Point, Point]
    at: Point
  }[]
  label_coverage?: { labelled: number; stations: number }
  protected_walks?: [number, number][]
  paper_omissions?: { termini: [string, string][]; walks: [string, string][] }
}

export type Stop =
  | { id: string; name?: never; at?: never }
  | { id: string; name: string; at?: Point }

export interface NewLine {
  id: string
  name: string
  short: string
  color: string
  stops: Stop[]
}

export interface Blockage {
  /** Zero-based indices in NewLine.stops. Equal indices identify a single site. */
  from: number
  to: number
  obstacle: string
}

export interface LinePreview {
  map: Map
  level: 0 | 1 | 2 | 3 | 4 | 5
  compromised: boolean
  blockages: Blockage[]
  pending_label_tiers: string[]
}

export type ErrorCode =
  | 'unknown_station' | 'duplicate_id' | 'empty_network' | 'invalid_aspect_ratio'
  | 'invalid_label_scales' | 'invalid_cut' | 'no_layout' | 'invalid_layout'
  | 'invisible_hop' | 'invalid_request' | 'wasm_error'

type Operation = 'layout' | 'add_line' | 'render'

export class MetroMapError extends Error {
  constructor(operation: Operation, code: ErrorCode, message: string,
    details?: { hard_errors?: Record<string, number>; from?: number; to?: number; cause?: unknown })
  readonly operation: Operation
  readonly code: ErrorCode
  readonly hard_errors?: Record<string, number>
  /** Zero-based stop indices for invisible_hop. */
  readonly from?: number
  readonly to?: number
}

export function layout(network: Network, options?: LayoutOptions): Map
export function previewLine(map: Map, line: NewLine, options?: LayoutOptions): LinePreview
export function render(map: Map, options?: RenderOptions): string
