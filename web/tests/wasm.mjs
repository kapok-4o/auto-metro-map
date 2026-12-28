import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { defaults, draw, renderMap, wrap } from '../src/engine.ts'
import { appendStop, newLine } from '../src/editor.ts'
import { createMorph } from '../src/morph/index.ts'
import { parseNetwork } from '../src/network.ts'

const bytes = readFileSync(new URL('../src/metro.wasm', import.meta.url))
const { instance } = await WebAssembly.instantiate(bytes)
const core = wrap(instance)
const examples = new URL('../../examples/', import.meta.url)
const load = file => parseNetwork(readFileSync(new URL(file, examples), 'utf8'))

const checksums = JSON.parse(readFileSync(new URL('./layout-checksums.json', import.meta.url), 'utf8'))

// Compare the full serialized map before parsing can change a double.
// The editor imports a subset of the network, so give the core the original
// fixture here to exercise rivers as well as the transport layers.
function checksum(bytes) {
  let hash = 0xcbf29ce484222325n
  for (const byte of bytes) {
    hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 0x100000001b3n)
  }
  return hash.toString(16).padStart(16, '0')
}

function layoutChecksums(api, network) {
  const input = Buffer.from(`{"network":${network}}`)
  const ptr = api.alloc(input.length)
  assert.ok(ptr)
  new Uint8Array(api.memory.buffer, ptr, input.length).set(input)
  const out = api.layout(ptr, input.length)
  const bytes = Buffer.from(api.memory.buffer, out, api.result_len())
  // Rendering reuses the Wasm result buffer. Hash the map first.
  const map = checksum(bytes)
  const drawing = JSON.parse(bytes.toString('utf8'))
  assert.ok(drawing.stations?.length)
  return { map, svg: checksum(Buffer.from(core.render(drawing, defaults))) }
}

const cities = ['berlin', 'chengdu', 'guangzhou', 'london', 'paris', 'tokyo', 'vienna']
test('all reference cities have native and Wasm checksums', () => {
  assert.deepEqual(Object.keys(checksums).sort(), cities)
})

