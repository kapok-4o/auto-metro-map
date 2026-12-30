import { test } from 'node:test'
import assert from 'node:assert/strict'
import { fromGrid, projection, reframe, toGrid, zoomAt } from '../src/view.ts'

function readOnly(value) {
  if (value.origin) Object.freeze(value.origin)
  return Object.freeze(value)
}

const a = readOnly({ x: -75, y: -39, width: 360, height: 240, origin: [17, -23], cell: 30 })
const b = readOnly({ x: 41, y: -63, width: 517, height: 423, origin: [-137, 211], cell: 47 })
const c = readOnly({ x: -18, y: 56, width: 730, height: 365, origin: [31, -12], cell: 73 })
const legacy = readOnly({ x: -80, y: 60, width: 320, height: 200 })

function corners(left, top, right, bottom) {
  return [[left, top], [right, top], [left, bottom], [right, bottom]].map(readOnly)
}

// A starts at (17 - 75/30, -23 - 39/30) and spans 12 by 8 cells.
const mapCorners = corners(14.5, -24.3, 26.5, -16.3)
const marker = readOnly([18.75, -18.8])

// At 16x, B's largest offset is (211 + 24.3) * 960 = 225,888 px.
// One rounding per change over 30 trips gives 90 * 225888 * Number.EPSILON
// ≈ 4.5e-9 px. Allow 1e-6 px for multiple operations and cancellation.
function close(actual, expected, label, pixelsPerUnit = 1) {
  const error = Math.abs(actual - expected) * pixelsPerUnit
  assert.ok(Number.isFinite(actual) && error <= 1e-6, `${label}: ${actual} vs ${expected} (${error} px)`)
}

function change(box, frame) {
  const next = readOnly(reframe(box, frame))
  assert.deepEqual(next.origin, frame.origin)
  assert.equal(next.cell, frame.cell)
  return next
}

function sameBox(actual, expected) {
  for (const key of ['x', 'y', 'width', 'height']) close(actual[key], expected[key], key)
}

test('intermediate frames preserve the direct result, including legacy coordinates', () => {
  for (const [start, middle, end] of [[a, b, c], [a, legacy, c], [a, b, legacy], [legacy, c, a]]) {
    sameBox(change(change(start, middle), end), change(start, end))
  }
  sameBox(change(change(a, legacy), a), a)
})

function mapBoxes() {
  const inB = change(a, b)
  return [a, inB, change(inB, c), change(a, c), change(a, legacy)]
}

test('all four SVG corners keep their grid coordinates before projection', () => {
  for (const { x, y, width, height, origin = [0, 0], cell = 40 } of mapBoxes()) {
    const pixels = corners(x, y, x + width, y + height)
    for (const [i, [gx, gy]] of mapCorners.entries()) {
      close(origin[0] + pixels[i][0] / cell, gx, 'corner grid x', cell)
      close(origin[1] + pixels[i][1] / cell, gy, 'corner grid y', cell)
    }
  }
})

// A fits by height in landscape (480/8) and by width in portrait (480/12).
// Screen coordinates are relative to the viewport centre. Subtract the pan
// from each screen edge and divide by 75 or 60 px/cell to get its grid offset.
const screens = [
  {
    width: 960, height: 480, fitScale: 60, view: readOnly({ x: 30, y: -45, zoom: 1.25 }),
    cursor: readOnly({ x: -101.25, y: 67.5 }), edges: [13.7, -22.9, 26.5, -16.5],
  },
  {
    width: 480, height: 960, fitScale: 40, view: readOnly({ x: -45, y: 30, zoom: 1.5 }),
    cursor: readOnly({ x: -150, y: 120 }), edges: [17.25, -28.8, 25.25, -12.8],
  },
]

function checkPoint(transform, grid, x, y) {
  const point = readOnly(fromGrid(grid, transform))
  close(point.x, x, `screen x at ${grid}`)
  close(point.y, y, `screen y at ${grid}`)
  const back = toGrid(point, transform)
  close(back[0], grid[0], 'grid x', transform.scale)
  close(back[1], grid[1], 'grid y', transform.scale)
}

function checkProjection(box, screen, view) {
  const transform = readOnly(projection(box, screen.width, screen.height, view))
  assert.ok(Number.isFinite(transform.x) && Number.isFinite(transform.y))
  assert.deepEqual(transform.origin, box.origin ?? [0, 0])
  const scale = screen.fitScale * view.zoom
  close(transform.scale, scale, 'pixels per cell')
  for (const grid of mapCorners) {
    checkPoint(transform, grid, view.x + (grid[0] - 20.5) * scale, view.y + (grid[1] + 20.3) * scale)
  }
  checkPoint(transform, marker, screen.cursor.x, screen.cursor.y)
  return transform
}

for (const screen of screens) {
  const { width, height, view, cursor, edges } = screen
  test(`${width}x${height} preserves map and viewport corners across frames`, () => {
    const pixels = corners(-width / 2, -height / 2, width / 2, height / 2)
    const viewport = corners(...edges)
    for (const box of mapBoxes()) {
      const transform = checkProjection(box, screen, view)
      for (const [i, grid] of viewport.entries()) checkPoint(transform, grid, ...pixels[i])
    }
  })

  for (const [factor, limit] of [[0.01, 0.25], [100, 16]]) {
    test(`${width}x${height} holds the marker under the cursor for 30 cycles at zoom ${limit}`, () => {
      const zoomed = readOnly(zoomAt(view, cursor, factor))
      assert.equal(zoomed.zoom, limit)
      let box = a
      for (let cycle = 0; cycle < 30; cycle++) {
        for (const frame of [b, c, a]) {
          box = change(box, frame)
          checkProjection(box, screen, zoomed)
        }
        sameBox(box, a)
      }
    })
  }
}
