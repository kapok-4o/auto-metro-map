import type { NewLine, Options, Stop } from './engine.ts'
import type { Point } from './morph/model.ts'
import { parseNetwork, type Network, type Problem } from './network.ts'
import type { Anchor, Placement } from './replay.ts'

type ProjectData = { network: Network; options: Options; lines: NewLine[] }
export type Project = ProjectData & { version: 1 }

function fail(code: Problem['code'] | 'version' | 'option' | 'level' | 'intervals' | 'anchors', field: string): never {
  throw { code, field }
}

function object(value: unknown, field: string): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value)) fail('object', field)
  return value as Record<string, unknown>
}

function list(value: unknown, field: string): unknown[] {
  if (!Array.isArray(value)) fail('list', field)
  return value
}

function string(value: unknown, field: string): string {
  if (typeof value !== 'string' || /[\u0000-\u0008\u000b\u000c\u000e-\u001f\ud800-\udfff\ufffe\uffff]/u.test(value)) {
    fail('string', field)
  }
  return value
}

function id(value: unknown, field: string) {
  const key = string(value, field)
  if (!key.trim()) fail('string', field)
  return key
}

function finite(value: unknown, field: string, code: 'coordinate' | 'option' | 'intervals') {
  if (typeof value !== 'number' || !Number.isFinite(value)) fail(code, field)
  return value
}

function point(value: unknown, field: string): Point {
  const pair = list(value, field)
  if (pair.length !== 2) fail('pair', field)
  return [finite(pair[0], field + '[0]', 'coordinate'), finite(pair[1], field + '[1]', 'coordinate')]
}

function readNetwork(value: unknown): Network {
  const network = object(value, 'network')
  try {
    return parseNetwork(JSON.stringify(network))
  } catch (error) {
    const { code, field } = error as Problem
    fail(code ?? 'json', field ? 'network.' + field : 'network')
  }
}

function readOptions(value: unknown): Options {
  const data = object(value, 'options')
  const language = string(data.language, 'options.language')
  const text_size = finite(data.text_size, 'options.text_size', 'option')
  const spread = finite(data.spread, 'options.spread', 'option')
  const { dark, style, bilingual, target_aspect_ratio } = data
  if (text_size <= 0) fail('option', 'options.text_size')
  if (spread < 0 || spread > 1) fail('option', 'options.spread')
  if (typeof dark !== 'boolean') fail('option', 'options.dark')
  const options: Options = { language, text_size, spread, dark }
  if (style !== undefined) {
    if (style !== 'schematic' && style !== 'classic' && style !== 'transit') fail('option', 'options.style')
    options.style = style
  }
  if (data.stop_marker !== undefined) {
    if (data.stop_marker !== 'tick' && data.stop_marker !== 'dot') fail('option', 'options.stop_marker')
    options.stop_marker = data.stop_marker
  }
  if (bilingual !== undefined) {
    if (typeof bilingual !== 'boolean') fail('option', 'options.bilingual')
    options.bilingual = bilingual
  }
  if (target_aspect_ratio !== undefined) {
    const ratio = finite(target_aspect_ratio, 'options.target_aspect_ratio', 'option')
    if (ratio <= 0) fail('invalid_aspect_ratio', 'options.target_aspect_ratio')
    options.target_aspect_ratio = ratio
  }
  return options
}

function readPlacement(value: unknown, field: string, count: number): Placement {
  const data = object(value, field)
  const level = data.level
  if (typeof level !== 'number' || !Number.isInteger(level) || level < 0 || level > 5) fail('level', field + '.level')
  const lengths = list(data.intervals, field + '.intervals')
  if (lengths.length !== count - 1) fail('intervals', field + '.intervals')
  const intervals = Array.from(lengths, (length, i) => {
    const path = `${field}.intervals[${i}]`
    const distance = finite(length, path, 'intervals')
    if (distance < 0) fail('intervals', path)
    return distance
  })
  return { level, intervals }
}

function readAnchors(value: unknown, field: string, stations: ReadonlySet<string>): Anchor[] {
  const refs = list(value, field)
  if (!refs.length) fail('anchors', field)
  const seen = new Set<string>()
  return Array.from(refs, (ref, i) => {
    const path = `${field}[${i}]`
    const anchor = object(ref, path)
    const station = id(anchor.station, path + '.station')
    if (!stations.has(station)) fail('unknown', path + '.station')
    if (seen.has(station)) fail('duplicate', path + '.station')
    seen.add(station)
    return { station, offset: point(anchor.offset, path + '.offset') }
  })
}

function readStops(value: unknown, field: string, stations: Set<string>): Stop[] {
  const items = list(value, field)
  if (items.length < 2) fail('empty', field)
  const added = new Set<string>()
  const stops: Stop[] = []
  for (const [i, item] of items.entries()) {
    const path = `${field}[${i}]`
    const data = object(item, path)
    const key = id(data.id, path + '.id')
    if (data.at === undefined && data.anchors !== undefined) fail('anchors', path + '.anchors')
    if (data.name === undefined && data.at === undefined) {
      if (!stations.has(key)) fail('unknown', path + '.id')
      if (stops.at(-1)?.id === key) fail('duplicate', path + '.id')
      stops.push({ id: key })
      continue
    }
    if (stations.has(key) || added.has(key)) fail('duplicate', path + '.id')
    added.add(key)
    const name = string(data.name, path + '.name')
    if (data.at === undefined) {
      stops.push({ id: key, name })
      continue
    }
    const at = point(data.at, path + '.at')
    const anchors = readAnchors(data.anchors, path + '.anchors', stations)
    stops.push({ id: key, name, at, anchors })
  }
  // rememberLine anchors against the drawing before the entire line was added.
  for (const key of added) stations.add(key)
  return stops
}

function readLines(value: unknown, network: Network): NewLine[] {
  const stations = new Set(network.stations.map(s => s.id))
  const ids = new Set(network.lines.map(l => l.id))
  return Array.from(list(value, 'lines'), (item, i) => {
    const path = `lines[${i}]`
    const line = object(item, path)
    const key = id(line.id, path + '.id')
    if (ids.has(key)) fail('duplicate', path + '.id')
    ids.add(key)
    const name = string(line.name, path + '.name')
    const short = string(line.short, path + '.short')
    const color = string(line.color, path + '.color')
    if (!/^#[a-f0-9]{6}$/i.test(color)) fail('color', path + '.color')
    const stops = readStops(line.stops, path + '.stops', stations)
    const placement = readPlacement(line.placement, path + '.placement', stops.length)
    return { id: key, name, short, color, stops, placement }
  })
}

function project(data: Record<string, unknown>): Project {
  if (data.version !== 1) fail('version', 'version')
  const network = readNetwork(data.network)
  const options = readOptions(data.options)
  const lines = readLines(data.lines, network)
  return { version: 1, network, options, lines }
}

// Use the original network and the accepted options and lines from the shown snapshot.
export function exportProject(data: ProjectData & { version?: 1 }): string {
  const { version = 1, network, options, lines } = data
  return JSON.stringify(project({ version, network, options, lines }))
}

export function parseProject(text: string): Project {
  let data: unknown
  try {
    data = JSON.parse(text.replace(/^\uFEFF/, ''))
  } catch {
    fail('json', 'JSON')
  }
  return project(object(data, 'JSON'))
}
