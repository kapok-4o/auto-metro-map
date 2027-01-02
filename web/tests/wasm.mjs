import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { defaults, draw, paperPresets, renderer, renderMap, wrap } from '../src/engine.ts'
import { appendStop, newLine } from '../src/editor.ts'
import { rememberLine, replayLine } from '../src/replay.ts'
import { bounds } from '../src/view.ts'
import { pngSize } from '../src/export.ts'
import { createMorph } from '../src/morph/index.ts'
import { parseNetwork } from '../src/network.ts'
import { explain } from '../src/copy.ts'

const bytes = readFileSync(new URL('../src/metro.wasm', import.meta.url))
const { instance, module } = await WebAssembly.instantiate(bytes)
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

function requestBytes(api, method, input, length = input.length) {
  const ptr = api.alloc(input.length)
  assert.ok(ptr)
  new Uint8Array(api.memory.buffer, ptr, input.length).set(input)
  const out = api[method](ptr, length)
  assert.ok(out)
  // Both calls can grow memory. Copy the current view before another request reuses it.
  return Buffer.from(new Uint8Array(api.memory.buffer, out, api.result_len()))
}

function layoutBytes(api, network, style) {
  const input = Buffer.from(`{"network":${network},"options":{"style":"${style}"}}`)
  return requestBytes(api, 'layout', input)
}

function layoutChecksums(api, network, style) {
  const bytes = layoutBytes(api, network, style)
  const map = checksum(bytes)
  const drawing = JSON.parse(bytes.toString('utf8'))
  assert.ok(drawing.stations?.length)
  return { map, svg: checksum(Buffer.from(core.render(drawing, defaults))) }
}

const cities = ['chengdu', 'london', 'tiny', 'vienna']
test('all bundled examples have native and Wasm checksums', () => {
  assert.deepEqual(Object.keys(checksums).sort(), cities)
})

test('folded London matches the native map and SVG', () => {
  const network = readFileSync(new URL('london.json', examples), 'utf8')
  const options = { ...defaults, style: 'classic', fold_aspect_ratio: 4 / 3 }
  const request = Buffer.from(`{"network":${network},"options":${JSON.stringify(options)}}`)
  const bytes = requestBytes(instance.exports, 'layout', request)
  const original = JSON.parse(bytes.toString('utf8'))
  assert.deepEqual(core.layout(JSON.parse(network), options), original)
  const svg = checksum(Buffer.from(core.render(original, options)))
  assert.deepEqual({ map: checksum(bytes), svg }, checksums.london.classic)
})

