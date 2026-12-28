import wasmUrl from './metro.wasm?url'
import { renderMap, renderer, wrap } from './engine.ts'
import type { Base, NewLine, Options, Result } from './engine.ts'
import { parseNetwork } from './network.ts'
import type { Network, Problem } from './network.ts'

export type Source = { key: number; city: string; input: File | string }
export type Project = { source: Source; options: Options; lines: NewLine[] }
export type Request = Project & { id: number; draft?: NewLine; base?: Base & { network: Network } }
export type Reply = { id: number } & ({ result: Result } | { problem: Problem })

async function load(input: Source['input']) {
  try {
    const data = typeof input === 'string' ? await fetch(input) : input
    if (data instanceof Response && !data.ok) throw Error()
    return new TextDecoder('utf-8', { fatal: true }).decode(await data.arrayBuffer())
  } catch {
    throw { code: 'read', field: '' }
  }
}

async function init() {
  const response = await fetch(wasmUrl)
  if (!response.ok) throw Error()
  return wrap((await WebAssembly.instantiate(await response.arrayBuffer())).instance)
}

let engine: ReturnType<typeof init> | undefined
let latest = 0
let previous: { key: number; draw: ReturnType<typeof renderer> } | undefined
self.onmessage = async ({ data: { id, source, options, lines, draft, base } }: MessageEvent<Request>) => {
  latest = id
  try {
    if (base) {
      const core = await (engine ??= init())
      if (id !== latest) return
      const result = renderMap(core, base.network, base, options, draft)
      self.postMessage({ id, result } satisfies Reply)
      return
    }
    if (previous?.key !== source.key) {
      const text = await load(source.input)
      if (id !== latest) return
      const network = parseNetwork(text)
      const core = await (engine ??= init())
      if (id !== latest) return
      previous = { key: source.key, draw: renderer(core, network) }
    }
    const result = previous.draw(options, lines)
    self.postMessage({ id, result } satisfies Reply)
  } catch (error) {
    if (id !== latest) return
    const problem: Problem = { code: 'engine', field: '' }
    if (error && typeof error === 'object' && 'code' in error && 'field' in error) {
      Object.assign(problem, error)
    } else {
      previous = engine = undefined
    }
    self.postMessage({ id, problem } satisfies Reply)
  }
}
