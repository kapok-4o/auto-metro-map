import { test } from 'node:test'
import assert from 'node:assert/strict'
import { focusLines } from '../src/geometry/focus-line.ts'
import { fit, fromGrid, projection } from '../src/view.ts'

const box = { x: -120, y: -80, width: 400, height: 240, origin: [-8, -6], cell: 20 }
const padding = { left: 180, right: 24, top: 37, bottom: 11 }

function near(actual, expected) {
  assert.ok(Math.abs(actual - expected) < 1e-9, `${actual} differs from ${expected}`)
}

function checkFit(result, points, frame, width, height, inset) {
  assert.equal(result.kind, 'ok')
  assert.equal(result.clipped, false)
  const transform = projection(frame, width, height, result.view)
  const left = inset.left - width / 2, right = width / 2 - inset.right
  const top = inset.top - height / 2, bottom = height / 2 - inset.bottom
  const xs = [], ys = []
  for (const at of points) {
    const { x, y } = fromGrid(at, transform)
    assert.ok(x >= left - 1e-9 && x <= right + 1e-9, `x out of bounds at ${at}`)
    assert.ok(y >= top - 1e-9 && y <= bottom + 1e-9, `y out of bounds at ${at}`)
    xs.push(x)
    ys.push(y)
  }
  const gapX = Math.min(...xs) - left, gapY = Math.min(...ys) - top
  near(gapX, right - Math.max(...xs))
  near(gapY, bottom - Math.max(...ys))
  if (result.view.zoom < 16) near(Math.min(gapX, gapY), 0)
}

test('shared bends, a branch and an isolated stop fit beside a sidebar in both orientations', () => {
  const shared = [[-5, -3], [-9, -7], [-6, -7], [-3, -4]]
  const branch = [[-3, -4], [-1, -2], [-1, 1]]
  const stop = [3, -4]
  const map = {
    lines: [{ id: 'A' }, { id: 'B' }, { id: 'C' }],
    tracks: [
      { lines: [0, 1], points: shared },
      { lines: [1], points: branch },
      { lines: [2], points: [[-14, -10], [6, 2]] },
    ],
    stations: [{ lines: [2, 0], at: stop }, { lines: [2], at: [6, 2] }],
  }
  const selected = new Set([0, 1])
  const before = structuredClone([map, selected, box, padding, fit])
  for (const [width, height] of [[900, 360], [360, 900]]) {
    const result = focusLines(map, selected, box, width, height, padding)
    checkFit(result, [...shared, ...branch, stop], box, width, height, padding)
  }
  const onlyB = focusLines(map, [1], box, 900, 360, padding)
  checkFit(onlyB, [...shared, ...branch], box, 900, 360, padding)
  assert.deepEqual([map, selected, box, padding, fit], before)
})

const frame = { x: -200, y: -200, width: 400, height: 400 }
const none = { left: 0, right: 0, top: 0, bottom: 0 }
const lines = [{ id: 'A' }]

test('a single stop uses the maximum zoom and is centred in the remaining space', () => {
  const at = [-3, 2]
  const map = { lines, tracks: [], stations: [{ lines: [0], at }] }
  const result = focusLines(map, [0], frame, 640, 480, padding)
  checkFit(result, [at], frame, 640, 480, padding)
  assert.equal(result.view.zoom, 16)
})

test('a vertical line uses the whole available height even in a narrow strip', () => {
  const points = [[2, -3], [2, -1], [2, 4]]
  const map = { lines, tracks: [{ lines: [0], points }], stations: [] }
  const result = focusLines(map, [0], frame, 210, 500, padding)
  checkFit(result, points, frame, 210, 500, padding)
  // At zoom 1 each of seven cells occupies 40 * 210 / 400 pixels.
  near(result.view.zoom, (500 - 37 - 11) / (7 * 40 * 210 / 400))
})

test('at minimum zoom only a strict overflow is clipped and the line stays centred', () => {
  const points = [[-4, 1], [4, 1]]
  const map = { lines, tracks: [{ lines: [0], points }], stations: [] }
  const exact = { ...none, left: 320 }
  const result = focusLines(map, [0], frame, 400, 400, exact)
  checkFit(result, points, frame, 400, 400, exact)
  assert.equal(result.view.zoom, 0.25)

  const cropped = focusLines(map, [0], frame, 400, 400, { ...exact, right: 1 })
  assert.equal(cropped.kind, 'ok')
  assert.equal(cropped.clipped, true)
  assert.equal(cropped.view.zoom, 0.25)
  const transform = projection(frame, 400, 400, cropped.view)
  assert.deepEqual(points.map(at => fromGrid(at, transform)), [{ x: 119.5, y: 0 }, { x: 199.5, y: 0 }])
})

test('rounding at an exact fit does not report clipping', () => {
  // Eleven 40-unit cells fill the viewBox. At minimum zoom they need exactly 80 pixels.
  const points = [[0, 0], [11, 0]]
  const map = { lines, tracks: [{ lines: [0], points }], stations: [] }
  const box = { x: 0, y: -200, width: 440, height: 400 }
  const inset = { ...none, left: 240 }
  const result = focusLines(map, [0], box, 320, 400, inset)
  checkFit(result, points, box, 320, 400, inset)
})

test('unsatisfied requests return distinct reasons and no replacement view', () => {
  const map = { lines: [...lines, { id: 'B' }], tracks: [], stations: [{ lines: [0], at: [1, 2] }] }
  const focus = (selection, inset = none) => focusLines(map, selection, frame, 400, 400, inset)
  const before = structuredClone([map, frame, fit])
  assert.deepEqual(focus([]), { kind: 'empty-selection' })
  for (const line of [-1, 0.5, 2]) {
    assert.deepEqual(focus([0, line]), { kind: 'unknown-line', line })
  }
  assert.deepEqual(focus([1]), { kind: 'no-geometry' })
  assert.deepEqual(focus([0], { ...none, left: 350, right: 50 }), { kind: 'no-space' })
  assert.deepEqual(focus([0], { ...none, top: 300, bottom: 101 }), { kind: 'no-space' })
  assert.deepEqual([map, frame, fit], before)
})
