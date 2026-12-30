// Express both boxes in cells relative to the first origin. Keep large grid
// coordinates out of SVG's screen transforms, as in view.ts's reframe().
function drawing({ svg, box, label }, [ox, oy]) {
  const { x, y, width, height, origin: [u, v] = [0, 0], cell = 40 } = box
  if (![x, y, width, height, u, v, cell].every(Number.isFinite) || Math.min(width, height, cell) <= 0) {
    throw new Error('Invalid map box')
  }
  const root = new DOMParser().parseFromString(svg, 'image/svg+xml').documentElement
  if (root.localName !== 'svg') throw new Error('Invalid SVG map')
  const map = document.importNode(root, true)
  const layer = document.createElement('div')
  layer.className = 'wipe-layer'
  layer.setAttribute('aria-hidden', 'true')
  layer.append(map)
  const dx = u - ox, dy = v - oy
  return {
    label, layer,
    left: dx + x / cell, top: dy + y / cell,
    right: dx + (x + width) / cell, bottom: dy + (y + height) / cell,
    fit(left, top, w, h) {
      map.setAttribute('viewBox', [(left - dx) * cell, (top - dy) * cell, w * cell, h * cell].join(' '))
      map.setAttribute('preserveAspectRatio', 'xMidYMid meet')
      map.setAttribute('width', '100%')
      map.setAttribute('height', '100%')
    },
  }
}

/** Mount two trusted local drawings, each { svg: string, box: Box from view.ts, label?: string }. */
export function mountWipeView(host, before, after) {
  const origin = before.box.origin ?? [0, 0]
  const a = drawing({ label: 'Before', ...before }, origin)
  const b = drawing({ label: 'After', ...after }, origin)
  const x = Math.min(a.left, b.left), y = Math.min(a.top, b.top)
  const width = Math.max(a.right, b.right) - x
  const height = Math.max(a.bottom, b.bottom) - y
  for (const map of [a, b]) map.fit(x, y, width, height)

  const view = document.createElement('div')
  view.className = 'wipe-view'
  view.innerHTML = `
    <style>
      .wipe-controls { display: grid; grid-template-columns: 1fr auto 1fr; align-items: center; }
      .wipe-right { text-align: right; }
      .wipe-stage {
        position: relative; width: 100%; overflow: hidden;
        touch-action: pan-y pinch-zoom; user-select: none; cursor: ew-resize;
      }
      .wipe-stage:focus-visible { outline: 3px solid #275ad5; outline-offset: -3px; }
      .wipe-layer { position: absolute; inset: 0; background: var(--wipe-paper, white); }
      .wipe-layer > svg { display: block; }
      .wipe-layer + .wipe-layer { clip-path: inset(0 calc(100% - var(--wipe)) 0 0); }
      .wipe-divider {
        position: absolute; top: 0; bottom: 0; left: var(--wipe); transform: translateX(-50%);
        width: 2px; background: #172335; box-shadow: 0 0 0 1px white; pointer-events: none;
      }
      .wipe-divider::before {
        content: '‹ ›'; position: absolute; left: 50%; top: 50%; transform: translate(-50%, -50%);
        width: 40px; border-radius: 50%; background: #172335; color: white; text-align: center;
        font: 600 24px/40px system-ui; box-shadow: 0 0 0 2px white, 0 2px 8px #17233540;
      }
    </style>
    <div class="wipe-controls">
      <span class="wipe-left"></span>
      <button type="button"><span aria-hidden="true">⇄</span> Swap sides</button>
      <span class="wipe-right"></span>
    </div>
    <div class="wipe-stage" role="slider" tabindex="0" aria-label="Map divider"
         aria-valuemin="0" aria-valuemax="100">
      <div class="wipe-divider" aria-hidden="true"></div>
    </div>`
  const slider = view.querySelector('.wipe-stage')
  const leftLabel = view.querySelector('.wipe-left')
  const rightLabel = view.querySelector('.wipe-right')
  slider.style.aspectRatio = width + ' / ' + height
  let left = a, right = b
  slider.prepend(right.layer, left.layer)

  let value = 50
  function setPosition(percent) {
    value = Math.max(0, Math.min(100, Math.round(percent)))
    slider.style.setProperty('--wipe', value + '%')
    leftLabel.textContent = left.label + ' ' + value + '%'
    rightLabel.textContent = right.label + ' ' + (100 - value) + '%'
    slider.setAttribute('aria-valuenow', value)
    slider.setAttribute('aria-valuetext', leftLabel.textContent + ' on the left, ' + rightLabel.textContent + ' on the right')
  }

  view.querySelector('button').addEventListener('click', () => {
    [left, right] = [right, left]
    slider.prepend(right.layer)
    setPosition(value)
  })
  slider.addEventListener('keydown', event => {
    switch (event.key) {
      case 'ArrowLeft': case 'ArrowDown': setPosition(value - 1); break
      case 'ArrowRight': case 'ArrowUp': setPosition(value + 1); break
      case 'Home': setPosition(0); break
      case 'End': setPosition(100); break
      default: return
    }
    event.preventDefault()
  })
  function move(event) {
    const rect = slider.getBoundingClientRect()
    setPosition((event.clientX - rect.left) * 100 / rect.width)
  }
  slider.addEventListener('pointerdown', event => {
    if (!event.isPrimary || event.button !== 0) return
    slider.focus({ preventScroll: true })
    slider.setPointerCapture(event.pointerId)
    move(event)
  })
  slider.addEventListener('pointermove', event => {
    if (slider.hasPointerCapture(event.pointerId)) move(event)
  })
  setPosition(value)
  host.replaceChildren(view)
}
