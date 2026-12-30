function timetable(stops) {
  if (stops.length < 2) throw new RangeError('A trip needs at least two stops')
  let departure = 0
  return stops.map(({ name, progress, travelSeconds = 0, dwellSeconds = 0 }, i) => {
    if (!Number.isFinite(progress) || progress < 0 || progress > 1) {
      throw new RangeError('Stop progress must be between 0 and 1')
    }
    if (!Number.isFinite(travelSeconds) || (i === 0 ? travelSeconds !== 0 : travelSeconds <= 0)
        || !Number.isFinite(dwellSeconds) || dwellSeconds < 0) {
      throw new RangeError('Invalid travel or dwell time')
    }
    const arrival = departure + travelSeconds * 1000
    departure = arrival + dwellSeconds * 1000
    if (!Number.isFinite(departure)) throw new RangeError('Trip duration must be finite')
    return { name, progress, arrival, departure }
  })
}

function timestamp(ms) {
  const seconds = Math.floor(ms / 1000)
  return Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0')
}

// In particular, don't announce the same destination on every animation frame.
function setText(node, text) {
  if (node.textContent !== text) node.textContent = text
}

/**
 * Mount playback controls in host and the marker in an SVG layer in map grid units.
 * Stops give { name, progress, travelSeconds (from previous), dwellSeconds }.
 * sample(progress) follows createTrainPose's [0, 1] distance and { at, tangent }
 * contract. Decreasing progress travels backwards along the sampled geometry.
 * The trip ends on arrival at the final stop. clock supplies browser timing APIs.
 */
export function mountTrainStrip(host, { layer, stops, sample, clock = window }) {
  const trip = timetable(stops)
  const duration = trip.at(-1).arrival
  const totalTime = timestamp(duration)
  const motion = clock.matchMedia('(prefers-reduced-motion: reduce)')
  const events = new AbortController()
  const options = { signal: events.signal }
  const marker = document.createElementNS('http://www.w3.org/2000/svg', 'g')
  marker.classList.add('train-marker')
  marker.setAttribute('aria-hidden', 'true')
  marker.innerHTML = `
    <circle r=".49" fill="#182d42" stroke="white" stroke-width=".09"/>
    <path d="M.31 0 L-.21 -.25 L-.12 0 L-.21 .25 Z" fill="#ffcd66"/>`
  const strip = document.createElement('div')
  strip.className = 'train-strip'
  strip.innerHTML = `
    <div class="train-info">
      <span class="train-simulation">Simulation</span>
      <div aria-live="polite">
        <span class="train-label"></span>
        <strong class="train-next"></strong>
      </div>
      <strong class="train-eta"></strong>
      <span class="train-status"></span>
    </div>
    <div class="train-controls">
      <button type="button" data-play></button>
      <button type="button" data-reset>Reset</button>
      <input type="range" min="0" step="any" aria-label="Trip time">
      <span class="train-time"></span>
    </div>`
  const play = strip.querySelector('[data-play]')
  const range = strip.querySelector('input')
  const label = strip.querySelector('.train-label')
  const destination = strip.querySelector('.train-next')
  const eta = strip.querySelector('.train-eta')
  const status = strip.querySelector('.train-status')
  const time = strip.querySelector('.train-time')
  range.max = duration / 1000

  let elapsed = 0, playing = false, start = 0
  let frame = null, timer = null
  function cancel() {
    if (frame !== null) clock.cancelAnimationFrame(frame)
    if (timer !== null) clock.clearTimeout(timer)
    frame = timer = null
  }

  function render(ms) {
    cancel()
    elapsed = Math.max(0, Math.min(ms, duration))
    // An arrival belongs to the new stop, including an immediate departure.
    const i = trip.findLastIndex(stop => stop.arrival <= elapsed)
    const stop = trip[i], next = trip[i + 1]
    if (!next) playing = false
    let progress = stop.progress
    if (next && elapsed > stop.departure && !motion.matches) {
      const fraction = (elapsed - stop.departure) / (next.arrival - stop.departure)
      progress += fraction * (next.progress - stop.progress)
    }
    const { at: [x, y], tangent: [dx, dy] } = sample(progress)
    const leg = next ? i : i - 1
    const sign = trip[leg + 1].progress < trip[leg].progress ? -1 : 1
    const angle = Math.atan2(sign * dy, sign * dx) * 180 / Math.PI
    marker.setAttribute('transform', `translate(${x} ${y}) rotate(${angle})`)

    const remaining = next ? Math.ceil((next.arrival - elapsed) / 1000) : 0
    const dwell = Math.ceil((stop.departure - elapsed) / 1000)
    setText(label, next ? 'Next stop' : 'Final stop')
    setText(destination, (next ?? stop).name)
    setText(eta, remaining + ' s')
    if (!next) setText(status, 'Arrived')
    else if (motion.matches) setText(status, `At ${stop.name} · Station steps`)
    else if (dwell > 0) setText(status, `At ${stop.name} · Departs in ${dwell} s`)
    else setText(status, 'In transit')
    setText(play, playing ? 'Pause' : next ? 'Play' : 'Replay')
    range.valueAsNumber = elapsed / 1000
    const stamp = timestamp(elapsed) + ' / ' + totalTime
    if (time.textContent !== stamp) {
      time.textContent = stamp
      range.setAttribute('aria-valuetext', stamp)
    }

    if (!playing) return
    // Reduced motion advances by whole station snapshots, without animation frames.
    if (motion.matches) timer = clock.setTimeout(tick, Math.ceil(next.arrival - elapsed))
    else frame = clock.requestAnimationFrame(tick)
  }

  // Use a single time origin so dropped frames and long dwells never add drift.
  function tick() {
    frame = timer = null
    render(clock.performance.now() - start)
  }
  function pause() {
    if (!playing) return
    playing = false
    render(clock.performance.now() - start)
  }
  function seek(ms) {
    start = clock.performance.now() - ms
    render(ms)
  }
  play.addEventListener('click', () => {
    if (playing) return pause()
    if (document.hidden) return
    playing = true
    seek(elapsed === duration ? 0 : elapsed)
  }, options)
  strip.querySelector('[data-reset]').addEventListener('click', () => {
    playing = false
    seek(0)
  }, options)
  range.addEventListener('input', () => seek(range.valueAsNumber * 1000), options)
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) pause()
  }, options)
  motion.addEventListener('change', () => render(playing ? clock.performance.now() - start : elapsed), options)

  render(0)
  host.replaceChildren(strip)
  layer.append(marker)
  return {
    destroy() {
      events.abort()
      cancel()
      strip.remove()
      marker.remove()
    },
  }
}
