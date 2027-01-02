import { createMorph } from './morph/index.ts'
import { stationLanguages } from './language.ts'
import type { Map as Drawing, Point } from './morph/index.ts'
import { firstUnservedStation, type Network, type Problem } from './network.ts'
import { replayLine } from './replay.ts'
import type { Anchor, Placement } from './replay.ts'

export type Options = { language: string; text_size: number; spread: number; dark: boolean; midline_badges?: boolean; stop_marker?: 'tick' | 'dot'; style?: 'schematic' | 'classic' | 'transit'; bilingual?: boolean; target_aspect_ratio?: number; fold_aspect_ratio?: number; fold_tails?: boolean }
export const defaults: Options = { language: '', text_size: 0.3, spread: 0.6, dark: false, style: 'schematic', stop_marker: 'dot' }
export const paperPresets = { city: undefined, poster: 0.72, phone: 0.62, square: 1, landscape: 1.78 } as const

type Exports = {
  memory: WebAssembly.Memory
  alloc(length: number): number
  layout(ptr: number, length: number): number
  add_line(ptr: number, length: number): number
  render(ptr: number, length: number): number
  result_len(): number
}

export type Stop = { id: string; name?: string; at?: Point; anchors?: Anchor[] }
export type NewLine = { id: string; name: string; short: string; color: string; stops: Stop[]; placement?: Placement }

type Preview = { level: number; compromised: boolean }
type Addition = Drawing & Preview & { blockages: { from: number; to: number; obstacle: string }[] }

const geometryRules = [
  'off_axis_segments', 'station_hits', 'track_overlaps', 'false_crossings', 'touching_corners',
  'label_track_overlaps', 'label_marker_overlaps', 'label_label_overlaps', 'ambiguous_labels',
  'ambiguous_continuations', 'acute_angles', 'wrong_station_order',
]

type LayoutFailure = { code?: string; hard_errors?: Record<string, number>; station?: unknown; directions?: unknown }

// Wasm messages can contain names and IDs from the file. Only report known
// codes, field paths and positive counts.
function layoutProblem(network: Network, { code, hard_errors, station, directions }: LayoutFailure): Problem {
  switch (code) {
    case 'unknown_station': return { code: 'unknown', field: 'lines[].paths' }
    case 'duplicate_id': return { code: 'duplicate', field: 'stations[].id / lines[].id' }
    case 'empty_network': return { code: 'empty', field: '' }
    case 'invalid_aspect_ratio':
    case 'invalid_label_scales':
    case 'invalid_cut':
    case 'no_layout':
      return { code, field: '' }
    case 'hub_layout':
      return {
        code: 'hub',
        field: typeof station === 'string' ? station : '',
        directions: typeof directions === 'number' && Number.isSafeInteger(directions) && directions > 0 ? directions : undefined,
      }
    case 'invalid_layout': {
      const count = (rule: string) => {
        const value = hard_errors?.[rule] ?? 0
        return Number.isSafeInteger(value) && value > 0 ? value : 0
      }
      const missing = count('missing_stations')
      if (missing) return { code: 'missing_stations', field: firstUnservedStation(network), count: missing }
      const conflicts = geometryRules.reduce((sum, rule) => sum + count(rule), 0)
      if (conflicts && Number.isSafeInteger(conflicts)) return { code: 'geometry', field: '', count: conflicts }
    }
  }
  return { code: 'layout', field: '' }
}

