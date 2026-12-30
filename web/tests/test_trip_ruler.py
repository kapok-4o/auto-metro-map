"""Measure trips on the standalone gallery page, without a web build."""

from functools import partial
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import tempfile
from threading import Thread
from types import SimpleNamespace
import unittest

from ui import Handler, chromium, run


WEB = Path(__file__).resolve().parents[1]


def browser():
    if configured := os.environ.get("CHROMIUM"):
        return configured
    if cache := os.environ.get("PLAYWRIGHT_BROWSERS_PATH"):
        for name in ("chrome-headless-shell", "headless_shell", "Chromium", "chrome"):
            for candidate in Path(cache).glob(f"chromium*/**/{name}"):
                if candidate.is_file() and os.access(candidate, os.X_OK):
                    return str(candidate)
    for name in ("chrome-headless-shell", "chromium", "google-chrome"):
        if found := shutil.which(name):
            return found
    raise RuntimeError("No installed Chromium found")


EXERCISE = r"""
function check(ok, message) {
  if (!ok) throw Error(message)
}
const root = document.querySelector('#ruler')
check(root?.querySelector('select'), 'Trip ruler did not mount in the gallery')
const find = selector => root.querySelector(selector)
const path = find('[name=path]')
const from = find('[name=from]')
const to = find('[name=to]')
const direction = find('[name=direction]')
const swap = find('[data-swap]')
const clear = find('[data-clear]')

function choose(select, value) {
  check(!select.disabled && select.checkVisibility(), 'Unavailable control: ' + select.name)
  select.value = String(value)
  check(select.value === String(value), 'Missing option in ' + select.name)
  select.dispatchEvent(new Event('change', { bubbles: true }))
}
function near(actual, expected, label, tolerance = 1e-8) {
  check(Math.abs(actual - expected) <= tolerance, label + ': got ' + actual + ', expected ' + expected)
}
function displayedKm(selector) {
  const field = find(selector)
  check(field.checkVisibility() && field.innerText.trim(), 'Missing distance in ' + selector)
  return Number(field.innerText)
}
function trip(order, along, direct) {
  const rows = [...root.querySelectorAll('ol li')]
  check(rows.every(row => row.checkVisibility()), 'Hidden itinerary')
  const indices = rows.map(row => Number(row.dataset.index))
  check(String(indices) === String(order), 'Visit order: ' + indices + ' vs ' + order)
  check(from.value === String(order[0]) && to.value === String(order.at(-1)), 'Selected endpoints')
  check(find('[data-hops]').innerText === String(order.length - 1), 'Stops ridden')
  check(find('[data-count]').innerText === String(order.length), 'Calls including endpoints')
  near(displayedKm('[data-along]'), along, 'Station-to-station km', 0.00051)
  near(displayedKm('[data-direct]'), direct, 'Direct km', 0.00051)
  check(find('output').checkVisibility() && !swap.disabled && !clear.disabled, 'Active measurement')
}

// On the equator a 0.01 degree arc is 1/36000 of the circumference.
const unit = 2 * Math.PI * 6371.0088 / 36000
check(root.innerText.includes('站间估算') && root.innerText.includes('km'), 'Explain the distance and unit')
check(path.options.length === 3 && !direction.checkVisibility(), 'One option per service, no open-line direction')
choose(from, 0)
choose(to, 2)
trip([0, 1, 2], 3 * unit, 3 * unit) // 179.98 to -179.99 via 179.99
const legs = [...root.querySelectorAll('li small')].map(el => el.innerText)
check(legs.join(',') === unit.toFixed(3) + ' km,' + (2 * unit).toFixed(3) + ' km', 'Visible leg distances')
const gates = [...from.options].filter(option => option.text.includes('潮门'))
check(gates.length === 2 && gates[0].text.includes('2') && gates[1].text.includes('4'),
  'Label both calls at the same station by position')
choose(from, 1)
choose(to, 3)
trip([1, 2, 3], 4 * unit, 0)
click(swap)
await waitFor('reversed open trip', () => from.value === '3')
trip([3, 2, 1], 4 * unit, 0)
choose(to, 3)
trip([3], 0, 0)
click(clear)
await waitFor('empty selectors', () => !from.value && !to.value)
check(swap.disabled && clear.disabled && !find('output').checkVisibility() && !find('li'), 'Clear all results')
choose(from, 0)
check(swap.disabled && !clear.disabled && !find('output').checkVisibility(), 'Wait for both endpoints')

choose(path, 1)
check(!from.innerText.includes('栈桥') && from.innerText.includes('沙洲'), 'Keep the branch separate')
choose(from, 1)
choose(to, 2)
trip([1, 2], 2 * unit, 2 * unit)

choose(path, 2)
check(direction.value === 'forward', 'Start a loop in path order')
// The northern leg at 0.015 degrees latitude rounds to the same metres as the equatorial leg.
trip([0, 1, 2, 3, 4, 5], 7 * unit, 0)
click(swap)
await waitFor('reverse full lap', () => from.value === '5')
trip([5, 4, 3, 2, 1, 0], 7 * unit, 0)
choose(direction, 'forward')
choose(from, 4)
choose(to, 1)
// Two perpendicular arcs of 0.01 and 0.02 degrees meet at the first stop.
const rad = Math.PI / 18000
const across = 6371.0088 * Math.acos(Math.cos(rad) * Math.cos(2 * rad))
trip([4, 0, 1], 3 * unit, across)
choose(direction, 'reverse')
trip([4, 3, 2, 1], 4 * unit, across)
click(swap)
await waitFor('reverse the same stretch of loop', () => from.value === '1' && direction.value === 'forward')
trip([1, 2, 3, 4], 4 * unit, across)
choose(direction, 'reverse')
trip([1, 0, 4], 3 * unit, across)
choose(to, 1)
trip([1], 0, 0)
choose(path, 0)
check(!direction.checkVisibility() && from.options.length === 6, 'Restore the open path')

const { measureTrip } = await import('../src/widgets/trip-ruler.js')
const a = { id: 'a', lat: 0, lon: 0, at: [0, 0] }
const b = { id: 'b', lat: 0, lon: 0.01, at: [500, 500] }
const c = { id: 'c', lat: 0, lon: 0, at: [900, 0] }
const calls = Object.freeze([a, b, a, c])
const out = measureTrip(calls, 0, 3)
near(out.alongKm, 2 * unit, 'Unrounded out-and-back distance')
near(out.directKm, 0, 'Coincident coordinates with different station IDs')
check(out.hops === 3, 'Zero-length legs are still stops')
near(measureTrip(calls, 2, 3).alongKm, 0, 'The later occurrence starts past the turn')
near(measureTrip([a, b, a], 0, 2).alongKm, 2 * unit, 'Explicit return to the first station')
const polar = [{ ...a, lat: 60 }, { ...b, lat: 60, lon: 180 }]
near(measureTrip(polar, 0, 1).directKm, 6000 * unit, '60 degree arc via the pole')
return 'passed'
"""


class TripRulerTest(unittest.TestCase):
    def test_gallery(self):
        args = SimpleNamespace(width=1280, height=800, print=False, timeout=40)
        with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=WEB)) as server:
            worker = Thread(target=server.serve_forever, daemon=True)
            worker.start()
            try:
                page = f"http://127.0.0.1:{server.server_port}/gallery/trip-ruler.html"
                with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, chromium(browser(), profile) as pipe:
                    self.assertEqual(run(pipe, page, EXERCISE, args), "passed")
            finally:
                server.shutdown()
                worker.join()


if __name__ == "__main__":
    unittest.main()
