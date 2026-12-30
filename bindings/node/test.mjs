import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join } from 'node:path'
import { after, before, test } from 'node:test'
import { fileURLToPath, pathToFileURL } from 'node:url'

const root = fileURLToPath(new URL('../../', import.meta.url))
const directory = fileURLToPath(new URL('./', import.meta.url))
const tiny = JSON.parse(readFileSync(join(root, 'examples/tiny.json'), 'utf8'))
let layout, render, MetroMapError, dir

before(async () => {
  mkdirSync(join(root, 'target'), { recursive: true })
  dir = mkdtempSync(join(root, 'target/node-test-'))
  const [archive] = JSON.parse(execFileSync('npm', [
    'pack', '--offline', '--json', '--pack-destination', dir,
  ], { cwd: directory, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] }))
  assert.deepEqual(archive.files.map(file => file.path).sort(), [
    'README.md', 'cli.mjs', 'dist/LICENSE', 'dist/metro.wasm', 'index.d.ts', 'index.mjs', 'package.json',
  ])
  execFileSync('npm', [
    'install', '--offline', '--ignore-scripts', '--no-audit', '--no-fund', '--cache', join(dir, 'cache'),
    '--prefix', dir, './' + archive.filename,
  ], { cwd: dir })
  const resolve = createRequire(join(dir, 'package.json')).resolve
  const entry = resolve('auto-metro-map')
  assert.equal(entry, join(dir, 'node_modules/auto-metro-map/index.mjs'))
  const dist = join(dir, 'node_modules/auto-metro-map/dist')
  assert.deepEqual(readFileSync(join(dist, 'LICENSE')), readFileSync(join(root, 'LICENSE')))
  const binary = readFileSync(join(dist, 'metro.wasm'))
  assert.ok(binary.equals(readFileSync(join(directory, 'dist/metro.wasm'))))
  assert.ok(!binary.includes(root))
  const api = await import(pathToFileURL(entry))
  layout = api.layout
  render = api.render
  MetroMapError = api.MetroMapError
})

after(() => {
  if (dir) rmSync(dir, { recursive: true, force: true })
})

test('consecutive failures preserve engine details and allow a successful retry', () => {
  const original = layout(tiny)
  const svg = render(original)
  const duplicate = { ...tiny, stations: [...tiny.stations, tiny.stations[0]] }
  assert.throws(() => layout(duplicate), error => {
    assert.ok(error instanceof MetroMapError)
    assert.equal(error.operation, 'layout')
    assert.equal(error.code, 'duplicate_id')
    assert.equal(error.message, 'the id a is used twice')
    assert.equal(error.hard_errors, undefined)
    return true
  })
  const unused = { ...tiny.stations[0], id: 'unused' }
  assert.throws(() => layout({ ...tiny, stations: [...tiny.stations, unused] }), {
    code: 'invalid_layout', hard_errors: { missing_stations: 1 },
  })
  assert.throws(() => layout(tiny, { target_aspect_ratio: 0 }), { code: 'invalid_aspect_ratio' })
  assert.throws(() => render({}), { name: 'MetroMapError', operation: 'render', code: 'invalid_request' })
  assert.deepEqual(layout(tiny), original)
  assert.equal(render(original), svg)
})

test('growing Wasm memory during allocation and layout keeps UTF-8 intact', t => {
  const sizes = []
  const memory = WebAssembly.Memory.prototype
  const getBuffer = Object.getOwnPropertyDescriptor(memory, 'buffer').get
  t.mock.getter(memory, 'buffer', function () {
    const buffer = getBuffer.call(this)
    sizes.push(buffer.byteLength)
    return buffer
  })
  const small = layout(tiny)
  const before = sizes.at(-1)
  // A single UTF-8 field fills the entire current memory before JSON overhead.
  const unit = '地铁🚇'
  const attribution = unit.repeat(Math.ceil(before / Buffer.byteLength(unit)))
  const large = layout({ ...tiny, attribution })
  const [allocated, finished] = sizes.slice(-2)
  assert.ok(allocated > before)
  assert.ok(finished > allocated)
  assert.equal(large.attribution, attribution)
  assert.deepEqual(layout(tiny), small)
  assert.equal(large.attribution, attribution)
})

test('installed package matches native SVG bytes', async t => {
  execFileSync('cargo', [
    'build', '--locked', '--offline', '--release', '-p', 'auto-metro-map', '--example', 'draw',
  ], { cwd: root, stdio: 'inherit' })
  const draw = join(root, 'target/release/examples', process.platform === 'win32' ? 'draw.exe' : 'draw')

  function compare(city, options = {}, flags = []) {
    const input = join(root, 'examples', city + '.json')
    const output = join(dir, city + '.svg')
    execFileSync(draw, [input, output, ...flags])
    const map = layout(JSON.parse(readFileSync(input, 'utf8')), options)
    assert.deepEqual(Buffer.from(render(map, options)), readFileSync(output), city)
  }

  await t.test('tiny', () => compare('tiny'))
  await t.test('vienna', () => compare('vienna'))
  await t.test('vienna in dark transit style', () =>
    compare('vienna', { style: 'transit', dark: true }, ['--style', 'transit', '--dark']))
})
