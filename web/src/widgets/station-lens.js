// Leave enough room for a visible leader when a rim would cross an edge.
function place(point, span, radius) {
  // Resizing can put a locked point beyond the stage. Clamp only the frame.
  if (point < 1.1 * radius) return Math.max(0, point) + 1.25 * radius
  if (point > span - 1.1 * radius) return Math.min(span, point) - 1.25 * radius
  return point
}

/** Mount a trusted, static SVG drawing with view.ts grid metadata and an optional initial view. */
export function mountStationLens(host, { svg, view = { x: 0, y: 0, zoom: 1 } }) {
  const [ox, oy] = (svg.dataset.origin ?? '0 0').trim().split(/\s+/).map(Number)
  const cell = Number(svg.dataset.cell ?? 40)
  const root = document.createElement('div')
  root.className = 'station-lens'
  root.innerHTML = `
    <style>
      .lens-tools, .lens-factors { display: flex; align-items: center; gap: 6px; }
      .lens-state { margin-right: auto; }
      .lens-stage {
        position: relative; overflow: hidden; height: clamp(320px, 60vh, 560px);
        background: white; touch-action: pan-y pinch-zoom; user-select: none; cursor: crosshair;
      }
      .lens-stage:focus-visible { outline: 3px solid #1265c3; outline-offset: -3px; }
      .lens-scene, .lens-scene > svg, .lens-guide, .lens-glass > svg {
        position: absolute; inset: 0; width: 100%; height: 100%;
      }
      .lens-guide, .lens-glass { position: absolute; pointer-events: none; }
      .lens-guide[hidden] { display: none; }
      .lens-guide { stroke: #142c48; stroke-width: 2; fill: white; }
      .lens-glass {
        transform: translate(-50%, -50%); border-radius: 50%; overflow: hidden; background: white;
        box-shadow: 0 0 0 3px #142c48, 0 0 0 5px white, 0 6px 24px #10284140;
      }
      .lens-stage[data-locked=true] .lens-glass { box-shadow: 0 0 0 4px #1265c3, 0 0 0 6px white, 0 6px 24px #10284140; }
    </style>
    <div class="lens-tools">
      <span class="lens-state" role="status"></span>
      <div class="lens-factors" role="group" aria-label="Magnification">
        <button type="button" data-factor="2">2×</button>
        <button type="button" data-factor="3">3×</button>
        <button type="button" data-factor="4">4×</button>
      </div>
      <button type="button" class="lens-close">Close</button>
    </div>
    <div class="lens-stage" tabindex="0" role="region" aria-label="Station map with magnifier">
      <div class="lens-scene"></div>
      <svg class="lens-guide" aria-hidden="true" hidden>
        <line/><circle r="4"/>
      </svg>
      <div class="lens-glass" aria-hidden="true" hidden></div>
    </div>`
  const stage = root.querySelector('.lens-stage')
  const scene = root.querySelector('.lens-scene')
  const glass = root.querySelector('.lens-glass')
  const guide = root.querySelector('.lens-guide')
  const line = guide.querySelector('line')
  const dot = guide.querySelector('circle')
  const status = root.querySelector('.lens-state')
  const close = root.querySelector('.lens-close')
  const factors = root.querySelectorAll('[data-factor]')
  scene.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.zoom})`
  scene.append(svg)
  const detail = svg.cloneNode(true)
  detail.removeAttribute('id')
  for (const element of detail.querySelectorAll('[id]')) element.removeAttribute('id')
  glass.append(detail)
  host.replaceChildren(root)

  // Keep the anchor in the drawing's own units. getScreenCTM includes the
  // negative viewBox, xMidYMid meet margins, and the scene's pan and zoom.
  let anchor = null
  let locked = false
  let factor = 3
  let touch = null
  function pointAt(x, y) {
    return new DOMPoint(x, y).matrixTransform(svg.getScreenCTM().inverse())
  }
  function render() {
    stage.dataset.locked = String(locked)
    const state = locked ? 'Locked' : anchor ? 'Following' : 'Lens off'
    if (status.textContent !== state) status.textContent = state
    close.disabled = glass.hidden = !anchor
    if (!anchor) {
      guide.setAttribute('hidden', '')
      delete stage.dataset.gridX
      delete stage.dataset.gridY
      return
    }
    stage.dataset.gridX = ox + anchor.x / cell
    stage.dataset.gridY = oy + anchor.y / cell
    const rect = stage.getBoundingClientRect()
    if (!rect.width || !rect.height) return
    const matrix = svg.getScreenCTM()
    const point = anchor.matrixTransform(matrix)
    const x = point.x - rect.left, y = point.y - rect.top
    // Match the actual CSS diameter exactly, even on fractional layouts.
    const radius = Math.floor(Math.min(128, .28 * rect.width, .28 * rect.height))
    const cx = place(x, rect.width, radius), cy = place(y, rect.height, radius)
    glass.style.left = cx + 'px'
    glass.style.top = cy + 'px'
    glass.style.width = glass.style.height = 2 * radius + 'px'
    const half = radius / (matrix.a * factor)
    detail.setAttribute('viewBox', [anchor.x - half, anchor.y - half, 2 * half, 2 * half].join(' '))
    guide.toggleAttribute('hidden', cx === x && cy === y)
    if (cx !== x || cy !== y) {
      const ratio = radius / Math.hypot(x - cx, y - cy)
      line.setAttribute('x1', x)
      line.setAttribute('y1', y)
      line.setAttribute('x2', cx + (x - cx) * ratio)
      line.setAttribute('y2', cy + (y - cy) * ratio)
      dot.setAttribute('cx', x)
      dot.setAttribute('cy', y)
    }
  }
  function magnify(value) {
    factor = value
    for (const button of factors) button.setAttribute('aria-pressed', Number(button.dataset.factor) === factor)
    render()
  }
  function dismiss() {
    touch = null
    locked = false
    anchor = null
    render()
  }
  for (const button of factors) button.addEventListener('click', () => magnify(Number(button.dataset.factor)))
  close.addEventListener('click', dismiss)

  function follow(event) {
    if (locked || (event.pointerType === 'touch' && touch !== event.pointerId)) return
    anchor = pointAt(event.clientX, event.clientY)
    render()
  }
  stage.addEventListener('pointermove', follow)
  stage.addEventListener('pointerdown', event => {
    if (!event.isPrimary || event.button !== 0) return
    if (event.pointerType === 'touch') touch = event.pointerId
    follow(event)
  })
  stage.addEventListener('pointerup', event => {
    if (touch === event.pointerId) touch = null
  })
  stage.addEventListener('pointercancel', event => {
    if (event.pointerType === 'touch' && touch !== event.pointerId) return
    touch = null
    if (!locked) dismiss()
  })
  stage.addEventListener('pointerleave', () => {
    if (!locked) dismiss()
  })
  // Native clicks cover both mouse and tap, and exclude canceled touch gestures.
  stage.addEventListener('click', event => {
    anchor = pointAt(event.clientX, event.clientY)
    locked = !locked
    render()
  })
  root.addEventListener('keydown', event => {
    if (event.ctrlKey || event.metaKey || event.altKey) return
    const rect = stage.getBoundingClientRect()
    const center = anchor ?? pointAt(rect.left + rect.width / 2, rect.top + rect.height / 2)
    const step = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key]
    if (step) {
      const a = pointAt(rect.left, rect.top), b = pointAt(rect.right, rect.bottom)
      anchor = new DOMPoint(
        Math.max(a.x, Math.min(b.x, center.x + step[0] * cell)),
        Math.max(a.y, Math.min(b.y, center.y + step[1] * cell)))
      locked = true
    } else if (event.key === 'Escape') {
      dismiss()
      event.preventDefault()
      return
    } else if (event.target === stage && (event.key === 'Enter' || event.key === ' ')) {
      anchor = center
      locked = !locked
    } else return
    event.preventDefault()
    render()
  })
  magnify(factor)
  const observer = new ResizeObserver(render)
  observer.observe(stage)
  return () => {
    observer.disconnect()
    root.remove()
  }
}
