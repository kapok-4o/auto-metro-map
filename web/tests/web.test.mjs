import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { bounds, fit, fromGrid, gesture, pan, projection, reframe, toGrid, zoomAt } from '../src/view.ts'
import { parseNetwork } from '../src/network.ts'
import { chooseLocale, languageName, stationLanguages } from '../src/language.ts'
import { pngOptions, pngSize } from '../src/export.ts'
import { newLine, appendStop, stationName } from '../src/editor.ts'
import { advance, camera, transition } from '../src/transition.ts'
import { copy, explain } from '../src/copy.ts'

const examples = new URL('../../examples/', import.meta.url)
const tiny = () => JSON.parse(readFileSync(new URL('tiny.json', examples)))

test('the paper shortfall shows both width-to-height ratios', () => {
  assert.match(copy.en.paperFit(0.72, 1.077), /Requested 0\.72:1\. Actual 1\.08:1/)
  assert.match(copy.zh.paperFit(0.72, 1.077), /目标 0\.72∶1，实际 1\.08∶1/)
})

test('pan and zoom keep the selected map point under the cursor', () => {
  const view = pan(fit, 10, -5)
  const cursor = { x: 35, y: 20 }
  const next = zoomAt(view, cursor, 2)
  assert.deepEqual(next, { x: -15, y: -30, zoom: 2 })
  assert.deepEqual(zoomAt(next, cursor, 0.5), view)
  assert.equal(zoomAt(fit, cursor, 0).zoom, 0.25)
  assert.equal(zoomAt(fit, cursor, 1000).zoom, 16)
  assert.deepEqual(fit, { x: 0, y: 0, zoom: 1 })
})

test('pinch follows both the moving midpoint and the change of span', () => {
  const before = [{ x: 0, y: 0 }, { x: 20, y: 0 }]
  const after = [{ x: 10, y: -2 }, { x: 50, y: -2 }]
  assert.deepEqual(gesture(fit, before, after), { x: 10, y: -2, zoom: 2 })
  assert.deepEqual(gesture(fit, before.slice(0, 1), after.slice(0, 1)), pan(fit, 10, -2))
  assert.deepEqual(gesture(fit, [fit, fit], [fit, fit]), fit)
  assert.deepEqual(gesture(fit, before, []), fit)
})

test('the first supported browser language wins independently of station names', () => {
  assert.equal(chooseLocale(['fr', 'zh-Hant-TW', 'en-US']), 'fr')
  assert.equal(chooseLocale(['it', 'zh-Hant-TW', 'en-US']), 'zh')
  assert.equal(chooseLocale(['en-GB', 'zh']), 'en')
  assert.equal(chooseLocale([]), 'en')
  assert.equal(chooseLocale(['ja']), 'ja')
  assert.equal(chooseLocale(['it-IT', 'de_AT', 'fr']), 'de')
  assert.equal(chooseLocale(['ES-419', 'ja-JP']), 'es')
  assert.equal(chooseLocale(['constructor', 'japanese', 'pt-BR']), 'en')
  assert.equal(languageName('not a code', 'zh'), 'not a code')
  assert.deepEqual(stationLanguages([{ names: { ja: '駅' } }, {}, { names: { ja: '駅', en: 'Station' } }]), ['en', 'ja'])
})

test('all examples pass validation, including optional fields and a UTF-8 BOM', () => {
  for (const file of readdirSync(examples).filter(file => file.endsWith('.json'))) {
    const text = readFileSync(new URL(file, examples), 'utf8')
    const network = parseNetwork('\ufeff' + text)
    assert.equal(network.stations.length, JSON.parse(text).stations.length)
    assert.deepEqual(network.names, JSON.parse(text).names)
    assert.ok(network.lines.length)
  }
})

