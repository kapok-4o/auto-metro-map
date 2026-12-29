import { createMorph } from './morph/index.ts'
import { stationLanguages } from './language.ts'
import type { Map as Drawing, Point } from './morph/index.ts'
import type { Network } from './network.ts'
import { replayLine } from './replay.ts'
import type { Anchor, Placement } from './replay.ts'

export type Options = { language: string; text_size: number; spread: number; dark: boolean; style?: 'classic' | 'transit'; bilingual?: boolean; target_aspect_ratio?: number }
export const defaults: Options = { language: '', text_size: 0.3, spread: 0.6, dark: false, style: 'transit' }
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
    layout(network: Network, { language, text_size, spread, target_aspect_ratio, style, bilingual }: Options): Drawing {
      const map = JSON.parse(call('layout', { network, options: { language, text_size, spread, target_aspect_ratio, style, bilingual } }))
      if (map.error || !map.stations?.length) throw { code: 'layout', field: '' }
      return map
    },
    addLine(map: Drawing, line: NewLine, options: Options): Addition {
      const result = JSON.parse(call('add_line', { map, line, options }))
      if (result.error || !result.stations?.length) {
        const field = Number.isInteger(result.from) ? `${result.from + 1}:${result.to + 1}` : ''
        throw { code: 'route', field }
      }
      return result
    },
    render(map: Drawing, { dark, text_size } = defaults) {
      const svg = call('render', { ...map, dark, text_size })
      if (!svg.startsWith('<svg')) throw { code: 'layout', field: '' }
      return svg
    },
  }
}

export type Engine = ReturnType<typeof wrap>

export function prepare(engine: Engine, network: Network, options: Options) {
  const languages = stationLanguages(network.stations)
  const language = languages.includes(options.language) ? options.language : ''
  let spread = options.spread
  function layout() {
    return engine.layout(network, { ...options, language, spread })
  }

  let map: Drawing
  try {
    map = layout()
  } catch (error) {
    // Some networks cannot be routed at the default spacing. Report the
    // actual setting back to the slider, and respect explicit adjustments.
    if (spread !== defaults.spread || (error as { code?: string }).code !== 'layout') throw error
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
export function renderer(engine: Engine, network: Network) {
  let base: Base | undefined
  let previousStyle: Options['style']
  let previousBilingual: boolean | undefined
  let previousSize = 0
  let previousPaper: number | undefined
  return (options: Options, lines: NewLine[] = []) => {
    if (!base || base.language !== options.language || base.spread !== options.spread ||
        previousStyle !== options.style || previousBilingual !== options.bilingual ||
        previousSize !== options.text_size || previousPaper !== options.target_aspect_ratio) {
      base = prepare(engine, network, options)
      previousStyle = options.style
      previousBilingual = options.bilingual
      previousSize = options.text_size
      previousPaper = options.target_aspect_ratio
    }
    const map = lines.reduce((map, line) => replayLine(engine, map, line, options), base.map)
    return renderMap(engine, network, { ...base, map }, options)
  }
}

export function draw(engine: Engine, network: Network, options: Options) {
  return renderer(engine, network)(options)
}

export type Result = ReturnType<typeof draw>