export function wrap(instance: WebAssembly.Instance) {
  const wasm = instance.exports as unknown as Exports
  const encoder = new TextEncoder()
  const decoder = new TextDecoder('utf-8', { fatal: true })

  function call(method: 'layout' | 'add_line' | 'render', value: unknown) {
    const bytes = encoder.encode(JSON.stringify(value))
    const ptr = wasm.alloc(bytes.length)
    if (!ptr) throw new RangeError('Wasm buffer allocation failed')
    new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes)
    const result = wasm[method](ptr, bytes.length)
    // Allocation and layout can both grow memory, invalidating earlier views.
    return decoder.decode(new Uint8Array(wasm.memory.buffer, result, wasm.result_len()))
  }

  return {
    layout(network: Network, { language, text_size, spread, target_aspect_ratio, fold_aspect_ratio, fold_tails, style, stop_marker, bilingual }: Options, route?: unknown): Drawing {
      const map = JSON.parse(call('layout', { network, route, options: { language, text_size, spread, target_aspect_ratio, fold_aspect_ratio, fold_tails, style, stop_marker, bilingual } }))
      if (map?.error !== undefined || !map?.stations?.length) throw layoutProblem(network, map ?? {})
      return map
    },
    addLine(map: Drawing, line: NewLine, options: Options): Addition {
      const result = JSON.parse(call('add_line', { map, line, options }))
      if (result.code === 'split_station_edit') throw { code: 'split', field: '' }
      if (result.error || !result.stations?.length) {
        const field = Number.isInteger(result.from) ? `${result.from + 1}:${result.to + 1}` : ''
        throw { code: 'route', field }
      }
      return result
    },
    render(map: Drawing, options?: Options) {
      const { dark, text_size, midline_badges } = options ?? defaults
      const stop_marker = options?.stop_marker ?? map.stop_marker
      const svg = call('render', { ...map, dark, text_size, midline_badges, stop_marker })
      if (!svg.startsWith('<svg')) throw { code: 'layout', field: '' }
      return svg
    },
  }
}

export type Engine = ReturnType<typeof wrap>

export function prepare(engine: Engine, network: Network, options: Options, route?: unknown) {
  const languages = stationLanguages(network.stations)
  const language = languages.includes(options.language) ? options.language : ''
  let spread = options.spread
  function layout() {
    return engine.layout(network, { ...options, language, spread }, route)
  }

  let map: Drawing
  try {
    map = layout()
  } catch (error) {
    // Some networks cannot be routed at the default spacing. Report the
    // actual setting back to the slider, and respect explicit adjustments.
    const code = (error as Problem | null)?.code
    if (spread !== defaults.spread || (code !== 'geometry' && code !== 'no_layout')) throw error
    spread = 0.5
    map = layout()
  }
  return { map, language, languages, spread }
}

export type Base = ReturnType<typeof prepare>

export function renderMap(engine: Engine, network: Network, base: Base, options: Options, draft?: NewLine) {
  const added = draft && engine.addLine(base.map, draft, options)
  const preview = added && { level: added.level, compromised: added.compromised }
  const map = added ?? base.map
  const svg = engine.render(map, options)
  const geography = createMorph(network, map).frame(0)
  const geoSvg = engine.render(geography, options)
  return { ...base, network, map, svg, geoSvg, preview }
}

// Only geometric and language changes need a new layout.
export function renderer(engine: Engine, network: Network, route?: unknown) {
  let base: Base | undefined
  let previousMarker: Options['stop_marker']
  let previousStyle: Options['style']
  let previousBilingual: boolean | undefined
  let previousSize = 0
  let previousPaper: number | undefined
  let previousFold: number | undefined
  let previousFoldTails: boolean | undefined
  return (options: Options, lines: NewLine[] = []) => {
    if (!base || base.language !== options.language || base.spread !== options.spread ||
        previousMarker !== options.stop_marker || previousStyle !== options.style || previousBilingual !== options.bilingual ||
        previousSize !== options.text_size || previousPaper !== options.target_aspect_ratio ||
        previousFold !== options.fold_aspect_ratio || previousFoldTails !== options.fold_tails) {
      base = prepare(engine, network, options, route)
      previousMarker = options.stop_marker
      previousStyle = options.style
      previousBilingual = options.bilingual
      previousSize = options.text_size
      previousPaper = options.target_aspect_ratio
      previousFold = options.fold_aspect_ratio
      previousFoldTails = options.fold_tails
    }
    const map = lines.reduce((map, line) => replayLine(engine, map, line, options), base.map)
    return renderMap(engine, network, { ...base, map }, options)
  }
}

export function draw(engine: Engine, network: Network, options: Options) {
  return renderer(engine, network)(options)
}

export type Result = ReturnType<typeof draw>
