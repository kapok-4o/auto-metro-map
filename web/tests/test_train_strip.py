"""Exercise the train simulation in the standalone gallery page."""

import functools
from http.server import ThreadingHTTPServer
from pathlib import Path
import tempfile
import threading
from types import SimpleNamespace
import unittest

import ui
from test_wipe_view import browser


SCRIPT = """
function check(condition, message) {
  if (!condition) throw Error(message)
}
function near(value, expected, label) {
  check(Math.abs(value - expected) < 1e-5, label + ': ' + value + ' != ' + expected)
}
function pose(svg, x, y, dx, dy) {
  const train = svg.querySelector('.train-marker')
  check(train?.getBoundingClientRect().width > 0, 'Visible train marker')
  const matrix = svg.getScreenCTM().inverse().multiply(train.getScreenCTM())
  near(matrix.e, x, 'train x')
  near(matrix.f, y, 'train y')
  near(matrix.a, dx, 'heading x')
  near(matrix.b, dy, 'heading y')
}
function seek(input, seconds) {
  input.value = seconds
  input.dispatchEvent(new Event('input', { bubbles: true }))
}
const host = document.querySelector('#trip')
check(host?.querySelector('input[type=range]'), 'Mount the train strip in the gallery')
check(host.innerText.includes('Simulation'), 'Identify the simulation')
check(host.querySelector('.train-next').innerText === 'Quay', 'Show the first destination')
check(host.querySelector('.train-eta').innerText === '4 s', 'Show seconds until arrival')
const route = document.querySelector('#route')
const slider = host.querySelector('input')
check(slider.max === '23' && slider.getAttribute('aria-label'), 'Seek over the whole trip')
pose(route, 2, 4.5, 1, 0)
click(slider)
await waitFor('a real seek', () => slider.valueAsNumber > 0)
near(Math.round(slider.valueAsNumber * 2), 23, 'middle of the trip')
seek(slider, 4)
check(host.innerText.includes('At Quay') && host.innerText.includes('Market'), 'Stop at Quay')
pose(route, 7, 4.5, Math.SQRT1_2, -Math.SQRT1_2)
seek(slider, 10)
pose(route, 8.5, 3, Math.SQRT1_2, -Math.SQRT1_2)
seek(slider, 13)
pose(route, 10, 1.5, 1, 0)
check(host.querySelector('.train-next').innerText === 'Museum', 'No wait at Market')
const toggle = host.querySelector('[data-play]')
click(toggle)
await waitFor('gallery playback', () => toggle.innerText === 'Pause' && slider.valueAsNumber > 13)
click(toggle)
await waitFor('gallery pause', () => toggle.innerText === 'Play')
click(host.querySelector('[data-reset]'))
await waitFor('return to origin', () => slider.valueAsNumber === 0)
pose(route, 2, 4.5, 1, 0)

// Run a second, out-and-back schedule against a controllable browser clock.
const { mountTrainStrip } = await import('../src/widgets/train-strip.js')
let now = 500, id = 0
const frames = new Map(), timers = new Map()
const motion = new EventTarget()
motion.matches = false
const clock = {
  performance: { now: () => now },
  requestAnimationFrame(fn) { frames.set(id, fn); return id++ },
  cancelAnimationFrame(key) { frames.delete(key) },
  setTimeout(fn, delay) { timers.set(id, { fn, due: now + delay }); return id++ },
  clearTimeout(key) { timers.delete(key) },
  matchMedia(query) {
    check(query === '(prefers-reduced-motion: reduce)', 'Observe reduced motion')
    return motion
  },
}
function advance(ms) {
  now += ms
  for (const [key, fn] of [...frames]) {
    frames.delete(key)
    fn(now)
  }
  for (const [key, timer] of [...timers]) {
    if (timer.due > now) continue
    timers.delete(key)
    timer.fn()
  }
}
function pending(frameCount, timerCount = 0) {
  check(frames.size === frameCount && timers.size === timerCount,
    'Unexpected pending callbacks: ' + frames.size + ' frames, ' + timers.size + ' timers')
}
const panel = document.createElement('div')
const layer = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
layer.setAttribute('viewBox', '0 0 12 10')
document.body.append(panel, layer)
const trip = {
  layer, clock,
  stops: [
    { name: 'Dawn', progress: 0, dwellSeconds: 1 },
    { name: 'Hill', progress: .75, travelSeconds: 6, dwellSeconds: 2 },
    { name: 'Cove', progress: .5, travelSeconds: 3, dwellSeconds: 0 },
    { name: 'Bay', progress: 0, travelSeconds: 2 },
  ],
  sample: p => ({ at: [2 + 8 * p, 8 - 6 * p], tangent: [.8, -.6], track: 0 }),
}
const strip = mountTrainStrip(panel, trip)
const range = panel.querySelector('input')
const play = panel.querySelector('[data-play]')
const reset = panel.querySelector('[data-reset]')
function at(seconds, destination, eta) {
  near(range.valueAsNumber, seconds, 'trip time')
  check(panel.querySelector('.train-next').innerText === destination, 'Destination at ' + seconds)
  check(panel.querySelector('.train-eta').innerText === eta + ' s', 'Countdown at ' + seconds)
}
at(0, 'Hill', 7)
pending(0)
play.click()
pending(1)
advance(750)
pose(layer, 2, 8, .8, -.6)
advance(3250)
at(4, 'Hill', 3)
pose(layer, 5, 5.75, .8, -.6)
advance(2999)
at(6.999, 'Hill', 1)
advance(1)
at(7, 'Cove', 5)
check(panel.innerText.includes('At Hill'), 'Stop exactly on arrival')
pose(layer, 8, 3.5, -.8, .6)
advance(1999)
pose(layer, 8, 3.5, -.8, .6)
advance(1)
at(9, 'Cove', 3)
check(!panel.innerText.includes('At Hill'), 'Leave at the end of the dwell')
advance(1500)
pose(layer, 7, 4.25, -.8, .6)
play.click()
pending(0)
advance(3000)
pending(0)
at(10.5, 'Cove', 2)
play.click()
advance(1500)
at(12, 'Bay', 2)
pose(layer, 6, 5, -.8, .6)
advance(1000)
pose(layer, 4, 6.5, -.8, .6)
advance(5000)
at(14, 'Bay', 0)
check(panel.innerText.includes('Final stop') && play.innerText === 'Replay', 'Stop at terminus')
pose(layer, 2, 8, -.8, .6)
pending(0)

play.click()
at(0, 'Hill', 7)
seek(range, 10.25)
pending(1)
advance(250)
at(10.5, 'Cove', 2)
Object.defineProperty(document, 'hidden', { configurable: true, value: true })
document.dispatchEvent(new Event('visibilitychange'))
pending(0)
play.click()
pending(0)
advance(2000)
delete document.hidden
document.dispatchEvent(new Event('visibilitychange'))
pending(0)
at(10.5, 'Cove', 2)
play.click()
reset.click()
pending(0)
at(0, 'Hill', 7)

play.click()
motion.matches = true
motion.dispatchEvent(new Event('change'))
pending(0, 1)
advance(6999)
at(0, 'Hill', 7)
pose(layer, 2, 8, .8, -.6)
advance(1)
pose(layer, 8, 3.5, -.8, .6)
at(7, 'Cove', 5)
advance(5000)
pose(layer, 6, 5, -.8, .6)
pending(0, 1)
strip.destroy()
pending(0)
motion.matches = false
motion.dispatchEvent(new Event('change'))
play.click()
advance(3000)
pending(0)
check(!panel.childElementCount && !layer.querySelector('.train-marker'), 'Remove the mounted view')

const running = mountTrainStrip(panel, trip)
panel.querySelector('[data-play]').click()
pending(1)
running.destroy()
pending(0)
return 'ok'
"""


class TrainStripTest(unittest.TestCase):
    def test_trip(self):
        web = Path(__file__).resolve().parents[1]
        handler = functools.partial(ui.Handler, directory=web)
        args = SimpleNamespace(width=1000, height=800, print=False, timeout=30)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/train-strip.html"
                with tempfile.TemporaryDirectory() as profile, ui.chromium(browser(), profile) as pipe:
                    self.assertEqual(ui.run(pipe, url, SCRIPT, args), "ok")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
