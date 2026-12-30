import { test } from 'node:test'
import assert from 'node:assert/strict'
import { explain } from '../src/copy.ts'
import { defaults, prepare, wrap } from '../src/engine.ts'

const network = {
  stations: [{ id: 'a' }, { id: 'private-b' }, { id: 'c' }, { id: 'private-d' }],
  lines: [{ paths: [['a', 'c']] }],
}

// Exercise the same JSON boundary as the worker and record each layout request.
function fakeEngine(...replies) {
  const memory = new WebAssembly.Memory({ initial: 1 })
  const spreads = []
  let size
  const engine = wrap({ exports: {
    memory,
    alloc: () => 1,
    layout(ptr, length) {
      const input = Buffer.from(memory.buffer, ptr, length)
      spreads.push(JSON.parse(input.toString()).options.spread)
      const bytes = Buffer.from(JSON.stringify(replies.shift()))
      new Uint8Array(memory.buffer, ptr, bytes.length).set(bytes)
      size = bytes.length
      return ptr
    },
    result_len: () => size,
  } })
  return { engine, spreads }
}

function checkFailure(reply, expected, options = defaults) {
  const { engine, spreads } = fakeEngine(reply, reply)
  assert.throws(() => prepare(engine, network, options), problem => {
    assert.deepEqual(problem, expected)
    for (const locale of ['en', 'zh']) assert.doesNotMatch(explain(problem, locale), /private/)
    return true
  })
  assert.deepEqual(spreads, [options.spread])
}

test('unserved stations cannot be fixed by retrying at a smaller spread', () => {
  const failure = { error: 'private', code: 'invalid_layout', hard_errors: { missing_stations: 2, station_hits: 3 } }
  const expected = { code: 'missing_stations', field: 'stations[1]', count: 2 }
  checkFailure(failure, expected)
  assert.match(explain(expected, 'en'), /2 stations.*stations\[1\].*paths.*remove/)
  assert.match(explain(expected, 'zh'), /2 座车站.*stations\[1\].*paths.*移除/)
})

test('input and option errors give specific advice without a second layout', () => {
  for (const [code, expected, en, zh] of [
    ['unknown_station', { code: 'unknown', field: 'lines[].paths' }, /paths.*missing/, /paths.*不在/],
    ['duplicate_id', { code: 'duplicate', field: 'stations[].id / lines[].id' }, /repeats/, /重复/],
    ['empty_network', { code: 'empty', field: '' }, /two different/, /两个不同/],
    ['invalid_aspect_ratio', { code: 'invalid_aspect_ratio', field: '' }, /Fit to city/, /跟着城市走/],
    ['invalid_label_scales', { code: 'invalid_label_scales', field: '' }, /label_scales.*base size/, /label_scales.*基准字号/],
    ['invalid_cut', { code: 'invalid_cut', field: '' }, /remove.*cut/, /移除.*截断/],
  ]) {
    checkFailure({ error: 'private', code, field: 'private' }, expected)
    assert.match(explain(expected, 'en'), en)
    assert.match(explain(expected, 'zh'), zh)
  }
})

test('only a default spread retries a routing or geometry failure and reports the actual spread', () => {
  const drawing = { stations: [{ id: 'a' }] }
  for (const [failure, expected] of [
    [{ code: 'no_layout' }, { code: 'no_layout', field: '' }],
    [{ code: 'invalid_layout', hard_errors: { false_crossings: 2, track_overlaps: 1 } },
      { code: 'geometry', count: 3, field: '' }],
  ]) {
    const reply = { error: 'private', ...failure }
    const { engine, spreads } = fakeEngine(reply, drawing)
    const result = prepare(engine, network, defaults)
    assert.deepEqual(spreads, [defaults.spread, 0.5])
    assert.equal(result.spread, 0.5)
    assert.deepEqual(result.map, drawing)
    checkFailure(reply, expected, { ...defaults, spread: 0.7 })
  }
})

test('a failed retry reports the last conflict count and stops', () => {
  const { engine, spreads } = fakeEngine(
    { error: 'private', code: 'no_layout' },
    { error: 'private', code: 'invalid_layout', hard_errors: { station_hits: 2, label_track_overlaps: 3, private: 7 } },
  )
  assert.throws(() => prepare(engine, network, defaults), problem => {
    assert.deepEqual(problem, { code: 'geometry', count: 5, field: '' })
    assert.match(explain(problem, 'en'), /5 geometry conflicts.*Centre magnification.*Base size/)
    assert.match(explain(problem, 'zh'), /5 处几何冲突.*中心放大程度.*基准字号/)
    return true
  })
  assert.deepEqual(spreads, [defaults.spread, 0.5])
})

test('unrecognised or malformed replies use the generic message without retrying', () => {
  const fallback = { code: 'layout', field: '' }
  for (const reply of [
    { error: 'private' }, { error: 'private', code: 'private', hard_errors: { station_hits: 1 } },
    { error: 'private', code: 'invalid_layout', hard_errors: { private: 1, missing_stations: 'private', station_hits: -1 } },
    { error: 'private', code: 'invalid_layout' }, { stations: [] }, null,
  ]) checkFailure(reply, fallback)
  for (const locale of ['en', 'zh']) {
    assert.equal(explain({ code: 'constructor', field: 'private' }, locale), explain(fallback, locale))
  }
})

test('a successful first attempt keeps the original spread', () => {
  const { engine, spreads } = fakeEngine({ stations: [{ id: 'a' }] })
  assert.equal(prepare(engine, network, defaults).spread, defaults.spread)
  assert.deepEqual(spreads, [defaults.spread])
})
