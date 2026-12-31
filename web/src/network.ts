import type { Point, Water } from './morph/model.ts'

export type Station = {
  id: string
  name: string
  names?: Record<string, string>
  lon: number
  lat: number
}

type Line = {
  id: string
  name: string
  short?: string
  color: string
  mode?: 'metro' | 'rail' | 'tram' | 'monorail'
  paths: string[][]
}

export type Network = {
  name: string
  names?: Record<string, string>
  data_date?: string
  stations: Station[]
  lines: Line[]
  links?: [string, string][]
  attribution?: string
  water?: Water[]
}

export type Problem = { field: string } & ({
  code: 'json' | 'object' | 'list' | 'string' | 'duplicate' | 'coordinate' | 'color' |
    'mode' | 'water' | 'unknown' | 'pair' | 'empty' | 'read' | 'engine' | 'layout' | 'route' | 'replay' | 'export' | 'single' |
    'hub' | 'split' |
    'invalid_aspect_ratio' | 'invalid_label_scales' | 'invalid_cut' | 'no_layout'
  count?: never
  directions?: number
} | {
  code: 'missing_stations' | 'geometry'
  count: number
})

export function firstUnservedStation(network: Network) {
  const served = new Set<string>()
  for (const line of network.lines) {
    for (const path of line.paths) for (const id of path) served.add(id)
  }
  const index = network.stations.findIndex(station => !served.has(station.id))
  return index < 0 ? '' : `stations[${index}]`
}

function fail(code: Problem['code'], field = ''): never {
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
  // The same strings must survive both UTF-8 and XML serialization.
  if (typeof value !== 'string' || /[\u0000-\u0008\u000b\u000c\u000e-\u001f\ud800-\udfff\ufffe\uffff]/u.test(value)) {
    fail('string', field)
  }
  return value
}

function coordinate(value: unknown, field: string, limit: number): number {
  if (typeof value !== 'number' || !Number.isFinite(value) || Math.abs(value) > limit) fail('coordinate', field)
  return value
}

function names(value: unknown, field: string) {
  if (value === undefined) return
  return Object.fromEntries(Object.entries(object(value, field)).map(([key, text]) => [
    string(key, field), string(text, field + '.' + key.slice(0, 32)),
  ]))
}

function water(item: unknown, field: string): Water {
  const value = object(item, field)
  const name = string(value.name, field + '.name')
  const translated = names(value.names, field + '.names')
  function points(raw: unknown, path: string, minimum: number) {
    const points = list(raw, path)
    if (points.length < minimum) fail('water', path)
    return points.map((pair, i): Point => {
      const at = `${path}[${i}]`
      const p = list(pair, at)
      if (p.length !== 2) fail('water', at)
      return [coordinate(p[0], at + '[0]', 180), coordinate(p[1], at + '[1]', 90)]
    })
  }
  if (value.kind === 'river') {
    const width_m = value.width_m
    if (width_m !== undefined && (typeof width_m !== 'number' || !Number.isFinite(width_m) || width_m <= 0)) {
      fail('water', field + '.width_m')
    }
    return { kind: 'river', name, names: translated, points: points(value.points, field + '.points', 2), width_m }
  }
  if (value.kind === 'area') {
    const rings = list(value.rings, field + '.rings')
    if (!rings.length) fail('water', field + '.rings')
    return { kind: 'area', name, names: translated, rings: rings.map((r, i) => points(r, `${field}.rings[${i}]`, 3)) }
  }
  return fail('water', field + '.kind')
}

function unique(value: unknown, field: string, ids: Set<string>) {
  const id = string(value, field)
  if (!id.trim()) fail('string', field)
  if (ids.has(id)) fail('duplicate', field)
  ids.add(id)
  return id
}

// Keep engine-specific error messages and file contents out of the UI.
function syntaxLocation(error: unknown, text: string) {
  if (!(error instanceof SyntaxError)) return ''
  const position = /position (\d+)/i.exec(error.message)
  if (position) {
    const prefix = text.slice(0, Number(position[1]))
    const lines = prefix.split(/\r\n?|\n/)
    return `${lines.length}:${lines[lines.length - 1].length + 1}`
  }
  const at = /line (\d+) column (\d+)/i.exec(error.message)
  return at ? `${at[1]}:${at[2]}` : ''
}

export function parseNetwork(text: string): Network {
  const json = text.replace(/^\uFEFF/, '')
  let raw: unknown
  try {
    raw = JSON.parse(json)
  } catch (error) {
    fail('json', syntaxLocation(error, json))
  }
  const data = object(raw, 'JSON')
  const name = data.name === undefined ? '' : string(data.name, 'name')
  const attribution = data.attribution === undefined ? undefined : string(data.attribution, 'attribution')
  const data_date = data.data_date === undefined ? undefined : string(data.data_date, 'data_date')
  const stationIds = new Set<string>()
  const stations = list(data.stations, 'stations').map((item, i) => {
    const path = `stations[${i}]`
    const s = object(item, path)
    return {
      id: unique(s.id, path + '.id', stationIds),
      name: string(s.name, path + '.name'),
      lon: coordinate(s.lon, path + '.lon', 180),
      lat: coordinate(s.lat, path + '.lat', 90),
      names: names(s.names, path + '.names'),
    }
  })

  function station(value: unknown, field: string) {
    const id = string(value, field)
    if (!stationIds.has(id)) fail('unknown', field)
    return id
  }

  const lineIds = new Set<string>()
  let hasTrack = false
  const lines = list(data.lines, 'lines').map((item, i): Line => {
    const path = `lines[${i}]`
    const line = object(item, path)
    const id = unique(line.id, path + '.id', lineIds)
    const color = string(line.color, path + '.color')
    if (!/^#[a-f0-9]{6}$/i.test(color)) fail('color', path + '.color')
    const mode = line.mode
    if (mode !== undefined && mode !== 'metro' && mode !== 'rail' && mode !== 'tram' && mode !== 'monorail') {
      fail('mode', path + '.mode')
    }
    const paths = list(line.paths, path + '.paths').map((values, j) => {
      const key = `${path}.paths[${j}]`
      const ids = list(values, key).map((v, k) => station(v, `${key}[${k}]`))
      if (ids.some(s => s !== ids[0])) hasTrack = true
      return ids
    })
    return {
      id, name: string(line.name, path + '.name'), color, mode, paths,
      short: line.short === undefined ? undefined : string(line.short, path + '.short'),
    }
  })
  if (!hasTrack) fail('empty')
  const links = list(data.links === undefined ? [] : data.links, 'links').map((item, i): [string, string] => {
    const path = `links[${i}]`
    const pair = list(item, path)
    if (pair.length !== 2) fail('pair', path)
    return [station(pair[0], path + '[0]'), station(pair[1], path + '[1]')]
  })
  // Omit unrelated properties, including deeply nested metadata, from the Wasm input.
  const background = data.water === undefined ? undefined : list(data.water, 'water').map((item, i) => water(item, `water[${i}]`))
  return { name, names: names(data.names, 'names'), data_date, attribution, stations, lines, links, water: background }
}
