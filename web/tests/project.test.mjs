import { test } from 'node:test'
import assert from 'node:assert/strict'
import { defaults } from '../src/engine.ts'
import { parseNetwork } from '../src/network.ts'
import { exportProject, parseProject } from '../src/project.ts'
import { rememberLine, replayLine } from '../src/replay.ts'

function example() {
  const network = parseNetwork(JSON.stringify({
    name: '海湾',
    stations: [
      { id: 'a', name: '东门', names: { ja: '東門' }, lon: 120, lat: 32 },
      { id: 'b', name: '桜橋', names: { zh: '樱桥' }, lon: 121, lat: 32 },
    ],
    lines: [{ id: 'L', name: '本線', color: '#3070aa', paths: [['a', 'b']] }],
  }))
  const options = { ...defaults, language: 'ja', spread: 0.5, dark: true, bilingual: false, target_aspect_ratio: 0.72 }
  const base = { stations: [{ id: 'a', at: [0, 0] }, { id: 'b', at: [4, 0] }], tracks: [] }
  const c = { id: 'c', name: '西湖', at: [-3, 0] }
  const d = { id: 'd', name: 'みなと', at: [-6, 0] }
  const first = { stations: [...base.stations, c] }
  const second = { stations: [...first.stations, d] }
  const lines = [
    rememberLine(base, first, { id: 'N1', short: '1', name: '湖线', color: '#206040', stops: [{ id: 'a' }, c] }, 0),
    rememberLine(first, second, { id: 'N2', short: '2', name: '港線', color: '#ec6110', stops: [{ id: 'c' }, d] }, 5),
  ]
  return { network, options, lines }
}

test('Chinese and Japanese names and both confirmed lines survive a change of layout', () => {
  const original = example()
  const text = exportProject(original)
  const saved = parseProject(text)
  assert.deepEqual(saved, { version: 1, ...original })
  assert.equal(exportProject(saved), text)
  assert.equal(saved.lines[1].stops[1].anchors[0].station, 'c')

  const moved = { stations: [{ id: 'a', at: [10, 2] }, { id: 'b', at: [14, 2] }], tracks: [] }
  const engine = {
    addLine(map, line) {
      const stations = [...map.stations, line.stops[1]]
      return { ...map, stations, level: line.placement.level }
    },
  }
  const result = saved.lines.reduce((map, line) => replayLine(engine, map, line, saved.options), moved)
  assert.deepEqual(result.stations.slice(2).map(s => s.at), [[7, 2], [4, 2]])
})

test('only the original network, accepted options and replay data go into the file', () => {
  const input = example()
  const line = input.lines[0]
  const stop = line.stops[1]
  const extra = { svg: '<svg/>', path: 'local.json', cache: { map: {} } }
  for (const part of [input, input.network, input.network.stations[0], input.options, line, line.placement, stop, stop.anchors[0]]) {
    Object.assign(part, extra)
  }
  input.draft = { id: 'draft' }
  input.source = { input: 'local.json' }
  const before = structuredClone(input)
  const text = exportProject(input)
  assert.deepEqual(input, before)
  assert.deepEqual(JSON.parse(text), JSON.parse(JSON.stringify({ version: 1, ...example() })))
  assert.deepEqual(parseProject(JSON.stringify({ ...input, version: 1 })), { version: 1, ...example() })
})

test('an unedited network and automatically placed stops need no anchors', () => {
  const { network, lines } = example()
  const empty = { network, options: defaults, lines: [] }
  assert.deepEqual(parseProject('\ufeff' + exportProject(empty)), { version: 1, ...empty })
  lines[0].stops[1] = { id: 'c', name: '西湖' }
  const saved = parseProject(exportProject({ ...empty, lines }))
  assert.deepEqual(saved.lines, lines)
})

test('rejects malformed JSON and missing or unknown versions before reading the network', () => {
  assert.throws(() => parseProject('{'), { code: 'json', field: 'JSON' })
  for (const version of [undefined, '1', 2]) {
    assert.throws(() => parseProject(JSON.stringify({ version })), { code: 'version', field: 'version' })
  }
})

test('a fixed station always needs an anchor on the preceding drawing', () => {
  for (const anchors of [undefined, [], null]) {
    const input = example()
    input.lines[0].stops[1].anchors = anchors
    const error = { field: 'lines[0].stops[1].anchors' }
    assert.throws(() => parseProject(JSON.stringify({ version: 1, ...input })), error)
    assert.throws(() => exportProject(input), error)
  }
})