test('bad fields are reported with their path in every language', () => {
  for (const [field, code, change] of [
    ['stations', 'list', n => { n.stations = null }],
    ['stations[1].id', 'duplicate', n => { n.stations[1].id = n.stations[0].id }],
    ['lines[1].id', 'duplicate', n => { n.lines[1].id = n.lines[0].id }],
    ['names.local', 'string', n => { n.names = { local: false } }],
    ['stations[0].names.en', 'string', n => { n.stations[0].names = { en: false } }],
    ['stations[0].lat', 'coordinate', n => { n.stations[0].lat = 91 }],
    ['stations[0].name', 'string', n => { n.stations[0].name = '\ud800' }],
    ['lines[0].paths[0][0]', 'unknown', n => { n.lines[0].paths[0][0] = 'missing' }],
    ['lines[0].mode', 'mode', n => { n.lines[0].mode = 'car' }],
    ['lines[0].color', 'color', n => { n.lines[0].color = 'url(invalid)' }],
    ['links[0]', 'pair', n => { n.links = [[]] }],
    ['links[0][0]', 'unknown', n => { n.links = [['missing', 'missing']] }],
  ]) {
    const network = tiny()
    change(network)
    assert.throws(() => parseNetwork(JSON.stringify(network)), { code, field })
    for (const locale of Object.keys(copy)) assert.ok(explain({ code, field }, locale).includes(field))
  }
})

test('malformed JSON and networks with no real hop are rejected', () => {
  assert.throws(() => parseNetwork('{'), { code: 'json' })
  const n = tiny()
  n.lines = [{ ...n.lines[0], paths: [[n.stations[0].id, n.stations[0].id]] }]
  assert.throws(() => parseNetwork(JSON.stringify(n)), { code: 'empty' })
})

function rgb(hex) {
  return [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16))
}

