import { test } from 'node:test'
import assert from 'node:assert/strict'
import { arrowCandidates, nextStation } from '../src/geometry/arrow-nav.ts'
import { fit, projection } from '../src/view.ts'

const transform = projection({ x: -50, y: -50, width: 100, height: 100, cell: 10 }, 100, 100, fit)

function station(id, x, y, lines = [0]) {
  return { id, at: [x, y], lines }
}

function checkOrder(map, current, mapping, direction, expected, options) {
  const args = [map, current, mapping, direction, options]
  assert.equal(nextStation(...args), expected[0]?.[0])
  assert.deepEqual(arrowCandidates(...args), expected.map(([station, scorePx]) => ({ station, scorePx })))
}

test('a cross only admits stations strictly ahead, with screen y increasing downwards', () => {
  const map = {
    lines: [{ id: 'main' }],
    stations: [
      station('centre', 0, 0), station('overlap', 0, 0),
      station('north', 0, -2), station('south', 0, 3),
      station('west', -4, 0), station('east', 1, 0),
    ],
  }
  for (const [direction, id, score] of [
    ['up', 'north', 20], ['down', 'south', 30], ['left', 'west', 40], ['right', 'east', 10],
  ]) {
    checkOrder(map, 'centre', transform, direction, [[id, score]])
    checkOrder(map, id, transform, direction, [])
  }
})

test('a diagonal fork costs twice the absolute sideways offset on either axis', () => {
  const map = {
    lines: [{ id: 'main' }],
    stations: [
      station('start', 0, 0), station('straight', 4, 0), station('above', 1, -2),
      station('below', 2, 1), station('wide', 1, 4), station('behind', -1, -1),
    ],
  }
  checkOrder(map, 'start', transform, 'right', [
    ['below', 40], ['straight', 40], ['above', 50], ['wide', 90],
  ])
  checkOrder(map, 'start', transform, 'up', [['behind', 30], ['above', 40]])
})

test('collinear interchanges use the lines stopping at both stations, even on shared tracks', () => {
  const map = {
    lines: [{ id: 'express' }, { id: 'local' }, { id: 'branch' }],
    tracks: [{ points: [[0, 0], [4, 0]], lines: [0, 1, 2] }],
    stations: [
      station('start', 0, 0, [0, 1]), station('local', 1, 0, [1]), station('branch', 2, 0, [2]),
      station('change', 3, 0, [2, 0]), station('end', 4, 0),
    ],
  }
  checkOrder(map, 'start', transform, 'right', [['local', 10], ['branch', 20], ['change', 30], ['end', 40]])
  checkOrder(map, 'start', transform, 'right', [['local', 10], ['change', 30], ['end', 40]], { sameLine: true })
  checkOrder(map, 'start', transform, 'right', [['change', 30], ['end', 40]], { line: 0 })
  checkOrder(map, 'start', transform, 'right', [['local', 10]], { line: 1 })
  checkOrder(map, 'start', transform, 'right', [], { line: 2 })
  checkOrder(map, 'start', transform, 'right', [['change', 30]], {
    line: 0, viewport: { x: 0, y: -10, width: 30, height: 20 },
  })
})

const box = { x: -60, y: -40, width: 200, height: 100, origin: [-8, -6], cell: 10 }

test('all stations coincide before the viewport has been measured', () => {
  const map = { lines: [{ id: 'main' }], stations: [station('start', 0, 0), station('east', 1, 0)] }
  checkOrder(map, 'start', projection(box, 0, 0, fit), 'right', [])
})

test('pan and zoom move candidates across inclusive pixel bounds with a negative grid origin', () => {
  const map = {
    lines: [{ id: 'main' }],
    stations: [
      station('start', -4, -5), station('near', -3, -5), station('upper', -2, -6),
      station('lower', -1, -4), station('far', 0, -5), station('outside', -2, -3),
    ],
  }
  const options = { viewport: { x: 10, y: -20, width: 15, height: 30 } }
  // At 15 px per cell, upper and lower land on opposite corners of the rectangle.
  const panned = projection(box, 300, 300, { x: -20, y: -5, zoom: 1 })
  const zoomed = projection(box, 300, 300, { x: -20, y: -5, zoom: 2 })
  const before = structuredClone([map, options, panned, zoomed])
  checkOrder(map, 'start', panned, 'right', [['upper', 60], ['lower', 75]], options)
  checkOrder(map, 'start', zoomed, 'right', [['near', 30]], options)
  checkOrder(map, 'start', projection(box, 300, 300, fit), 'right', [['near', 15]], options)
  assert.deepEqual([map, options, panned, zoomed], before)
})

test('equidistant namesakes keep id order under fractional zoom, pan and station reordering', () => {
  const stations = [station('start', -4, -5), station('z', -6, -6), station('a', -6, -4)]
  const labels = ['z', 'a'].map(station => ({ station, text: ['Park'] }))
  for (const order of [stations, stations.toReversed()]) {
    const map = { lines: [{ id: 'main' }], stations: order, labels }
    for (const view of [fit, { x: 23.7, y: -19.1, zoom: 1.35 }]) {
      const mapping = projection(box, 317, 203, view)
      const score = 4 * mapping.scale
      checkOrder(map, 'start', mapping, 'left', [['a', score], ['z', score]])
    }
  }
})

test('unknown stations, invalid line indices and invalid directions throw even at a dead end', () => {
  const map = { lines: [{ id: 'main' }], stations: [station('start', 0, 0)] }
  for (const navigate of [arrowCandidates, nextStation]) {
    assert.throws(() => navigate(map, 'missing', transform, 'right'), /station/i)
    for (const line of [-1, 1, 0.5, NaN, Infinity]) {
      assert.throws(() => navigate(map, 'start', transform, 'right', { line }), /line/i)
    }
    for (const direction of ['north', 'toString', undefined, null]) {
      assert.throws(() => navigate(map, 'start', transform, direction), /direction/i)
    }
  }
})
