#!/usr/bin/env node
import { closeSync, constants, fstatSync, ftruncateSync, openSync, readFileSync, writeFileSync } from 'node:fs'
import { buffer } from 'node:stream/consumers'
import { parseArgs } from 'node:util'

const papers = { city: undefined, poster: 0.72, phone: 0.62, square: 1, landscape: 1.78 }
const help = `Usage: auto-metro-map [options] [network.json|-] [output|-]

Omit a path or use - for standard input or output.

  -o, --output PATH   Output file instead of the second path
      --format TYPE   svg (default) or json (layout)
      --language CODE Station names, e.g. zh-Hans
      --bilingual     Show English below Chinese where available
      --paper SHAPE   city (default), poster, phone, square or landscape
      --aspect RATIO  Positive width/height ratio instead of --paper
      --fold-tails    Fold long outer branches on large maps (default)
      --no-fold-tails Keep the natural outer branches
      --fold-aspect RATIO  Try folding outer branches toward another width/height ratio
      --stop-marker M dot (default) or tick for schematic stops
      --style STYLE   schematic (default), classic or transit
      --text-size N   Positive text height in grid cells (default 0.3)
      --spread N      Spacing from 0 to 1 (default 0.6)
      --dark          Render on dark paper
  -h, --help          Show this help
`

function number(flag, value) {
  if (value === undefined) return
  const n = Number(value)
  if (!/^[+]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(value) || !Number.isFinite(n)) {
    throw new Error(`${flag} requires a finite number`)
  }
  if (flag === '--spread' && n > 1) throw new Error('--spread must be between 0 and 1')
  if (flag !== '--spread' && n <= 0) throw new Error(`${flag} requires a positive number`)
  return n
}

function argumentsForDrawing() {
  const string = { type: 'string' }
  const boolean = { type: 'boolean' }
  const { values, positionals, tokens } = parseArgs({
    allowPositionals: true,
    tokens: true,
    options: {
      output: { ...string, short: 'o' }, format: string, language: string,
      paper: string, aspect: string, style: string, 'stop-marker': string, 'text-size': string, spread: string,
      'fold-tails': boolean, 'no-fold-tails': boolean, 'fold-aspect': string,
      dark: boolean, bilingual: boolean, help: { ...boolean, short: 'h' },
    },
  })
  const seen = new Set()
  for (const token of tokens) {
    if (token.kind !== 'option') continue
    if (seen.has(token.name)) throw new Error(`duplicate --${token.name} option`)
    seen.add(token.name)
  }
  if (values.help) return
  const [input = '-', output = values.output ?? '-'] = positionals
  if (positionals.length > 2 || (positionals.length === 2 && values.output !== undefined)) {
    throw new Error('expected one input and one output at most')
  }
  const { format = 'svg', language, style, paper, aspect, bilingual, dark } = values
  if (format !== 'svg' && format !== 'json') throw new Error('--format requires svg or json')
  if (language !== undefined && !/^[a-z][a-z0-9]*(-[a-z0-9]+)*$/i.test(language)) {
    throw new Error('--language requires a language code such as zh-Hans')
  }
  if (style !== undefined && style !== 'schematic' && style !== 'classic' && style !== 'transit') {
    throw new Error('--style requires schematic, classic or transit')
  }
  const stop_marker = values['stop-marker']
  if (stop_marker !== undefined && stop_marker !== 'tick' && stop_marker !== 'dot') {
    throw new Error('--stop-marker requires tick or dot')
  }
  if (paper !== undefined && !Object.hasOwn(papers, paper)) throw new Error('unknown --paper shape')
  if (paper !== undefined && aspect !== undefined) throw new Error('choose either --paper or --aspect')
  const options = {
    language, style, stop_marker, bilingual, dark,
    target_aspect_ratio: paper ? papers[paper] : number('--aspect', aspect),
    fold_tails: tokens.findLast(token => token.kind === 'option' && ['fold-tails', 'no-fold-tails'].includes(token.name))?.name !== 'no-fold-tails',
    fold_aspect_ratio: number('--fold-aspect', values['fold-aspect']) ?? (values['fold-tails'] ? 4 / 3 : undefined),
    text_size: number('--text-size', values['text-size']),
    spread: number('--spread', values.spread),
  }
  return { input, output, format, options }
}

async function readNetwork(path) {
  const fd = path === '-' ? 0 : openSync(path, 'r')
  try {
    const source = fstatSync(fd, { bigint: true })
    const bytes = path === '-' ? await buffer(process.stdin) : readFileSync(fd)
    const text = new TextDecoder('utf-8', { fatal: true }).decode(bytes)
    try {
      return { source, network: JSON.parse(text) }
    } catch {
      throw new Error('expected a network in JSON format')
    }
  } finally {
    if (path !== '-') closeSync(fd)
  }
}

function writeOutput(path, data, source) {
  // Check the opened file before truncating, including hard links and symlinks.
  const fd = path === '-' ? 1 : openSync(path, constants.O_WRONLY | constants.O_CREAT)
  try {
    const dest = fstatSync(fd, { bigint: true })
    if (dest.isFile() && dest.dev === source.dev && dest.ino === source.ino) {
      throw new Error('input and output refer to the same file')
    }
    if (path === '-') return process.stdout.write(data)
    if (dest.isFile()) ftruncateSync(fd)
    writeFileSync(fd, data)
  } finally {
    if (path !== '-') closeSync(fd)
  }
}

function fail(error) {
  const detail = error.operation ? `${error.operation} (${error.code}): ` : ''
  console.error(`auto-metro-map: ${detail}${error.message}`)
  process.exitCode = 1
}

process.stdout.on('error', fail)
try {
  const args = argumentsForDrawing()
  if (!args) {
    process.stdout.write(help)
  } else {
    const { input, output, format, options } = args
    const { source, network } = await readNetwork(input)
    const { layout, render } = await import('./index.mjs')
    const map = layout(network, options)
    writeOutput(output, format === 'json' ? JSON.stringify(map) : render(map, options), source)
  }
} catch (error) {
  fail(error)
}
