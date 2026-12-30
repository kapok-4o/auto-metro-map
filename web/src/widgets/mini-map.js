const STYLE_ID = 'auto-metro-mini-map-style'
const DEFAULT_STEP = 24

const STYLE = `
.mini-map-track {
  position: relative;
  width: 100%;
  height: 100%;
  overflow: hidden;
  touch-action: none;
  user-select: none;
  background: var(--mini-map-paper, #f8fafc);
  outline: 1px solid var(--mini-map-border, #cbd5e1);
  border-radius: 10px;
  box-sizing: border-box;
}
.mini-map-art {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  overflow: visible;
  pointer-events: none;
}
.mini-map-frame {
  position: absolute;
  display: block;
  padding: 0;
  margin: 0;
  box-sizing: border-box;
  min-width: 2px;
  min-height: 2px;
  border: 2px solid var(--mini-map-frame, #2459c3);
  border-radius: 4px;
  background: color-mix(in srgb, var(--mini-map-frame, #2459c3) 14%, transparent);
  cursor: grab;
  touch-action: none;
  z-index: 1;
}
.mini-map-frame:focus-visible {
  outline: 3px solid var(--mini-map-focus, #f59e0b);
  outline-offset: 2px;
}
.mini-map-frame:active { cursor: grabbing; }
`

function installStyle() {
  if (document.getElementById(STYLE_ID)) return
  const style = document.createElement('style')
  style.id = STYLE_ID
  style.textContent = STYLE
  document.head.append(style)
}

function finite(value, fallback = 0) {
  return Number.isFinite(value) ? value : fallback
}

function view(value) {
  return {
    x: finite(value?.x),
    y: finite(value?.y),
    zoom: finite(value?.zoom, 1) > 0 ? finite(value.zoom, 1) : 1,
  }
}

function size(value) {
  return { width: Math.max(0, finite(value?.width)), height: Math.max(0, finite(value?.height)) }
}

function equalView(a, b) {
  return a.x === b.x && a.y === b.y && a.zoom === b.zoom
}

function parseViewBox(svg) {
  const values = svg.getAttribute('viewBox')?.trim().split(/[ ,]+/).map(Number)
  if (!values || values.length !== 4 || !values.every(Number.isFinite) || values[2] <= 0 || values[3] <= 0) {
    throw new Error('Mini-map needs a positive SVG viewBox')
  }
  return { x: values[0], y: values[1], width: values[2], height: values[3] }
}

function sourceSvg(value) {
  if (value instanceof SVGElement) return value.cloneNode(true)
  if (typeof value !== 'string') throw new TypeError('Mini-map needs an SVG string or element')
  const xml = new DOMParser().parseFromString(value, 'image/svg+xml')
  const svg = xml.querySelector('svg')
  if (!svg) throw new Error('Mini-map SVG is missing its root element')
  return document.importNode(svg, true)
}

function boxFrom(source) {
  const box = parseViewBox(source)
  const origin = source.getAttribute('data-origin')?.trim().split(/[ ,]+/).map(Number)
  const cell = Number(source.getAttribute('data-cell'))
  if (origin?.length === 2 && origin.every(Number.isFinite)) box.origin = [origin[0], origin[1]]
  if (cell > 0 && Number.isFinite(cell)) box.cell = cell
  return box
}

function validBox(value) {
  if (!value || ![value.x, value.y, value.width, value.height].every(Number.isFinite) ||
      value.width <= 0 || value.height <= 0) throw new Error('Mini-map needs a positive map box')
  return { x: value.x, y: value.y, width: value.width, height: value.height }
}

function clamp(value, low, high) {
  return Math.min(high, Math.max(low, value))
}

