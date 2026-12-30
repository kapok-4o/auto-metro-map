import { test } from 'node:test'
import assert from 'node:assert/strict'
import { defaults, wrap } from '../src/engine.ts'

const encoder = new TextEncoder()
const network = { stations: [{ id: 'a' }], lines: [] }
const drawing = { stations: [{ id: 'a' }] }
const renderMap = drawing

function bytes(text) {
  return encoder.encode(text)
}

function joinBytes(...parts) {
  const result = new Uint8Array(parts.reduce((length, part) => length + part.length, 0))
  let offset = 0
  for (const part of parts) {
    result.set(part, offset)
    offset += part.length
  }
  return result
}

function fakeEngine({ layout = [], render = [] } = {}) {
  const memory = new WebAssembly.Memory({ initial: 1 })
  const replies = { layout, render }
  const indexes = { layout: 0, render: 0 }
  const address = 64
  let resultLength = 0

  function respond(method, ptr) {
    const reply = replies[method][indexes[method]++]
    if (!reply) throw new Error(`missing ${method} reply`)
    const output = reply.bytes
    new Uint8Array(memory.buffer, ptr - 1, 1).set([0xff])
    new Uint8Array(memory.buffer, ptr, output.length).set(output)
    new Uint8Array(memory.buffer, ptr + output.length, 1).set([0xfe])
    resultLength = reply.length ?? output.length
    return ptr
  }

  return wrap({ exports: {
    memory,
    alloc: () => address,
    layout: ptr => respond('layout', ptr),
    render: ptr => respond('render', ptr),
    add_line: ptr => respond('render', ptr),
    result_len: () => resultLength,
  } })
}

function cutPointsInsideMultibyteCharacters(input) {
  const result = []
  for (let index = 0; index < input.length;) {
    const first = input[index]
    const width = first < 0x80 ? 1 : first < 0xe0 ? 2 : first < 0xf0 ? 3 : 4
    for (let offset = 1; offset < width; offset++) result.push(index + offset)
    index += width
  }
  return result
}

test('wrap reads only the returned UTF-8 range and rejects every truncated character', () => {
  const svg = '<svg>地铁🚇</svg>'
  const complete = bytes(svg)
  const shortSvg = '<svg/>'
  const cutPoints = cutPointsInsideMultibyteCharacters(complete)
  const engine = fakeEngine({
    render: [
      { bytes: complete },
      ...cutPoints.flatMap(length => [
        { bytes: complete, length },
        { bytes: bytes(shortSvg) },
      ]),
    ],
  })

  assert.equal(engine.render(renderMap, defaults), svg)
  for (const cutPoint of cutPoints) {
    assert.throws(
      () => engine.render(renderMap, defaults),
      error => error instanceof TypeError,
    )
    assert.equal(engine.render(renderMap, defaults), shortSvg)
  }
})

test('layout decode failures do not poison a reused Wasm address', () => {
  const invalid = joinBytes(
    bytes('{"stations":[{"id":"a","name":"'),
    Uint8Array.of(0xff, 0xfe),
    bytes('尾巴汉字🚇尾巴汉字🚇尾巴汉字🚇"}]}'),
  )
  const valid = bytes(JSON.stringify(drawing))
  const engine = fakeEngine({
    layout: [
      { bytes: invalid }, { bytes: valid },
      { bytes: invalid }, { bytes: valid },
    ],
  })

  for (let attempt = 0; attempt < 2; attempt++) {
    assert.throws(
      () => engine.layout(network, defaults),
      error => error instanceof TypeError,
    )
    const fresh = fakeEngine({ layout: [{ bytes: valid }] })
    assert.deepEqual(engine.layout(network, defaults), fresh.layout(network, defaults))
  }
})