for (const file of readdirSync(examples).filter(file => file.endsWith('.json'))) {
  test(file, t => {
    const network = load(file)
    const start = performance.now()
    const result = draw(core, network, defaults)
    const elapsed = performance.now() - start
    const { map, svg, geoSvg, spread, languages } = result
    const expected = checksums[file.slice(0, -5)]
    if (expected) {
      assert.equal(spread, defaults.spread)
      const original = readFileSync(new URL(file, examples), 'utf8')
      assert.deepEqual(layoutChecksums(instance.exports, original), expected)
    }
    const options = { ...defaults, spread }
    assert.deepEqual(map, core.layout(network, options))
    assert.equal(svg, core.render(map, options))
    const served = new Set(network.lines.flatMap(line => line.paths.flat()))
    assert.equal(map.stations.length, served.size)
    assert.equal(svg.match(/ data-station="/g)?.length, map.stations.length)
    const labels = svg.split('<g id="labels"')[1].split('</g>')[0]
    assert.equal(labels.match(/<text /g)?.length ?? 0, map.labels.length)
    assert.doesNotMatch(svg, /NaN|Infinity/)
    const morph = createMorph(network, map)
    assert.equal(core.render(morph.frame(0), options), geoSvg)
    assert.equal(core.render(morph.frame(1), options), svg)
    assert.doesNotMatch(geoSvg, /NaN|Infinity/)
    const dark = core.render(map, { ...options, dark: true, text_size: 0.5 })
    assert.match(dark, /fill="#141a24"/)
    assert.match(dark, /font-size="20"/)
    const stations = new Map(network.stations.map(s => [s.id, s]))
    for (const language of languages) {
      for (const label of core.layout(network, { ...options, language }).labels) {
        const station = stations.get(label.station)
        const name = station.names?.[language]?.trim() || station.name
        assert.equal(label.text.join('').replaceAll(/\s/g, ''), name.replaceAll(/\s/g, ''))
      }
    }
    const left = map.stations.reduce((a, b) => a.at[0] <= b.at[0] ? a : b)
    const [x, y] = left.at
    let draft = appendStop(map, newLine(map, 'en'), 'en', left.id, left.at)
    draft = appendStop(map, draft, 'en', undefined, [x - 3, y])
    const before = performance.now()
    const preview = renderMap(core, network, result, options, draft)
    const added = performance.now() - before
    assert.ok(Number.isInteger(preview.preview.level) && preview.preview.level >= 0 && preview.preview.level <= 5)
    assert.equal(preview.preview.compromised, preview.preview.level === 5)
    assert.equal(preview.map.lines.length, map.lines.length + 1)
    assert.equal(preview.map.tracks.length, map.tracks.length + 1)
    assert.deepEqual(preview.map.stations.at(-1).at, [x - 3, y])
    assert.deepEqual(preview.map.stations.slice(0, -1).map(s => s.at), map.stations.map(s => s.at))
    assert.deepEqual(preview.map.tracks.slice(0, map.tracks.length), map.tracks)
    assert.deepEqual(preview.map.labels.slice(0, map.labels.length), map.labels)
    assert.ok(preview.svg.includes('data-line="' + draft.id + '"'))
    assert.ok(preview.geoSvg.includes('data-line="' + draft.id + '"'))
    t.diagnostic(`${map.stations.length} stations, ${map.labels.length} labels, spread ${spread}, ` +
      `draw ${elapsed.toFixed(1)} ms, add ${added.toFixed(1)} ms`)
  })
}

test('spread is applied by the core and rendering leaves the original colours intact', () => {
  const network = load('vienna.json')
  const a = draw(core, network, defaults)
  const b = draw(core, network, { ...defaults, spread: 0 })
  assert.notDeepEqual(a.map.stations, b.map.stations)
  assert.deepEqual(a.map.lines.map(l => l.color), network.lines.map(l => l.color))
})

test('a line can reuse a station and stop at a specific blank point without moving the map', () => {
  const map = core.layout(load('tiny.json'), defaults)
  const old = structuredClone(map)
  const left = map.stations.reduce((a, b) => a.at[0] <= b.at[0] ? a : b)
  const at = [left.at[0] - 4, left.at[1]]
  const line = { id: 'new', short: 'N', name: 'New', color: '#009988',
    stops: [{ id: left.id }, { id: 'new-stop', name: '<New>', at }] }
  const next = core.addLine(map, line, defaults)
  assert.deepEqual(next, core.addLine(map, line, defaults))
  assert.deepEqual(map, old)
  assert.deepEqual(next.stations.at(-1).at, at)
  assert.deepEqual(next.stations.slice(0, -1).map(s => s.at), map.stations.map(s => s.at))
  assert.deepEqual(next.tracks.slice(0, map.tracks.length), map.tracks)
  assert.equal(next.stations.find(s => s.id === left.id).lines.at(-1), map.lines.length)
  assert.match(core.render(next), /&lt;New&gt;/)
  assert.throws(() => core.addLine(next, line, defaults), { code: 'route' })
  assert.throws(() => core.addLine(map, { ...line, stops: [] }, defaults), { code: 'route' })
})

test('a blocked last exit still draws a line and warns about the compromise', () => {
  const map = core.layout(load('tiny.json'), defaults)
  map.stations = [{ id: 'a', at: [0, 0], lines: [0] }, { id: 'b', at: [8, 0], lines: [0] }]
  map.links = []
  map.labels = [{ station: 'a', text: ['Oak'], at: [0.32, 0.09], angle: 0, anchor: 'start' }]
  map.tracks = Array.from({ length: 7 }, (_, i) => {
    const angle = (i + 1) * Math.PI / 4
    return { lines: [0], points: [[0, 0], [0.3 * Math.cos(angle), 0.3 * Math.sin(angle)]] }
  })
  const line = { ...newLine(map, 'en'), stops: [{ id: 'a' }, { id: 'b' }] }
  const next = core.addLine(map, line, defaults)
  assert.equal(next.level, 5)
  assert.equal(next.compromised, true)
  assert.ok(next.blockages.length)
  assert.ok(core.render(next).includes('data-line="' + line.id + '"'))
})

test('a collapsed return trip reports its interval instead of confirming an empty line', () => {
  const map = core.layout(load('tiny.json'), defaults)
  map.tracks = []
  map.labels = []
  map.links = []
  map.stations = [{ id: 'a', at: [0, 0], lines: [0] }, { id: 'b', at: [0.01, 0], lines: [0] }]
  const line = { ...newLine(map, 'en'), stops: [{ id: 'a' }, { id: 'n', name: 'New' }, { id: 'a' }] }
  assert.throws(() => core.addLine(map, line, defaults), { code: 'route', field: '1:2' })
})

test('invalid buffers and malformed requests return errors without trapping', () => {
  const api = instance.exports
  for (const method of ['layout', 'render', 'add_line']) {
    for (const ptr of [0, api.alloc(1)]) {
      const out = api[method](ptr, 1)
      const text = new TextDecoder().decode(new Uint8Array(api.memory.buffer, out, api.result_len()))
      assert.ok(JSON.parse(text).error)
    }
  }
})