function mountMiniMap(host, options = {}) {
  if (!(host instanceof HTMLElement)) throw new TypeError('Mini-map host must be an element')
  installStyle()

  let art = sourceSvg(options.svg ?? options.map?.svg ?? options.map)
  const box = validBox(options.box ?? options.bounds ?? options.map?.box ?? boxFrom(art))
  let currentView = view(options.view ?? options.getView?.())
  let mainSize = size(options.viewport ?? options.mainSize ?? options.getViewport?.())
  const step = finite(options.keyboardStep, DEFAULT_STEP)
  const onViewChange = options.onViewChange ?? options.onChange ?? options.setView

  host.replaceChildren()
  host.classList.add('mini-map')
  const track = document.createElement('div')
  track.className = 'mini-map-track'
  track.dataset.miniMapTrack = ''
  track.setAttribute('role', 'img')
  track.setAttribute('aria-label', options.label ?? 'Map overview')

  art.classList.add('mini-map-art')
  art.dataset.miniMapArt = ''
  art.setAttribute('preserveAspectRatio', 'xMidYMid meet')
  art.setAttribute('aria-hidden', 'true')

  const frame = document.createElement('div')
  frame.className = 'mini-map-frame'
  frame.dataset.miniMapFrame = ''
  frame.tabIndex = 0
  frame.setAttribute('role', 'slider')
  frame.setAttribute('aria-label', options.frameLabel ?? 'Visible map area')
  frame.setAttribute('aria-valuemin', '0')
  frame.setAttribute('aria-valuemax', '100')

  track.append(art, frame)
  host.append(track)

  let active

  function overviewGeometry() {
    const rect = track.getBoundingClientRect()
    const scale = Math.min(rect.width / box.width, rect.height / box.height)
    return {
      width: rect.width,
      height: rect.height,
      scale: Number.isFinite(scale) && scale > 0 ? scale : 0,
      left: (rect.width - box.width * scale) / 2,
      top: (rect.height - box.height * scale) / 2,
    }
  }

  function mainScale(at = currentView) {
    if (mainSize.width <= 0 || mainSize.height <= 0) return 0
    return Math.min(mainSize.width / box.width, mainSize.height / box.height) * at.zoom
  }

  // The map's screen centre is offset by view.x/y. Convert the main viewport
  // back into map coordinates, then clip its visible part to the overview.
  function visibleRect(at = currentView) {
    const scale = mainScale(at)
    if (!scale) return { x: box.x, y: box.y, width: box.width, height: box.height }
    const rawWidth = mainSize.width / scale
    const rawHeight = mainSize.height / scale
    const centreX = box.x + box.width / 2 - at.x / scale
    const centreY = box.y + box.height / 2 - at.y / scale
    const width = Math.min(box.width, rawWidth)
    const height = Math.min(box.height, rawHeight)
    return {
      x: clamp(centreX - width / 2, box.x, box.x + box.width - width),
      y: clamp(centreY - height / 2, box.y, box.y + box.height - height),
      width,
      height,
    }
  }

  function render() {
    const geometry = overviewGeometry()
    const rectangle = visibleRect()
    frame.style.left = `${geometry.left + (rectangle.x - box.x) * geometry.scale}px`
    frame.style.top = `${geometry.top + (rectangle.y - box.y) * geometry.scale}px`
    frame.style.width = `${rectangle.width * geometry.scale}px`
    frame.style.height = `${rectangle.height * geometry.scale}px`
    const percentage = ((rectangle.x + rectangle.width / 2 - box.x) / box.width) * 100
    frame.setAttribute('aria-valuenow', String(Math.round(clamp(percentage, 0, 100))))
    frame.setAttribute('aria-valuetext', `Visible map area centered at ${Math.round(rectangle.x + rectangle.width / 2)}, ${Math.round(rectangle.y + rectangle.height / 2)}`)
  }

  function publish(next) {
    const normalized = view(next)
    if (equalView(normalized, currentView)) return false
    currentView = normalized
    render()
    onViewChange?.({ ...currentView })
    return true
  }

  function viewAtCentre(centre, zoom = currentView.zoom) {
    const scale = mainScale({ ...currentView, zoom })
    if (!scale) return { ...currentView, zoom }
    const rawWidth = mainSize.width / scale
    const rawHeight = mainSize.height / scale
    const x = rawWidth >= box.width
      ? box.x + box.width / 2
      : clamp(centre.x, box.x + rawWidth / 2, box.x + box.width - rawWidth / 2)
    const y = rawHeight >= box.height
      ? box.y + box.height / 2
      : clamp(centre.y, box.y + rawHeight / 2, box.y + box.height - rawHeight / 2)
    return { ...currentView, zoom, x: (box.x + box.width / 2 - x) * scale, y: (box.y + box.height / 2 - y) * scale }
  }

  function mapPoint(event) {
    const geometry = overviewGeometry()
    if (!geometry.scale) return { x: box.x + box.width / 2, y: box.y + box.height / 2 }
    const rect = track.getBoundingClientRect()
    return {
      x: clamp(box.x + (event.clientX - rect.left - geometry.left) / geometry.scale, box.x, box.x + box.width),
      y: clamp(box.y + (event.clientY - rect.top - geometry.top) / geometry.scale, box.y, box.y + box.height),
    }
  }

  function begin(event) {
    if (event.button !== 0) return
    event.preventDefault()
    frame.focus()
    const rectangle = visibleRect()
    active = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      startCentre: { x: rectangle.x + rectangle.width / 2, y: rectangle.y + rectangle.height / 2 },
      startView: { ...currentView },
    }
    frame.setPointerCapture(event.pointerId)
  }

  function move(event) {
    if (!active || event.pointerId !== active.pointerId) return
    const geometry = overviewGeometry()
    if (!geometry.scale) return
    const centre = {
      x: active.startCentre.x + (event.clientX - active.startX) / geometry.scale,
      y: active.startCentre.y + (event.clientY - active.startY) / geometry.scale,
    }
    publish(viewAtCentre(centre, active.startView.zoom))
  }

  function release(event) {
    if (active?.pointerId !== event.pointerId) return
    active = undefined
    if (frame.hasPointerCapture(event.pointerId)) frame.releasePointerCapture(event.pointerId)
  }

  function cancel(event) {
    if (!active) return
    event.preventDefault()
    const restore = active.startView
    const pointerId = active.pointerId
    active = undefined
    if (frame.hasPointerCapture(pointerId)) frame.releasePointerCapture(pointerId)
    publish(restore)
  }

  function keyDown(event) {
    if (event.key === 'Escape') {
      if (active) cancel(event)
      return
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return
    const delta = {
      ArrowLeft: [-step, 0], ArrowRight: [step, 0],
      ArrowUp: [0, -step], ArrowDown: [0, step],
    }[event.key]
    if (!delta) return
    event.preventDefault()
    publish({ ...currentView, x: currentView.x + delta[0], y: currentView.y + delta[1] })
  }

  function locate(event) {
    if (event.target instanceof Node && frame.contains(event.target)) return
    publish(viewAtCentre(mapPoint(event)))
  }

  frame.addEventListener('pointerdown', begin)
  frame.addEventListener('pointermove', move)
  frame.addEventListener('pointerup', release)
  frame.addEventListener('pointercancel', cancel)
  frame.addEventListener('keydown', keyDown)
  track.addEventListener('click', locate)

  const observer = new ResizeObserver(() => requestAnimationFrame(render))
  observer.observe(track)
  const mutationObserver = new MutationObserver(() => requestAnimationFrame(render))
  mutationObserver.observe(host, { attributes: true, attributeFilter: ['style', 'class'] })
  const windowResize = () => render()
  window.addEventListener('resize', windowResize)
  render()

  return {
    update(next = {}) {
      if ('view' in next) currentView = view(next.view)
      else if (next.getView) currentView = view(next.getView())
      if ('viewport' in next) mainSize = size(next.viewport)
      else if ('mainSize' in next) mainSize = size(next.mainSize)
      if ('svg' in next || 'map' in next) {
        const replacement = sourceSvg(next.svg ?? next.map)
        replacement.classList.add('mini-map-art')
        replacement.dataset.miniMapArt = ''
        replacement.setAttribute('preserveAspectRatio', 'xMidYMid meet')
        replacement.setAttribute('aria-hidden', 'true')
        art.replaceWith(replacement)
        art = replacement
      }
      render()
    },
    destroy() {
      observer.disconnect()
      mutationObserver.disconnect()
      window.removeEventListener('resize', windowResize)
      frame.removeEventListener('pointerdown', begin)
      frame.removeEventListener('pointermove', move)
      frame.removeEventListener('pointerup', release)
      frame.removeEventListener('pointercancel', cancel)
      frame.removeEventListener('keydown', keyDown)
      track.removeEventListener('click', locate)
      host.replaceChildren()
    },
    element: track,
  }
}

export { mountMiniMap }
