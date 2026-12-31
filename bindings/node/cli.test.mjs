import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { closeSync, linkSync, mkdirSync, mkdtempSync, openSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { after, before, test } from 'node:test'
import { fileURLToPath, pathToFileURL } from 'node:url'

const root = fileURLToPath(new URL('../../', import.meta.url))
const tiny = readFileSync(join(root, 'examples/tiny.json'))
let dir, cwd, bin, api

before(async () => {
  mkdirSync(join(root, 'target'), { recursive: true })
  dir = mkdtempSync(join(root, 'target/node-cli-test-'))
  const project = join(dir, '安装 目录')
  cwd = join(dir, '工作 目录')
  mkdirSync(project)
  mkdirSync(cwd)
  const [archive] = JSON.parse(execFileSync('npm', [
    'pack', '--offline', '--json', '--pack-destination', dir,
  ], { cwd: new URL('./', import.meta.url), encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] }))
  assert.deepEqual(archive.files.map(file => file.path).sort(), [
    'README.md', 'cli.mjs', 'dist/LICENSE', 'dist/metro.wasm', 'index.d.ts', 'index.mjs', 'package.json',
  ])
  execFileSync('npm', [
    'install', '--offline', '--ignore-scripts', '--no-audit', '--no-fund',
    '--cache', join(dir, 'cache'), '--prefix', project, join(dir, archive.filename),
  ], { cwd: project })
  bin = join(project, 'node_modules/.bin/auto-metro-map')
  api = await import(pathToFileURL(join(project, 'node_modules/auto-metro-map/index.mjs')))
})

after(() => {
  if (dir) rmSync(dir, { recursive: true, force: true })
})

function run(args, input = tiny, stdout = 'pipe') {
  const result = spawnSync(bin, args, { cwd, input, stdio: ['pipe', stdout, 'pipe'], timeout: 30000 })
  assert.ifError(result.error)
  assert.equal(result.signal, null)
  return result
}

function success(result) {
  assert.equal(result.status, 0, result.stderr.toString())
  assert.equal(result.stderr.length, 0)
  return result.stdout
}

function failure(result, pattern) {
  assert.notEqual(result.status, 0)
  assert.equal(result.stdout?.length ?? 0, 0)
  assert.match(result.stderr.toString(), pattern)
  assert.doesNotMatch(result.stderr.toString(), /\n\s+at /)
}

test('the installed command draws stdin as the exact library SVG', () => {
  assert.deepEqual(success(run([])), Buffer.from(api.render(api.layout(JSON.parse(tiny)))))
})

test('the installed command accepts a folding preset or a fold ratio', () => {
  const network = readFileSync(join(root, 'examples/london.json'))
  for (const [flags, ratio] of [[['--fold-tails'], 4 / 3], [['--fold-aspect', '0.75'], 0.75]]) {
    const output = success(run(['--format', 'json', ...flags], network))
    assert.deepEqual(JSON.parse(output), api.layout(JSON.parse(network), { fold_aspect_ratio: ratio }))
  }
  const unfolded = success(run(['--format', 'json', '--no-fold-tails'], network))
  assert.deepEqual(JSON.parse(unfolded), api.layout(JSON.parse(network), { fold_tails: false }))
})

test('layout JSON survives a long UTF-8 pipe with language and paper options', () => {
  const network = JSON.parse(tiny)
  network.stations[0].names = { 'zh-Hans': '北门' }
  network.attribution = '地铁🚇'.repeat(20000)
  const options = { language: 'zh-Hans', target_aspect_ratio: 0.72 }
  const output = success(run(['-', '--language', 'zh-Hans', '--paper', 'poster', '--format', 'json', '-'], JSON.stringify(network)))
  assert.deepEqual(JSON.parse(output), api.layout(network, options))
})

test('relative paths, spaces and non-ASCII names work outside the install directory', () => {
  const input = '线路 图.json'
  const output = '地铁 图.svg'
  writeFileSync(join(cwd, input), tiny)
  const options = { target_aspect_ratio: 1.78, style: 'transit', dark: true, text_size: 0.35, spread: 0.55 }
  const svg = api.render(api.layout(JSON.parse(tiny), options), options)
  const stdout = success(run([input, '-o', output, '--aspect', '1.78', '--style', 'transit',
    '--dark', '--text-size', '0.35', '--spread', '0.55']))
  assert.equal(stdout.length, 0)
  assert.deepEqual(readFileSync(join(cwd, output)), Buffer.from(svg))
  assert.deepEqual(readFileSync(join(cwd, input)), tiny)
})

test('help is on stdout and bad arguments only produce diagnostics on stderr', () => {
  assert.match(success(run(['--help'], '')).toString(), /Usage: auto-metro-map/)
  for (const args of [
    ['--unknown'], ['--language'], ['--language', 'a b'], ['--format', 'png'],
    ['--paper', 'toString'], ['--aspect', '0'], ['--aspect', '1e999'], ['--aspect', '1px'], ['--fold-aspect', '0'],
    ['--aspect', '1', '--paper', 'phone'], ['--style', 'unknown'], ['--text-size', '-1'],
    ['--spread', '1.1'], ['a', 'b', 'c'], ['a', 'b', '-o', 'c'], ['--output', 'a', '-o', 'b'],
  ]) failure(run(args), /auto-metro-map/)
})

test('read, parse and engine errors leave an existing destination intact', () => {
  const output = 'existing.svg'
  const path = join(cwd, output)
  writeFileSync(path, 'original')
  failure(run(['missing.json', output]), /ENOENT/)
  failure(run(['-', output], '{'), /JSON/)
  failure(run(['-', output], Buffer.from([0xff])), /UTF-8/i)
  const duplicate = JSON.parse(tiny)
  duplicate.stations.push(duplicate.stations[0])
  failure(run(['-', output], JSON.stringify(duplicate)), /duplicate_id/)
  assert.equal(readFileSync(path, 'utf8'), 'original')
})

test('an output path cannot overwrite the input through an alias', () => {
  const input = 'source.json'
  const path = join(cwd, input)
  writeFileSync(path, tiny)
  linkSync(path, join(cwd, 'hard'))
  symlinkSync(input, join(cwd, 'symbolic'))
  for (const output of [input, './source.json', 'hard', 'symbolic']) {
    failure(run([input, output]), /same file/)
    assert.deepEqual(readFileSync(path), tiny)
  }
  const append = openSync(path, 'a')
  try {
    failure(run([input], '', append), /same file/)
    assert.deepEqual(readFileSync(path), tiny)
  } finally {
    closeSync(append)
  }
})

test('file and stdout write errors fail cleanly', () => {
  failure(run(['-', '.']), /EISDIR/)
  const readOnly = openSync(join(root, 'examples/tiny.json'), 'r')
  try {
    failure(run([], tiny, readOnly), /write/i)
  } finally {
    closeSync(readOnly)
  }
})
