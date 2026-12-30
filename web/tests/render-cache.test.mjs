import { test } from 'node:test'
import assert from 'node:assert/strict'
import { defaults, paperPresets, renderer } from '../src/engine.ts'
import { createMorph } from '../src/morph/index.ts'

function freeze(value) {
  if (value && typeof value === 'object') {
    Object.values(value).forEach(freeze)
    Object.freeze(value)
  }
  return value
}

const network = freeze({
  name: 'Harbour',
  stations: [
    { id: 'a', name: 'Pier', names: { fr: 'Quai', zh: '码头' }, lon: 121.1, lat: 31.1 },
    { id: 'b', name: 'Park', names: { fr: 'Parc', zh: '公园' }, lon: 121.2, lat: 31.2 },
    { id: 'c', name: 'Hill', names: { fr: 'Colline', zh: '山顶' }, lon: 121.3, lat: 31.1 },
  ],
  lines: [{ id: 'blue', name: 'Blue', short: 'B', color: '#0066cc', paths: [['a', 'b', 'c']] }],
})

function drawing(source, { language, spread, text_size, target_aspect_ratio, style, bilingual }) {
  const step = 10 * spread * (target_aspect_ratio ?? 1)
  const stations = source.stations.map(({ id }, i) => ({ id, at: [i * step, 0], lines: [0] }))
  const labels = source.stations.map(({ id, name, names }, i) => {
    const title = names[language] ?? name
    const text = bilingual ? [title, name] : [title]
    return { station: id, text, at: [i * step, text_size], angle: 0, anchor: 'middle' }
  })
  return freeze({
    name: source.name, attribution: '', style, stations, labels,
    lines: source.lines.map(({ id, name, short, color }) => ({ id, name, short, color, mode: 'metro' })),
    tracks: stations.slice(1).map((s, i) => ({ points: [stations[i].at, s.at], lines: [0] })),
  })
}

function countingEngine() {
  const calls = []
  const record = (...args) => calls.push(structuredClone(args))
  return {
    calls,
    layout(source, options) {
      record('layout', source, options)
      if (this.failure) throw this.failure
      return drawing(source, options)
    },
    addLine(map, line, options) {
      record('addLine', map, line, options)
      const { stops, ...service } = line
      const [start, end] = stops
      const next = structuredClone(map)
      const index = next.lines.length
      const from = next.stations.find(s => s.id === start.id)
      next.lines.push({ ...service, mode: 'metro' })
      from.lines.push(index)
      next.stations.push({ id: end.id, at: end.at, lines: [index] })
      next.tracks.push({ points: [from.at, end.at], lines: [index] })
      return freeze({ ...next, level: 0, compromised: false, blockages: [] })
    },
    render(map, options) {
      record('render', map, options)
      return JSON.stringify([options.dark, map])
    },
  }
}

function session() {
  const engine = countingEngine()
  const render = renderer(engine, network)
  function check(options, { layout = false, lines = [] } = {}) {
    freeze(options)
    freeze(lines)
    const result = render(options, lines)
    const fresh = renderer(countingEngine(), network)(options, lines)

    const expected = []
    if (layout) expected.push(['layout', network, options])
    if (lines.length) expected.push(['addLine', drawing(network, options), lines[0], options])
    const geo = createMorph(network, fresh.map).frame(0)
    expected.push(['render', fresh.map, options], ['render', geo, options])
    assert.deepEqual(engine.calls.splice(0), expected, `Unexpected calls for ${JSON.stringify(options)}`)
    assert.deepEqual(result, fresh)
    assert.equal(result.svg, JSON.stringify([options.dark, fresh.map]))
    assert.equal(result.geoSvg, JSON.stringify([options.dark, geo]))
    return result
  }
  return { check, engine, render }
}

test('switching themes redraws both views with a single layout', () => {
  const { check } = session()
  const light = { ...defaults, dark: false }
  const first = check(light, { layout: true })
  const second = check({ ...light, dark: true })
  assert.notEqual(first.svg, first.geoSvg)
  assert.notEqual(second.svg, first.svg)
  assert.notEqual(second.geoSvg, first.geoSvg)
  assert.deepEqual(check({ ...light }), first)
})

test('each change to language or geometry lays out exactly once, even with repeated values', () => {
  const { check } = session()
  let options = { ...defaults, bilingual: false }
  let previous = check(options, { layout: true })
  for (const change of [
    { language: 'fr' },
    { language: 'zh' },
    { spread: 0.8 },
    { text_size: 0.4 },
    { target_aspect_ratio: paperPresets.poster },
    { target_aspect_ratio: paperPresets.landscape },
    { style: 'classic' },
    { bilingual: true },
    { bilingual: false },
  ]) {
    options = { ...options, ...change }
    const current = check(options, { layout: true })
    assert.notDeepEqual(current.map, previous.map)
    assert.deepEqual(check({ ...options }), current)
    previous = current
  }
})

test('a failed layout leaves the previous drawing and its options reusable', () => {
  const { check, engine, render } = session()
  const original = { ...defaults, language: 'zh', bilingual: false }
  const first = check(original, { layout: true })
  const changed = freeze({
    ...original, spread: 0.9, text_size: 0.4, target_aspect_ratio: paperPresets.phone,
    style: 'classic', bilingual: true,
  })
  engine.failure = { code: 'no_layout', field: '' }
  assert.throws(() => render(changed), engine.failure)
  assert.deepEqual(engine.calls.splice(0), [['layout', network, changed]])
  engine.failure = undefined
  assert.deepEqual(check({ ...original }), first)
  check(changed, { layout: true })
})

test('clearing a line preview restores both views without laying out or replaying the line', () => {
  const { check } = session()
  const options = { ...defaults, language: 'zh', dark: true }
  const base = check(options, { layout: true })
  const branch = {
    id: 'red', name: 'Red', short: 'R', color: '#cc3300',
    stops: [{ id: 'a' }, { id: 'd', name: 'Beach', at: [0, 4] }],
  }
  const preview = check(options, { lines: [branch] })
  assert.equal(preview.map.lines.at(-1).id, branch.id)
  assert.notEqual(preview.svg, base.svg)
  assert.notEqual(preview.geoSvg, base.geoSvg)
  assert.deepEqual(check(options, { lines: [] }), base)
})
