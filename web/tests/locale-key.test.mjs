import assert from 'node:assert/strict'
import { test } from 'node:test'
import { parseNetwork } from '../src/network.ts'

const key31 = 'en' + 'a'.repeat(29)
const prefix = key31 + 'b'
const north = prefix + 'north'
const south = prefix + 'south'

function network(reverse = false) {
  function names(a, b) {
    return reverse ? { [south]: b, [north]: a } : { [north]: a, [south]: b }
  }

  return {
    name: 'Bay', names: names('Bay 🚇', 'Bay 🚋'),
    stations: [
      { id: 'a', name: 'Pier', lon: 0, lat: 0 },
      { id: 'b', name: 'Park', lon: 1, lat: 1, names: names('Park 🌳', 'Park 🌲') },
    ],
    lines: [{ id: 'l', name: 'Loop', color: '#224466', paths: [['a', 'b']] }],
    water: [{ kind: 'river', name: 'Run', points: [[0, 1], [1, 0]], names: names('Run 🐟', 'Run 🐠') }],
  }
}

const dictionaries = [
  ['names', n => n.names],
  ['stations[1].names', n => n.stations[1].names],
  ['water[0].names', n => n.water[0].names],
]

test('locale keys sharing 32 characters retain both translations in either order', () => {
  for (const reverse of [false, true]) {
    const input = network(reverse)
    const parsed = parseNetwork(JSON.stringify(input))
    for (const [field, names] of dictionaries) {
      assert.deepEqual(names(parsed), names(input), field)
    }
  }
})

for (const [field, names] of dictionaries) {
  function reject(key, value, expectedField) {
    const input = network()
    names(input)[key] = value
    assert.throws(() => parseNetwork(JSON.stringify(input)), { code: 'string', field: expectedField })
  }

  test(`${field} reports at most 32 key characters for non-string translations`, () => {
    reject(key31, null, `${field}.${key31}`)
    reject(prefix, false, `${field}.${prefix}`)
    reject(prefix + 'c', 42, `${field}.${prefix}`)
  })

  test(`${field} distinguishes unpaired surrogates in keys from those in translations`, () => {
    for (const surrogate of ['\ud800', '\udc00']) {
      // Even the part of a key omitted from diagnostics must be validated.
      reject(prefix + surrogate, 'Bay', field)
      reject(north, 'Bay ' + surrogate, `${field}.${prefix}`)
    }
  })
}