function testExample(file, t) {
    const network = load(file)
    const start = performance.now()
    const result = draw(core, network, defaults)
    const elapsed = performance.now() - start
    const { map, svg, geoSvg, spread, languages } = result
    assert.equal(map.name, network.names?.local ?? network.name)
    const expected = checksums[file.slice(0, -5)]
    assert.ok(expected, `missing checksum for ${file.slice(0, -5)}`)
    assert.equal(spread, defaults.spread)
    const original = readFileSync(new URL(file, examples), 'utf8')
    for (const style of ['classic', 'transit', 'schematic']) {
      assert.deepEqual(layoutChecksums(instance.exports, original, style), expected[style])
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
    assert.match(dark, /fill="#14181f"/)
    assert.match(dark, /font-size="20"/)
    const stations = new Map(network.stations.map(s => [s.id, s]))
    for (const language of languages) {
      const translated = core.layout(network, { ...options, language })
      assert.equal(translated.name, network.names?.[language] ?? network.name)
      for (const label of translated.labels) {
        const station = stations.get(label.station)
        const name = station.names?.[language]?.trim() || station.name
        assert.equal(label.text.join('').replaceAll(/\s/g, ''), name.replaceAll(/\s/g, ''))
      }
    }
    const left = map.stations.reduce((a, b) => a.at[0] <= b.at[0] ? a : b)
    const [x, y] = left.at
    const outside = [x - 5, y]
    let draft = appendStop(map, newLine(map, 'en'), 'en', left.id, left.at)
    draft = appendStop(map, draft, 'en', undefined, outside)
    const before = performance.now()
    const preview = renderMap(core, network, result, options, draft)
    const added = performance.now() - before
    assert.ok(Number.isInteger(preview.preview.level) && preview.preview.level >= 0 && preview.preview.level <= 5)
    assert.equal(preview.preview.compromised, preview.preview.level === 5)
    assert.equal(preview.map.lines.length, map.lines.length + 1)
    assert.equal(preview.map.tracks.length, map.tracks.length + 1)
    assert.deepEqual(preview.map.stations.at(-1).at, outside)
    assert.deepEqual(preview.map.stations.slice(0, -1).map(s => s.at), map.stations.map(s => s.at))
    assert.deepEqual(preview.map.tracks.slice(0, map.tracks.length), map.tracks)
    assert.deepEqual(preview.map.labels.slice(0, map.labels.length), map.labels)
    assert.ok(preview.svg.includes('data-line="' + draft.id + '"'))
    assert.ok(preview.geoSvg.includes('data-line="' + draft.id + '"'))
    t.diagnostic(`${map.stations.length} stations, ${map.labels.length} labels, spread ${spread}, ` +
      `draw ${elapsed.toFixed(1)} ms, add ${added.toFixed(1)} ms`)
}

for (const city of cities) {
  const file = `${city}.json`
  test(file, t => testExample(file, t))
}

test('an unserved station is identified safely and removing it restores the exact drawing', () => {
  const network = load('tiny.json')
  const raw = () => layoutBytes(instance.exports, JSON.stringify(network), defaults.style)
  const original = raw()
  const before = draw(core, network, defaults)
  const index = network.stations.length
  network.stations.push({ id: 'private-id', name: 'private-name', lon: 10, lat: 50 })
  assert.throws(() => draw(core, network, defaults), problem => {
    assert.deepEqual(problem, { code: 'missing_stations', field: `stations[${index}]`, count: 1 })
    return true
  })
  network.stations.pop()
  assert.deepEqual(raw(), original)
  const restored = draw(core, network, defaults)
  assert.equal(restored.spread, defaults.spread)
  assert.equal(restored.svg, before.svg)
  assert.equal(restored.geoSvg, before.geoSvg)
})

test('an invalid paper ratio is reported as a setting error', () => {
  assert.throws(() => draw(core, load('tiny.json'), { ...defaults, target_aspect_ratio: 0 }),
    { code: 'invalid_aspect_ratio', field: '' })
})

test('spread is applied by the core and rendering leaves the original colours intact', () => {
  const network = load('vienna.json')
  const a = draw(core, network, defaults)
  const b = draw(core, network, { ...defaults, spread: 0 })
  assert.notDeepEqual(a.map.stations, b.map.stations)
  assert.deepEqual(a.map.lines.map(l => l.color), network.lines.map(l => l.color))
})

test('sample cities can start from a prepared route', () => {
  // Count the corners that a service takes at the stops it shares.
  const corners = ({ tracks, stations }) => {
    const shared = new Set(stations.filter(s => s.lines.length > 1).map(s => s.at.join()))
    const arms = new Map()
    for (const { points, lines } of tracks) {
      for (const [at, next] of [[points[0], points[1]], [points.at(-1), points.at(-2)]]) {
        const heading = Math.round(Math.atan2(next[1] - at[1], next[0] - at[0]) / (Math.PI / 4)) & 7
        if (shared.has(at.join())) for (const line of lines) {
          const key = `${at.join()} ${line}`
          arms.set(key, [...arms.get(key) ?? [], heading])
        }
      }
    }
    return [...arms.values()].filter(pair => pair.length === 2 && (pair[0] - pair[1] & 7) !== 4).length
  }
  for (const file of readdirSync(new URL('routes/', examples))) {
    const network = load(file)
    const route = JSON.parse(readFileSync(new URL(`routes/${file}`, examples), 'utf8'))
    const [own, prepared] = [undefined, route].map(input => core.layout(network, defaults, input))
    assert.equal(prepared.labels.length, network.stations.length)
    assert.ok(corners(prepared) < corners(own), `${file}: ${corners(prepared)} of ${corners(own)}`)
    // A route for another city and a fixed paper shape both fall back.
    const other = core.layout(load('tiny.json'), defaults, route)
    assert.deepEqual(other, core.layout(load('tiny.json'), defaults))
    const paper = { ...defaults, target_aspect_ratio: paperPresets.square }
    assert.deepEqual(core.layout(network, paper, route), core.layout(network, paper))
  }
})

test('paper presets lay out the map again and set the SVG export dimensions', () => {
  const render = renderer(core, load('vienna.json'))
  const original = render(defaults)
  for (const target_aspect_ratio of [paperPresets.poster, paperPresets.phone, paperPresets.square, paperPresets.landscape]) {
    const result = render({ ...defaults, target_aspect_ratio })
    assert.equal(result.map.aspect.target, target_aspect_ratio)
    assert.notDeepEqual(result.map.stations, original.map.stations)
    const [, , w, h] = result.svg.match(/viewBox="([^"]+)"/)[1].split(' ').map(Number)
    assert.ok(Math.abs(w / h / target_aspect_ratio - 1) <= 0.03)
    assert.ok(Math.abs(w / h - result.map.aspect.actual) < 1e-9)
    const { width, height } = pngSize(Math.round(w), Math.round(h), 2)
    // The image dimensions are whole pixels before the 2x export.
    assert.ok(Math.abs(width - height * result.map.aspect.actual) <= 1 + result.map.aspect.actual)
  }
  assert.equal(render(defaults).svg, original.svg)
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

test('confirming a new station stores its anchor and preview level', () => {
  const draw = renderer(core, load('tiny.json'))
  const options = { ...defaults, target_aspect_ratio: 0.72 }
  const base = draw(options)
  const anchor = base.map.stations.reduce((a, b) => a.at[0] < b.at[0] ? a : b)
  const route = appendStop(base.map, newLine(base.map, 'en'), 'en', anchor.id, anchor.at)
  const draft = appendStop(base.map, route, 'en', undefined, [anchor.at[0] - 3, anchor.at[1]])
  const preview = core.addLine(base.map, draft, options)
  const saved = rememberLine(base.map, preview, draft, preview.level)
  assert.equal(saved.placement.level, preview.level)
  assert.equal(saved.stops[1].anchors[0].station, anchor.id)
  assert.deepEqual(core.render(replayLine(core, base.map, saved, options), options), core.render(preview, options))
})

function savedBranch() {
  const draw = renderer(core, load('vienna.json'))
  const before = { ...defaults, target_aspect_ratio: 0.72 }
  const after = { ...defaults, target_aspect_ratio: 1.78 }
  const first = draw(before)
  const anchor = first.map.stations.reduce((a, b) => a.at[0] < b.at[0] ? a : b)
  const start = appendStop(first.map, newLine(first.map, 'en'), 'en', anchor.id, anchor.at)
  const branch = appendStop(first.map, start, 'en', undefined, [anchor.at[0] - 3, anchor.at[1]])
  const preview = core.addLine(first.map, branch, before)
  return { draw, after, anchor, line: rememberLine(first.map, preview, branch, preview.level) }
}

test('changing paper replays the confirmed stop and keeps its local distance', () => {
  const { draw, after, anchor, line } = savedBranch()
  const result = draw(after, [line])
  const a = result.map.stations.find(s => s.id === anchor.id)
  const b = result.map.stations.find(s => s.id === line.stops[1].id)
  assert.ok(Math.abs(Math.hypot(a.at[0] - b.at[0], a.at[1] - b.at[1]) - 3) < 0.5)
  assert.equal(result.map.aspect.target, 1.78)
})

test('undo after changing paper keeps the accepted paper setting', () => {
  const { draw, after, line } = savedBranch()
  const withBranch = draw(after, [line])
  const undone = draw(after, [line].slice(0, -1))
  assert.equal(undone.map.aspect.target, 1.78)
  assert.equal(undone.map.stations.length + 1, withBranch.map.stations.length)
  assert.ok(!undone.map.lines.some(x => x.id === line.id))
})

test('export uses the replayed drawing and a bounded canvas', () => {
  const { draw, after, line } = savedBranch()
  const result = draw(after, [line])
  const { width, height } = bounds(result.svg)
  const png = pngSize(Math.round(width), Math.round(height), 'fit')
  assert.match(result.svg, new RegExp(`data-line="${line.id}"`))
  assert.ok(Math.abs(png.width / png.height - result.map.aspect.actual) < 0.002)
  assert.ok(width * height < 80_000_000)
})

test('an invalid replay leaves the previous drawing available', () => {
  const { draw, after, line } = savedBranch()
  const before = draw(after)
  const first = line.stops[1].anchors[0]
  const broken = { ...line, stops: [line.stops[0], { ...line.stops[1], anchors: [{ ...first, station: 'missing' }] }] }
  assert.throws(() => draw(after, [broken]), problem => problem.code === 'replay')
  assert.deepEqual(draw(after), before)
})

test('water survives import and uses geographical coordinates in the geographic view', () => {
  for (const city of ['london', 'vienna', 'chengdu']) {
    const network = load(city + '.json')
    assert.ok(network.water.length)
    const options = { ...defaults, target_aspect_ratio: 0.72 }
    const result = draw(core, network, options)
    const geographic = createMorph(network, result.map).frame(0)
    assert.ok(result.map.water.length)
    assert.match(result.svg, /id="water"/)
    assert.match(result.geoSvg, /id="water"/)
    assert.notDeepEqual(geographic.water, result.map.water)
    assert.equal(geographic.water[0].name, network.water[0].name)
  }
})

test('a blocked last exit still draws a line and warns about the compromise', () => {
  const map = core.layout(load('tiny.json'), defaults)
  // With the ordinary pen there is no lighter one to fall back on.
  delete map.ink_scale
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

function referenceRequest(method, input) {
  const api = new WebAssembly.Instance(module).exports
  return { method, input, expected: requestBytes(api, method, input) }
}

function tinyRequests() {
  const network = { ...load('tiny.json'), name: '小站' }
  const layout = referenceRequest('layout', Buffer.from(JSON.stringify({ network, options: defaults })))
  const map = JSON.parse(layout.expected)
  assert.ok(map.stations.length)
  const render = referenceRequest('render', layout.expected)
  assert.match(render.expected.toString(), /^<svg\b/)
  const line = { id: 'new', short: 'N', name: 'New', color: '#009988',
    stops: [{ id: 'h' }, { id: 'new-stop', name: '新站' }] }
  const addLine = referenceRequest('add_line', Buffer.from(JSON.stringify({ map, line, options: defaults })))
  assert.equal(JSON.parse(addLine.expected).lines.at(-1).id, line.id)
  return { layout, render, addLine }
}

test('saved layout, render and add_line bytes survive repeated requests and Wasm memory growth', () => {
  const api = new WebAssembly.Instance(module).exports
  const { layout, render, addLine } = tinyRequests()
  const preview = referenceRequest('render', addLine.expected)
  assert.match(preview.expected.toString(), /data-line="new"/)
  const saved = []
  function run({ method, input, expected }) {
    const result = requestBytes(api, method, input)
    assert.deepEqual(result, expected, method)
    saved.push({ method, result, expected })
  }
  function checkCopies() {
    for (const { method, result, expected } of saved) {
      assert.deepEqual(result, expected, `saved ${method}`)
    }
  }

  for (const request of [layout, render, addLine, preview]) run(request)
  checkCopies()
  const before = api.memory.buffer
  const size = before.byteLength
  api.memory.grow(1)
  assert.notEqual(api.memory.buffer, before)
  assert.ok(api.memory.buffer.byteLength > size)
  checkCopies()
  for (const request of [layout, addLine, preview, layout, render]) run(request)
  checkCopies()
})

test('each malformed request returns a JSON error and the next valid request succeeds', () => {
  const api = new WebAssembly.Instance(module).exports
  const decoder = new TextDecoder('utf-8', { fatal: true })
  const { layout, render, addLine } = tinyRequests()
  const original = requestBytes(api, 'layout', layout.input)
  for (const { method, input, expected } of [layout, render, addLine]) {
    function rejectThenRetry(bad, length = bad.length) {
      const reply = requestBytes(api, method, bad, length)
      const { error } = JSON.parse(decoder.decode(reply))
      assert.match(error, /\S/, method)
      if (length !== bad.length) assert.equal(error, 'Invalid input buffer')
      assert.deepEqual(requestBytes(api, method, input), expected, `retry ${method}`)
    }

    // Truncate a character both at EOF and with the rest of the JSON intact.
    const start = input.indexOf('小站')
    assert.notEqual(start, -1)
    const end = start + Buffer.byteLength('小站')
    const truncated = input.subarray(0, end - 1)
    rejectThenRetry(truncated)
    rejectThenRetry(Buffer.concat([truncated, input.subarray(end)]))
    rejectThenRetry(input, input.length - 1)
    rejectThenRetry(input, input.length + 1)
    const field = { layout: 'network', render: 'stations', add_line: 'line' }[method]
    rejectThenRetry(Buffer.from(JSON.stringify({ ...JSON.parse(input), [field]: false })))
  }
  assert.deepEqual(original, layout.expected)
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

test('split station markers survive rendering and reject ambiguous edits', () => {
  const stations = [{ id: 'hub', name: 'Central', lon: 0, lat: 0 }]
  const lines = []
  for (let i = 0; i < 9; i++) {
    const id = 's' + i
    const angle = 2 * Math.PI * i / 9
    stations.push({ id, name: id, lon: Math.cos(angle) / 100, lat: Math.sin(angle) / 100 })
    lines.push({ id, name: id, color: '#237080', paths: [['hub', id]] })
  }
  const network = { name: 'Star', stations, lines }
  const { map, svg, geoSvg } = draw(core, network, defaults)
  assert.equal(map.station_groups.length, 1)
  const [a, b] = map.station_groups[0]
  assert.equal(map.stations[a].id, 'hub')
  assert.equal(map.stations[b].id, 'hub')
  assert.deepEqual(map.links, [[a, b]])
  assert.equal(map.labels.filter(l => l.station === 'hub').length, 1)
  assert.equal(svg.match(/<desc>(.*?)<\/desc>/)[1].match(/Central/g).length, 1)
  assert.doesNotMatch(geoSvg, /NaN|Infinity/)
  assert.equal(core.render(createMorph(network, map).frame(1), defaults), svg)
  const line = { id: 'extra', name: 'Extra', color: '#004488', short: 'X', stops: [{ id: 'hub' }, { id: 's0' }] }
  assert.throws(() => core.addLine(map, line, defaults), e => e.code === 'split')
  assert.throws(() => replayLine(core, map, line, defaults), e => e.code === 'split')
})

test('split station errors use the selected interface language', () => {
  const hub = { code: 'hub', field: 'Central', directions: 9 }
  const split = { code: 'split', field: '' }
  const words = { en: 'station', zh: '车站', ja: '駅', de: 'Station', fr: 'station', es: 'estación' }
  for (const [locale, word] of Object.entries(words)) {
    assert.match(explain(hub, locale), new RegExp(word, 'i'))
    if (locale !== 'en') assert.notEqual(explain(split, locale), explain(split, 'en'), locale)
  }
})

test('midline numbers can be disabled without changing the map', () => {
  const input = readFileSync(new URL('london.json', examples), 'utf8')
  const map = JSON.parse(layoutBytes(instance.exports, input, 'schematic').toString())
  const enabled = core.render(map, defaults)
  assert.match(enabled, /<g id="wayfinding">/)
  assert.equal(enabled, core.render(map, { ...defaults, midline_badges: true }))
  const original = core.render(map, { ...defaults, midline_badges: false })
  assert.doesNotMatch(original, /<g id="wayfinding">/)
  assert.equal(checksum(Buffer.from(original)), '32981ea858a7af95')
})

test('schematic preview and saved option switch the stop and the key together', () => {
  const network = {
    name: 'Line',
    stations: ['a', 'b', 'c'].map((id, lon) => ({ id, name: id, lon, lat: 0 })),
    lines: [{ id: '1', name: '1', color: '#004488', paths: [['a', 'b', 'c']] }],
  }
  const preview = renderer(core, network)
  const dots = preview(defaults)
  assert.match(dots.svg, /data-station="b"><circle/)
  assert.doesNotMatch(dots.svg, /class="tick"/)
  assert.equal(dots.map.stop_marker ?? 'dot', 'dot')
  const ticks = preview({ ...defaults, dark: true, stop_marker: 'tick' })
  assert.match(ticks.svg, /data-station="b"><path class="tick"/)
  assert.match(ticks.geoSvg, /data-station="b"><path class="tick"/)
  assert.equal(ticks.map.stop_marker, 'tick')
  assert.match(core.render(ticks.map), /class="tick"/)
  assert.doesNotMatch(core.render(ticks.map, defaults), /class="tick"/)
  assert.match(core.render(dots.map, { ...defaults, stop_marker: 'tick' }), /class="tick"/)
  assert.equal(preview({ ...defaults, stop_marker: undefined }).svg, dots.svg)
})
