import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { after, beforeEach, test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { firstUnservedStation, parseNetwork } from '../src/network.ts'

const fixture = new URL('../../examples/tiny.json', import.meta.url)
const original = readFileSync(fixture)
const tinyText = original.toString('utf8')
const tiny = JSON.parse(tinyText)
after(() => assert.deepEqual(readFileSync(fixture), original))

// Use a built example (or a standalone build in target/contract) for the whole batch.
const executable = process.platform === 'win32' ? 'draw.exe' : 'draw'
const draw = ['debug/examples', 'release/examples', 'contract']
  .map(dir => fileURLToPath(new URL(`../../target/${dir}/${executable}`, import.meta.url)))
  .find(bin => spawnSync(bin, ['--help'], { encoding: 'utf8', timeout: 10000 }).stdout?.includes('--check'))
assert.ok(draw, 'Build the draw example with --check support before running these tests')

const seed = 0x5eed_0010
// Filtering to a single test must reproduce the same inputs.
let state
beforeEach(() => { state = seed })
function index(length) {
  state = (Math.imul(1664525, state) + 1013904223) >>> 0
  return Math.floor(state / 2 ** 32 * length)
}
const pick = values => values[index(values.length)]

// Start each mutation with the smallest valid slice of tiny: one hop on one line.
function hop() {
  const line = pick(tiny.lines)
  const path = pick(line.paths)
  const start = index(path.length - 1)
  const ids = path.slice(start, start + 2)
  return {
    name: tiny.name,
    stations: ids.map(id => ({ ...tiny.stations.find(s => s.id === id) })),
    lines: [{ ...line, paths: [ids] }],
  }
}

function check(input, verify) {
  const text = typeof input === 'string' ? input : JSON.stringify(input)
  try {
    const result = spawnSync(draw, ['--check', '--json', '-'], { input: text, encoding: 'utf8', timeout: 10000 })
    if (result.error) throw result.error
    assert.ok(result.status === 0 || result.status === 1, result.stderr)
    const { ok, errors } = JSON.parse(result.stdout)
    assert.ok(Array.isArray(errors))
    assert.equal(ok, errors.length === 0)
    assert.equal(result.status, ok ? 0 : 1)
    verify(text, errors)
  } catch (cause) {
    throw new Error(`seed=0x${seed.toString(16)}\n${text}`, { cause })
  }
}

function compare(input, field, code) {
  check(input, (text, errors) => {
    if (field === undefined) {
      assert.equal(firstUnservedStation(parseNetwork(text)), '')
      assert.deepEqual(errors, [])
      return
    }

    assert.throws(() => parseNetwork(text), { field, code })
    // Each negative case has a single fault. Do not discard extra diagnostics.
    assert.equal(errors.length, 1)
    const [error] = errors
    if (code === 'json') {
      assert.equal(error.kind, 'syntax')
      assert.equal(`${error.line}:${error.column}`, field)
      return
    }
    const path = field === 'JSON' ? '$' : code === 'empty' ? 'lines' : field
    assert.equal(error.path, path)
    if (error.kind === 'semantic') assert.equal(error.code, code)
    else assert.equal(error.kind, 'type')
  })
}

test('both readers accept tiny with and without a UTF-8 BOM', () => {
  compare(tinyText)
  compare('\ufeff' + tinyText)
})

test('the heading can omit either title or data date', () => {
  const n = hop()
  delete n.name
  compare(n)
  n.data_date = '2026-09-18'
  compare(n)
  assert.equal(parseNetwork(JSON.stringify(n)).data_date, n.data_date)
})

test('wrong types and missing fields identify the same object, item or property', () => {
  compare('[]', 'JSON', 'object')
  for (const [field, code, change] of [
    ['name', 'string', n => { n.name = false }],
    ['data_date', 'string', n => { n.data_date = false }],
    ['attribution', 'string', n => { n.attribution = false }],
    ['names', 'object', n => { n.names = [] }],
    ['names.local', 'string', n => { n.names = { local: null } }],
    ['stations', 'list', n => { n.stations = {} }],
    ['stations[1]', 'object', n => { n.stations[1] = null }],
    ['stations[0].id', 'string', n => { n.stations[0].id = pick([1, false, {}]) }],
    ['stations[1].lat', 'coordinate', n => { n.stations[1].lat = '90' }],
    ['stations[0].names.ja', 'string', n => { n.stations[0].names = { ja: [] } }],
    ['lines', 'list', n => { n.lines = false }],
    ['lines[0].name', 'string', n => { delete n.lines[0].name }],
    ['lines[0].short', 'string', n => { n.lines[0].short = 2 }],
    ['lines[0].color', 'string', n => { n.lines[0].color = null }],
    ['lines[0].mode', 'mode', n => { n.lines[0].mode = {} }],
    ['lines[0].paths[0]', 'list', n => { n.lines[0].paths[0] = 'ab' }],
    ['lines[0].paths[0][1]', 'string', n => { n.lines[0].paths[0][1] = true }],
    ['links[0]', 'pair', n => { n.links = [[n.stations[0].id]] }],
    ['links[0][1]', 'string', n => { n.links = [[n.stations[0].id, 42]] }],
    ['water', 'list', n => { n.water = null }],
  ]) {
    const n = hop()
    change(n)
    compare(n, field, code)
  }
})

test('six hex digits and all service modes have one-character counterexamples', () => {
  const n = hop()
  const line = n.lines[0]
  for (const mode of ['metro', 'rail', 'tram', 'monorail']) {
    line.mode = mode
    compare(n)
    line.mode += 's'
    compare(n, 'lines[0].mode', 'mode')
    const i = index(mode.length)
    line.mode = mode.slice(0, i) + mode[i].toUpperCase() + mode.slice(i + 1)
    compare(n, 'lines[0].mode', 'mode')
  }
  delete line.mode
  const hex = '0123456789abcdefABCDEF'
  const randomColor = () => '#' + Array.from({ length: 6 }, () => pick(hex)).join('')
  for (const color of ['#000000', '#FFFFFF', '#aB09cD', randomColor(), randomColor()]) {
    line.color = color
    compare(n)
    for (const bad of [color.slice(1), color.slice(0, -1), color.slice(0, -1) + 'g', color + '0']) {
      line.color = bad
      compare(n, 'lines[0].color', 'color')
    }
  }
})

test('IDs are nonblank and unique within their own table', () => {
  const n = hop()
  n.lines[0].id = n.stations[0].id
  compare(n)
  n.lines.push({ ...n.lines[0] })
  compare(n, 'lines[1].id', 'duplicate')
  n.lines.pop()
  n.stations.push({ ...n.stations[0] })
  compare(n, 'stations[2].id', 'duplicate')
  for (const blank of ['', '\t', '\u3000', '\ufeff']) {
    n.stations[2].id = blank
    compare(n, 'stations[2].id', 'string')
  }
  n.stations.pop()
  n.lines[0].id = '\u0085'
  compare(n)
  n.lines[0].id = '\ufeff'
  compare(n, 'lines[0].id', 'string')
})

test('non-Latin IDs resolve in paths and walking links, down to one character', () => {
  for (const id of ['東京', 'محطة', 'केंद्र', '🚇']) {
    const n = hop()
    n.stations[1].id = id
    const path = [id, n.stations[0].id, id]
    n.lines[0].paths = [path]
    n.links = [[path[1], id]]
    compare(n)
    n.links[0][1] += '駅'
    compare(n, 'links[0][1]', 'unknown')
    n.links[0][1] = id
    path[2] += '駅'
    compare(n, 'lines[0].paths[0][2]', 'unknown')
  }
})

test('serving all stops without a distinct hop is still empty', () => {
  const n = hop()
  const [a, b] = n.lines[0].paths[0]
  n.lines[0].paths = [[a, b], [b]]
  compare(n)
  n.lines[0].paths[0][1] = a
  compare(n, '', 'empty')
})

test('station, river and area coordinates include both endpoints', () => {
  for (const sign of [-1, 1]) {
    for (const [axis, key, limit] of [[0, 'lon', 180], [1, 'lat', 90]]) {
      const n = hop()
      n.stations[1][key] = sign * limit
      compare(n)
      n.stations[1][key] += sign
      compare(n, `stations[1].${key}`, 'coordinate')

      for (const kind of ['river', 'area']) {
        const point = [index(361) - 180, index(181) - 90]
        point[axis] = sign * limit
        const river = kind === 'river'
        const geometry = river ? { points: [[1, 2], point] } : { rings: [[[1, 2], [2, 3], point]] }
        const field = river ? 'water[0].points[1]' : 'water[0].rings[0][2]'
        const network = hop()
        network.water = [{ kind, name: '水', ...geometry }]
        compare(network)
        point[axis] += sign
        compare(network, `${field}[${axis}]`, 'coordinate')
        point[axis] = String(sign * limit)
        compare(network, `${field}[${axis}]`, 'coordinate')
      }
    }
  }
})

test('water requires coordinate pairs, enough points and positive river width', () => {
  const n = hop()
  const river = { kind: 'river', name: '川', points: [[0, 0], [1, 1]], width_m: 1 }
  n.water = [river]
  compare(n)
  for (const width of [0, -1, '1']) {
    river.width_m = width
    compare(n, 'water[0].width_m', 'water')
  }
  delete river.width_m
  river.points[1].push(2)
  compare(n, 'water[0].points[1]', 'water')
  river.points.pop()
  compare(n, 'water[0].points', 'water')
  n.water = [{ kind: 'area', name: '湖', rings: [[[0, 0], [1, 1]]] }]
  compare(n, 'water[0].rings[0]', 'water')
  n.water[0].rings = []
  compare(n, 'water[0].rings', 'water')
  n.water[0].kind = 'areas'
  compare(n, 'water[0].kind', 'water')
})

test('unknown metadata does not change validation of translated text', () => {
  const n = hop()
  n.names = { local: '地下鉄', ar: 'مترو' }
  n.stations[0].name = '南站 🚉'
  n.stations[0].names = { hi: 'दक्षिण', ja: '南駅' }
  n.lines[0].name = 'Кольцевая'
  n.water = [{ kind: 'river', name: '江', names: { ko: '강' }, points: [[0, 0], [1, 2]] }]
  compare(n)
  for (const object of [n, n.stations[0], n.lines[0], n.water[0]]) {
    object['备注'] = { stations: null, lines: [{ color: false }], nested: [index(100), '🛤️'] }
    compare(n)
    delete object['备注']
  }
  n.water[0].names.ko += '\uffff'
  compare(n, 'water[0].names.ko', 'string')
})

test('escape mutations reach both JSON decoders verbatim', () => {
  const text = JSON.stringify(hop())
  const raw = escape => text.replace(tiny.name, escape)
  compare(raw('\\n'))
  compare(raw('\\q'), '1:11', 'json')
  compare(raw('\\u4e00'))
  compare(raw('\\u4e0x'), '1:15', 'json')
  compare(raw('\\u0009'))
  compare(raw('\\u0008'), 'name', 'string')
  compare(raw('\\ud83d\\ude87'))
  compare(raw('\\ud83d\\ude8x'), '1:21', 'json')
  // JS decodes an unpaired surrogate before rejecting the field. Serde rejects it while decoding.
  check(raw('\\udc00'), (text, errors) => {
    assert.throws(() => parseNetwork(text), { code: 'string', field: 'name' })
    assert.deepEqual(errors, [{ kind: 'syntax', line: 1, column: 15 }])
  })
})

test('only semantic preflight rejects an orphan, even with a walking link', () => {
  const n = hop()
  const station = tiny.stations.find(s => !n.stations.some(other => s.id === other.id))
  n.stations.push(station)
  function orphan(text, errors) {
    assert.equal(firstUnservedStation(parseNetwork(text)), 'stations[2]')
    assert.deepEqual(errors, [{ kind: 'semantic', code: 'orphan', path: 'stations[2].id' }])
  }
  check(n, orphan)
  n.links = [[n.stations[0].id, station.id]]
  check(n, orphan)
  n.lines[0].paths.push([station.id])
  compare(n)
})
