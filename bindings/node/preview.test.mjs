import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join } from 'node:path'
import { after, before, test } from 'node:test'
import { fileURLToPath, pathToFileURL } from 'node:url'

const target = fileURLToPath(new URL('../../target/', import.meta.url))
const tiny = JSON.parse(readFileSync(new URL('../../examples/tiny.json', import.meta.url)))
let dir, api, wasm

before(async () => {
  mkdirSync(target, { recursive: true })
  dir = mkdtempSync(join(target, 'node-preview-'))
  const [archive] = JSON.parse(execFileSync('npm', [
    'pack', '--offline', '--json', '--pack-destination', dir,
  ], { cwd: new URL('./', import.meta.url), encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] }))
  execFileSync('npm', [
    'install', '--offline', '--ignore-scripts', '--no-audit', '--no-fund',
    '--cache', join(dir, 'cache'), '--prefix', dir, join(dir, archive.filename),
  ], { cwd: dir })
  const entry = createRequire(join(dir, 'package.json')).resolve('auto-metro-map')
  assert.equal(entry, join(dir, 'node_modules/auto-metro-map/index.mjs'))
  api = await import(pathToFileURL(entry))
  const binary = readFileSync(new URL('./dist/metro.wasm', pathToFileURL(entry)))
  wasm = new WebAssembly.Instance(new WebAssembly.Module(binary)).exports
})

after(() => {
  if (dir) rmSync(dir, { recursive: true, force: true })
})

function direct(map, line, options = {}) {
  const input = Buffer.from(JSON.stringify({ map, line, options }))
  const ptr = wasm.alloc(input.length)
  input.copy(Buffer.from(wasm.memory.buffer, ptr, input.length))
  const start = wasm.add_line(ptr, input.length)
  return JSON.parse(Buffer.from(wasm.memory.buffer, start, wasm.result_len()).toString())
}

const branch = { id: 'N', name: 'Branch', short: 'N', color: '#cc9944' }
const base = {
  name: 'Test', attribution: '',
  lines: [{ id: 'old', name: 'Old', short: 'O', color: '#111111', mode: 'metro' }],
  stations: [{ id: 'a', at: [0, 0], lines: [0] }, { id: 'b', at: [8, 0], lines: [0] }],
  tracks: [], labels: [], links: [],
}

function comparePreview(map, line, options) {
  const before = JSON.stringify(map)
  const { level, compromised, blockages, pending_label_tiers = [], ...drawing } = direct(map, line, options)
  const preview = api.previewLine(map, line, options)
  assert.equal(JSON.stringify(map), before)
  assert.deepEqual(preview, { map: drawing, level, compromised, blockages, pending_label_tiers })
  return preview
}

test('installed preview matches Wasm for existing, automatic and pinned stops', () => {
  const options = { label_scales: [0.8, 1.3, 1.6] }
  const map = api.layout(tiny, options)
  const [x, y] = map.stations.find(s => s.id === 'a').at
  const line = { ...branch, stops: [
    { id: 'a' }, { id: 'mid', name: '中站' }, { id: 'end', name: '北站', at: [x, y - 8] },
  ] }
  const preview = comparePreview(map, line, options)
  assert.equal(preview.compromised, false)
  // Becoming a transfer no longer changes the size of a name.
  assert.deepEqual(preview.pending_label_tiers, [])
  assert.deepEqual(preview.map.stations.find(s => s.id === 'end').at, line.stops[2].at)
  assert.ok(preview.map.stations.some(s => s.id === 'mid'))
  assert.match(api.render(preview.map), /data-line="N"/)
})

test('a blocked but visible route returns its map and the obstructed interval', () => {
  // Occupy every forward exit from a.
  const tracks = [-1, 0, 1].map(y => ({ points: [[0, 0], [1, y]], lines: [0] }))
  const preview = comparePreview({ ...base, tracks }, { ...branch, stops: [{ id: 'a' }, { id: 'b' }] })
  assert.equal(preview.level, 5)
  assert.equal(preview.compromised, true)
  assert.ok(preview.blockages.some(b => b.from === 0 && b.to === 1 && b.obstacle.length > 0))
  assert.deepEqual(preview.pending_label_tiers, [])
})

test('invisible hops and bad input retain distinct Wasm details across retries', () => {
  // The end of a–b rounds to the same SVG position as its start.
  const map = { ...base, stations: [
    base.stations[0], { id: 'b', at: [0.0001, 0], lines: [0] }, { id: 'c', at: [-4, 0], lines: [0] },
  ] }
  const before = JSON.stringify(map)
  function failure(stops, code) {
    const line = { ...branch, stops }
    const reply = direct(map, line)
    assert.throws(() => api.previewLine(map, line), error => {
      assert.ok(error instanceof api.MetroMapError)
      assert.equal(error.operation, 'add_line')
      assert.equal(error.code, code)
      assert.equal(error.message, reply.error)
      assert.equal(error.from, reply.from)
      assert.equal(error.to, reply.to)
      return true
    })
    assert.equal(JSON.stringify(map), before)
  }
  const ab = [{ id: 'a' }, { id: 'b' }]
  failure(ab, 'invisible_hop')
  failure([{ id: 'c' }, ...ab], 'invisible_hop')
  failure([{ id: 'a' }, { id: 'no-name', at: [2, 4] }], 'invalid_request')
  failure([{ id: 'a' }, { id: 'unknown' }], 'invalid_request')
  const retry = comparePreview(map, { ...branch, stops: [{ id: 'c' }, { id: 'west', name: 'West' }] })
  assert.equal(retry.compromised, false)
})