function luminance(hex) {
  const [r, g, b] = rgb(hex).map(channel => {
    const value = channel / 255
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

function contrast(a, b) {
  const x = luminance(a)
  const y = luminance(b)
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
}

test('text, controls and focus colours stay legible in both themes', () => {
  const css = readFileSync(new URL('../src/styles.css', import.meta.url), 'utf8')
  const themes = [...css.matchAll(/\.app(?:\[data-dark="true"\])? \{([^}]+)\}/g)].filter(m => m[1].includes('--paper:'))
  assert.equal(themes.length, 2)
  for (const [, block] of themes) {
    const theme = Object.fromEntries([...block.matchAll(/--([\w-]+): #([0-9a-f]+);/g)].map(([, key, hex]) =>
      [key, '#' + (hex.length === 3 ? hex.replace(/./g, '$&$&') : hex)]))
    for (const background of ['paper', 'panel', 'hover']) {
      for (const color of ['ink', 'muted', 'accent']) {
        assert.ok(contrast(theme[color], theme[background]) >= 4.5, color + ' over ' + background)
      }
    }
    assert.ok(contrast(theme['on-accent'], theme.accent) >= 4.5)
    assert.ok(contrast(theme.error, theme.paper) >= 4.5)
    assert.ok(contrast(theme.border, theme.panel) >= 3)
    assert.ok(contrast(theme.border, theme.paper) >= 3)
  }
})

test('PNG resolution depends on the full image, with bounded allocation', () => {
  for (const scale of [1, 2, 3]) {
    assert.deepEqual(pngSize(1319, 1182, scale), { width: 1319 * scale, height: 1182 * scale })
  }
  assert.throws(() => pngSize(0, 0, 1), RangeError)
  assert.throws(() => pngSize(5000, 5000, 2), RangeError)
  assert.throws(() => pngSize(6000, 30, 3), RangeError)
})

test('export offers only possible PNG scales and fits large drawings', () => {
  const large = '<svg viewBox="0 0 9889 12568">'
  assert.deepEqual(pngOptions(large), [])
  const fitted = pngSize(9889, 12568, 'fit')
  assert.ok(fitted.width * fitted.height <= 80_000_000)
  assert.ok(Math.abs(fitted.width / fitted.height - 9889 / 12568) < 1 / fitted.height)
  assert.deepEqual(pngOptions('<svg viewBox="0 0 5000 4500">'), [1])
})

test('import validates river coordinates and preserves multilingual areas', () => {
  const data = tiny()
  data.water = [
    { kind: 'river', name: 'River', points: [[0, 0], [1, 2]], width_m: 38 },
    { kind: 'area', name: 'Lake', names: { fr: 'Lac' }, rings: [[[0, 0], [0, 1], [1, 1], [0, 0]]] },
  ]
  const network = parseNetwork(JSON.stringify(data))
  assert.deepEqual(JSON.parse(JSON.stringify(network.water)), data.water)
  for (const [field, code, change] of [
    ['water[0].points[1][1]', 'coordinate', w => { w[0].points[1][1] = 91 }],
    ['water[0].width_m', 'water', w => { w[0].width_m = -1 }],
    ['water[1].rings[0]', 'water', w => { w[1].rings[0] = [[0, 0]] }],
  ]) {
    const wrong = structuredClone(data)
    change(wrong.water)
    assert.throws(() => parseNetwork(JSON.stringify(wrong)), err => err.field === field && err.code === code)
  }
})

test('syntax errors include a location when available and do not echo the file', () => {
  assert.throws(() => parseNetwork('{"name":"private",\n"lines":[]}+'), problem => {
    assert.equal(problem.code, 'json')
    if (problem.field) assert.equal(problem.field, '2:12')
    assert.doesNotMatch(explain(problem, 'en'), /private/)
    return true
  })
})

test('clicks account for a negative SVG origin, letterboxing, pan and pinch', () => {
  const box = bounds('<svg viewBox="-120 -80 400 200">')
  assert.deepEqual(toGrid(fit, projection(box, 320, 640, fit)), [2, 0.5])
  const mapping = projection(box, 800, 200, { x: 50, y: -30, zoom: 2 })
  assert.deepEqual(toGrid({ x: -110, y: -70 }, mapping), [0, 0])
  assert.deepEqual(toGrid({ x: 130, y: 10 }, mapping), [3, 1])
})

test('a localized SVG round-trips clicks, guides and a fixed view box', () => {
  const a = bounds('<svg viewBox="-100 -80 400 200" data-origin="400000 -900000" data-cell="40">')
  const b = bounds('<svg viewBox="-100 -80 400 200" data-origin="400004 -899997" data-cell="80">')
  const transform = projection(a, 800, 600, { x: 21, y: -38, zoom: 2 })
  const point = [400003, -900002.25]
  assert.deepEqual(toGrid(fromGrid(point, transform), transform), point)
  const fixed = projection(reframe(a, b), 800, 600, { x: 21, y: -38, zoom: 2 })
  assert.deepEqual(fromGrid(point, fixed), fromGrid(point, transform))
})

test('a draft has stable ids and can close a ring without duplicating adjacent stops', () => {
  const map = {
    lines: [{ id: 'N1' }, { short: 'N2' }],
    stations: [{ id: 'N3-1' }],
    labels: [{ station: 'N3-1', text: ['Old', 'Town'] }],
  }
  const a = newLine(map, 'zh')
  assert.equal(a.id, 'N3')
  const b = appendStop(map, a, 'zh', 'N3-1', [8, 8])
  assert.equal(appendStop(map, b, 'zh', 'N3-1', [2, 2]), b)
  const c = appendStop(map, b, 'zh', undefined, [2, 2])
  const d = appendStop(map, c, 'zh', undefined, [-1, 1])
  const e = appendStop(map, d, 'zh', 'N3-1', [8, 8])
  assert.deepEqual(e.stops.map(s => s.id), ['N3-1', 'N3-2', 'N3-3', 'N3-1'])
  assert.deepEqual(e.stops[1].at, [2, 2])
  assert.deepEqual(c.stops, d.stops.slice(0, -1))
  assert.deepEqual(a.stops, [])
  assert.equal(stationName(map, 'N3-1', ''), 'Old Town')
  assert.equal(stationName(map, 'unlabelled', 'West'), 'West')
})

test('the camera holds still at each end and motion can reverse or stop immediately', () => {
  const a = bounds('<svg viewBox="-100 -50 300 100">')
  const b = bounds('<svg viewBox="100 -100 200 400">')
  assert.deepEqual(camera(a, b, 0.1), a)
  assert.deepEqual(camera(a, b, 0.9), b)
  assert.deepEqual(camera(a, b, 0.5), { x: 0, y: -75, width: 250, height: 250 })
  const progress = advance(0, 1, 425, false)
  assert.equal(progress, 0.5)
  assert.equal(advance(progress, 0, 425, false), 0)
  assert.equal(advance(1, 0, 1, true), 0)
  assert.equal(advance(0, 1, 1, true), 1)
})

test('a reduced motion preference shows the target SVG without requesting animation frames', () => {
  globalThis.window = { matchMedia: query => ({ matches: query === '(prefers-reduced-motion: reduce)' }) }
  try {
    const canvas = { hidden: false, getContext: () => ({}) }
    const progress = { current: 0.25 }
    const endpoints = []
    transition(canvas, {}, {}, progress, 0, geo => { endpoints.push(geo); return { style: {} } })
    assert.deepEqual(endpoints, [true])
    assert.equal(canvas.hidden, true)
    assert.equal(progress.current, 0)
  } finally {
    delete globalThis.window
  }
})
