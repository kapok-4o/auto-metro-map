/** @typedef {import('../morph/model.ts').Map} Drawing */
/** @typedef {import('../engine.ts').NewLine} NewLine */

/**
 * Replay confirmed lines in order. Step zero is the base drawing.
 * Step and render must treat cached drawings as read-only. The interval
 * starts after each frame is shown and is measured in milliseconds.
 *
 * @param {HTMLElement} root
 * @param {{base: Drawing, lines: NewLine[], step: (map: Drawing, line: NewLine) => Drawing | Promise<Drawing>,
 *   render: (map: Drawing) => void, interval?: number}} options
 */
export function mountBuildReplay(root, { base, lines, step, render, interval = 1500 }) {
  const view = document.createElement('div')
  view.className = 'build-replay'
  view.innerHTML = `
    <output><span data-position></span> <strong data-line></strong> <span data-name></span></output>
    <input type="range" min="0" step="1" aria-label="Jump to step">
    <div class="replay-buttons">
      <button type="button" data-back>Back</button>
      <button type="button" data-play>Play</button>
      <button type="button" data-next>Next</button>
    </div>
    <span role="status"></span>
    <div role="alert" hidden><span></span> <button type="button" data-retry>Retry</button></div>`
  const find = selector => view.querySelector(selector)
  const badge = find('[data-line]')
  const slider = find('input')
  const back = find('[data-back]')
  const play = find('[data-play]')
  const next = find('[data-next]')
  const error = find('[role=alert]')
  let project, timer

  // One outstanding step per project. A new destination can reuse its result
  // even if the user paused or went back while the layout was running.
  async function extend(p) {
    p.pending = true
    try {
      const map = await step(p.maps[p.index], p.lines[p.index])
      p.maps.push(map)
    } catch {
      p.failed = p.target > p.index
    }
    p.pending = false
    if (p === project && p.target > p.index) update()
  }

  function update() {
    const p = project
    // On a jump, show the longest available prefix up to the destination.
    // Keep the destination on failure so Retry can finish the same jump.
    const index = Math.min(p.target, p.maps.length - 1)
    const changed = p.index !== index
    p.index = index
    const total = p.lines.length
    const line = p.lines[index - 1]
    const loading = !p.failed && index < p.target
    if (index === total || p.failed) p.playing = false

    find('[data-position]').textContent = `Step ${index} of ${total}`
    badge.textContent = line ? line.short : 'Base map'
    badge.style.backgroundColor = line?.color ?? ''
    find('[data-name]').textContent = line?.name ?? ''
    const position = loading ? p.target : index
    slider.value = position
    slider.setAttribute('aria-valuetext', position ? `Step ${position}, ${p.lines[position - 1].short}` : 'Base map')
    slider.disabled = total === 0
    back.disabled = index === 0
    next.disabled = index === total || loading
    play.disabled = index === total
    play.textContent = p.playing ? 'Pause' : 'Play'
    find('[role=status]').textContent = loading ? `Adding ${p.lines[index].short}…` : ''
    error.hidden = !p.failed
    if (p.failed) error.querySelector('span').textContent = `Could not add ${p.lines[index].short}.`

    if (changed) render(p.maps[index])
    if (p !== project) return
    if (loading) {
      if (!p.pending) extend(p)
    } else if (p.playing) {
      timer = setTimeout(() => seek(index + 1, true), interval)
    }
  }

  function seek(target, playing = false) {
    clearTimeout(timer)
    project.target = target
    project.playing = playing
    project.failed = false
    update()
  }

  const events = new AbortController()
  const options = { signal: events.signal }
  back.addEventListener('click', () => seek(project.index - 1), options)
  next.addEventListener('click', () => seek(project.index + 1), options)
  play.addEventListener('click', () => {
    if (project.playing) seek(project.index)
    else seek(project.index + 1, true)
  }, options)
  slider.addEventListener('input', () => seek(slider.valueAsNumber), options)
  find('[data-retry]').addEventListener('click', () => seek(project.target), options)

  function setProject(base, lines) {
    if (events.signal.aborted) return
    project = { maps: [base], lines: lines.slice(), index: -1, pending: false }
    slider.max = lines.length
    seek(0)
  }

  function destroy() {
    clearTimeout(timer)
    events.abort()
    project = null
    view.remove()
  }

  root.replaceChildren(view)
  setProject(base, lines)
  return { setProject, destroy }
}
