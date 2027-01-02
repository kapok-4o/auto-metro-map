import { readFileSync } from 'node:fs'

const module = new WebAssembly.Module(readFileSync(new URL('./dist/metro.wasm', import.meta.url)))
let wasm = new WebAssembly.Instance(module).exports
const encoder = new TextEncoder()
const decoder = new TextDecoder('utf-8', { fatal: true })

export class MetroMapError extends Error {
  constructor(operation, code, message, { hard_errors, from, to, cause } = {}) {
    super(message, { cause })
    this.name = 'MetroMapError'
    this.operation = operation
    this.code = code
    if (hard_errors) this.hard_errors = hard_errors
    if (code === 'invisible_hop') {
      this.from = from
      this.to = to
    }
  }
}

function call(operation, request) {
  let input
  try {
    input = encoder.encode(JSON.stringify(request))
  } catch (cause) {
    throw new MetroMapError(operation, 'invalid_request', cause.message, { cause })
  }

  let reply
  try {
    const ptr = wasm.alloc(input.length) >>> 0
    if (!ptr) throw new RangeError('Wasm buffer allocation failed')
    // Both alloc and the operation can grow memory and detach earlier views.
    new Uint8Array(wasm.memory.buffer, ptr, input.length).set(input)
    const result = wasm[operation](ptr, input.length) >>> 0
    const text = decoder.decode(new Uint8Array(wasm.memory.buffer, result, wasm.result_len()))
    if (operation === 'render' && text.startsWith('<svg')) return text
    reply = JSON.parse(text)
  } catch (cause) {
    // A trap can leave Rust's thread-local buffers borrowed.
    if (cause instanceof WebAssembly.RuntimeError) wasm = new WebAssembly.Instance(module).exports
    throw new MetroMapError(operation, 'wasm_error', cause.message, { cause })
  }
  if (reply.error) {
    if (operation === 'add_line' && Number.isInteger(reply.from) && Number.isInteger(reply.to)) {
      throw new MetroMapError(operation, 'invisible_hop', reply.error, reply)
    }
    throw new MetroMapError(operation, reply.code ?? 'invalid_request', reply.error, reply)
  }
  return reply
}

export function layout(network, options = {}) {
  return call('layout', { network, options })
}

export function previewLine(map, line, options = {}) {
  // Wasm flattens the drawing into the same object as this line's diagnostics.
  const { level, compromised, blockages, pending_label_tiers = [], ...drawing } =
    call('add_line', { map, line, options })
  return { map: drawing, level, compromised, blockages, pending_label_tiers }
}

export function render(map, { dark = false, text_size, style = map?.style, stop_marker = map?.stop_marker } = {}) {
  return call('render', { ...map, dark, text_size, style, stop_marker })
}
