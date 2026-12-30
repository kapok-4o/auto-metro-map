import { test } from 'node:test'
import assert from 'node:assert/strict'
import { getEventListeners } from 'node:events'
import { transition } from '../src/transition.ts'

const result = {
  geoSvg: '<svg viewBox="-80 -80 320 160"></svg>',
  svg: '<svg viewBox="-40 -60 240 120"></svg>',
  network: {
    stations: [{ id: 'a', lon: 0, lat: 0 }, { id: 'b', lon: 1, lat: 0.5 }],
    lines: [{ id: 'L', paths: [['a', 'b']] }],
  },
  map: {
    stations: [{ id: 'a', at: [0, 0], lines: [0] }, { id: 'b', at: [4, 0], lines: [0] }],
    lines: [{ id: 'L', color: '#123456' }],
    tracks: [{ points: [[0, 0], [4, 0]], lines: [0] }],
    labels: [{ station: 'a', at: [0, 0.5] }],
  },
}

function scene(t) {
  let now = 1000, nextId = 0
  const frames = new Map()
  const preference = Object.assign(new EventTarget(), { matches: false })
  const globals = {
    performance: { now: () => now },
    window: {
      devicePixelRatio: 1,
      matchMedia(query) {
        assert.equal(query, '(prefers-reduced-motion: reduce)')
        return preference
      },
    },
    requestAnimationFrame(callback) {
      frames.set(++nextId, callback)
      return nextId
    },
    cancelAnimationFrame(id) {
      frames.delete(id)
    },
  }
  for (const [name, value] of Object.entries(globals)) {
    const original = Object.getOwnPropertyDescriptor(globalThis, name)
    t.after(() => {
      if (original) Object.defineProperty(globalThis, name, original)
      else delete globalThis[name]
    })
    Object.defineProperty(globalThis, name, { value, configurable: true, writable: true })
  }

  function step(ms) {
    now += ms
    // Callbacks requested during this frame belong to the next one.
    for (const id of [...frames.keys()]) {
      const callback = frames.get(id)
      frames.delete(id)
      callback?.(now)
    }
  }

  const scales = [], shown = []
  const canvas = {
    hidden: true, clientWidth: 640, clientHeight: 320, style: {},
    getContext: () => context,
  }
  const context = {
    canvas, resetTransform() {}, fillRect() {}, setTransform(scale) { scales.push(scale) },
    beginPath() {}, moveTo() {}, lineTo() {}, stroke() {}, arc() {}, fill() {},
  }
  const svg = {
    querySelectorAll: () => [],
    querySelector: () => ({ getAttribute: () => '#fff' }),
  }
  const progress = { current: 0 }
  const geo = { style: { visibility: 'hidden' } }
  const map = { style: { visibility: 'hidden' } }
  function start(target) {
    return transition(canvas, svg, result, progress, target, geography => {
      shown.push(geography ? 'geo' : 'map')
      return geography ? geo : map
    })
  }
  function assertPending(count) {
    assert.equal(frames.size, count, 'queued frames')
    assert.equal(getEventListeners(preference, 'change').length, count, 'motion listeners')
  }
  function assertFinished(target) {
    assert.equal(progress.current, target)
    assert.equal(canvas.hidden, true)
    assert.equal(frames.size, 0)
    assert.equal(shown.at(-1), target === 0 ? 'geo' : 'map')
    assert.equal(geo.style.visibility, target === 0 ? '' : 'hidden')
    assert.equal(map.style.visibility, target === 1 ? '' : 'hidden')
  }
  return { start, step, assertPending, assertFinished, preference, progress, canvas, shown, scales }
}

test('cleanup cancels the latest frame and detaches the motion listener', t => {
  const { start, step, assertPending, progress, shown, scales } = scene(t)
  const cancel = start(1)
  step(425)
  assert.equal(progress.current, 0.5)
  assertPending(1)
  cancel()
  assertPending(0)
  cancel()
  step(1000)
  assert.equal(progress.current, 0.5)
  assert.deepEqual(shown, ['geo', 'map'])
  assert.equal(scales.length, 2)
  assertPending(0)
})

test('reversing retraces the painted frames from the current progress and ends on geography', t => {
  const { start, step, assertPending, assertFinished, progress, canvas, scales, shown } = scene(t)
  const quarter = 850 / 4
  const cancelForward = start(1)
  for (const p of [0.25, 0.5, 0.75]) {
    step(quarter)
    assert.equal(progress.current, p)
    assert.ok(scales.at(-1) > scales.at(-2))
  }
  cancelForward()
  assertPending(0)

  const forward = scales.slice()
  const beforeReverse = shown.length
  const cancelReverse = start(0)
  // A repeated cleanup of the old transition must leave the new one running.
  cancelForward()
  for (const p of [0.75, 0.5, 0.25]) {
    assert.equal(progress.current, p)
    assert.equal(scales.at(-1), forward.pop())
    assert.equal(canvas.hidden, false)
    assertPending(1)
    step(quarter)
  }
  assertFinished(0)
  step(1000)
  assert.deepEqual(shown.slice(beforeReverse), ['map', 'map', 'geo', 'geo'])
  cancelReverse()
  cancelReverse()
  assertPending(0)
})

test('enabling reduced motion mid-flight shows the target before the next frame', t => {
  const { start, step, assertPending, assertFinished, preference, progress, canvas, shown, scales } = scene(t)
  const cancel = start(1)
  step(850 / 4)
  assert.equal(progress.current, 0.25)
  assert.equal(canvas.hidden, false)
  assertPending(1)

  preference.matches = true
  preference.dispatchEvent(Object.assign(new Event('change'), { matches: true }))
  assertFinished(1)
  assert.deepEqual(shown, ['geo', 'geo', 'map'])
  step(1000)
  assert.equal(shown.length, 3)
  assert.equal(scales.length, 2)
  cancel()
  cancel()
  assertPending(0)
})

test('a missing 2D context switches directly without scheduling any work', t => {
  const { start, assertPending, assertFinished, progress, canvas, shown, scales } = scene(t)
  canvas.getContext = () => null
  canvas.hidden = false
  progress.current = 0.25
  assert.equal(start(1), undefined)
  assertFinished(1)
  assert.deepEqual(shown, ['map'])
  assert.deepEqual(scales, [])
  assertPending(0)
})