test('base network errors retain their code and the full project path', () => {
  const input = example()
  input.network.lines[0].paths[0][0] = 'c'
  assert.throws(() => parseProject(JSON.stringify({ version: 1, ...input })),
    { code: 'unknown', field: 'network.lines[0].paths[0][0]' })
})

test('rejects invalid references and duplicate declarations at the offending field', () => {
  for (const [field, code, change] of [
    ['lines[0].id', 'duplicate', a => { a.id = 'L' }],
    ['lines[1].id', 'duplicate', (a, b) => { b.id = a.id }],
    ['lines[0].stops[1].id', 'duplicate', a => { a.stops[1].id = 'b' }],
    ['lines[0].stops[2].id', 'duplicate', a => { a.stops.push({ id: 'c', name: '另一站' }) }],
    ['lines[1].stops[1].id', 'duplicate', (a, b) => { b.stops[1].id = 'c' }],
    ['lines[0].stops[0].id', 'unknown', a => { a.stops[0].id = 'd' }],
    ['lines[0].stops[1].anchors[0].station', 'unknown', a => { a.stops[1].anchors[0].station = 'd' }],
    ['lines[0].stops[1].anchors[0].station', 'unknown', a => { a.stops[1].anchors[0].station = 'c' }],
    ['lines[0].stops[2].anchors[0].station', 'unknown', (a, b) => { a.stops.push(b.stops[1]) }],
    ['lines[0].stops[1].anchors[1].station', 'duplicate', a => { a.stops[1].anchors[1].station = 'a' }],
  ]) {
    const input = example()
    change(...input.lines)
    assert.throws(() => parseProject(JSON.stringify({ version: 1, ...input })), { code, field })
  }
})

test('rejects a JSON number that overflows before replay', () => {
  const input = example()
  input.lines[0].stops[1].at[1] = 'overflow'
  const text = JSON.stringify({ version: 1, ...input }).replace('"overflow"', '1e400')
  assert.throws(() => parseProject(text), { code: 'coordinate', field: 'lines[0].stops[1].at[1]' })
})

test('checks options, point dimensions, levels and one distance per hop on import and export', () => {
  for (const [field, change] of [
    ['options.dark', (_, o) => { o.dark = 1 }],
    ['options.spread', (_, o) => { o.spread = -1 }],
    ['options.text_size', (_, o) => { o.text_size = 0 }],
    ['options.target_aspect_ratio', (_, o) => { o.target_aspect_ratio = 0 }],
    ['options.style', (_, o) => { o.style = 'unknown' }],
    ['lines[0].color', a => { a.color = 'blue' }],
    ['lines[0].stops', a => { a.stops.pop() }],
    ['lines[0].stops[1].name', a => { delete a.stops[1].name }],
    ['lines[0].stops[1].at', a => { a.stops[1].at = [1] }],
    ['lines[0].stops[1].at[0]', a => { a.stops[1].at[0] = Infinity }],
    ['lines[0].stops[1].anchors[0].offset[1]', a => { a.stops[1].anchors[0].offset[1] = NaN }],
    ['lines[0].placement', a => { delete a.placement }],
    ['lines[0].placement.level', a => { a.placement.level = 6 }],
    ['lines[0].placement.level', a => { a.placement.level = 1.5 }],
    ['lines[0].placement.intervals', a => { a.placement.intervals = [] }],
    ['lines[0].placement.intervals', a => { a.placement.intervals = [1, 2] }],
    ['lines[0].placement.intervals[0]', a => { a.placement.intervals = [-1] }],
    ['lines[0].placement.intervals[0]', a => { a.placement.intervals = [Infinity] }],
  ]) {
    const input = example()
    change(input.lines[0], input.options)
    assert.throws(() => parseProject(JSON.stringify({ version: 1, ...input })), { field })
    assert.throws(() => exportProject(input), { field })
  }
})

test('project keeps the schematic stop marker choice', () => {
  const project = example()
  assert.equal(defaults.stop_marker, 'dot')
  project.options.stop_marker = 'tick'
  assert.equal(parseProject(exportProject(project)).options.stop_marker, 'tick')
  project.options.stop_marker = 'ring'
  assert.throws(() => parseProject(JSON.stringify({ version: 1, ...project })))
})
