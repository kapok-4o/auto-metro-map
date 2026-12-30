// Import this module once, then assign a finished morph/model.ts Map to
// <auto-metro-map>. Listen for station-select on the host or an ancestor.
const SVG = 'http://www.w3.org/2000/svg'
const CELL = 40

const styles = `
  :host {
    display: grid;
    grid-template: minmax(0, 1fr) auto / minmax(0, 1fr);
    background: white;
  }
  :host([hidden]) { display: none }
  svg, small, [role="alert"] {
    all: initial;
    display: block;
    font: 600 12px/1.4 system-ui, sans-serif;
    color: #203346;
  }
  svg { width: 100%; height: 100%; overflow: hidden; stroke-linejoin: round; stroke-linecap: round }
  polyline { fill: none }
  circle, text { cursor: pointer }
  circle { fill: white; stroke: #203346; stroke-width: 3 }
  circle:hover, circle:focus-visible { fill: #ffcf4a; stroke-width: 4 }
  text { fill: #203346; stroke: white; stroke-width: 3; paint-order: stroke fill }
  text:hover { text-decoration: underline }
  small { padding: 6px 14px; color: #536377; font-weight: 400; overflow-wrap: anywhere }
  [role="alert"] { color: #a51b30; padding: 16px; font-size: 14px }
`

function append(parent, tag, attrs) {
  const node = document.createElementNS(SVG, tag)
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value)
  parent.append(node)
  return node
}

function point(at) {
  if (!Array.isArray(at) || at.length !== 2 || !at.every(Number.isFinite)) {
    throw Error('Invalid coordinates')
  }
  return [at[0] * CELL, at[1] * CELL]
}

function references(indices, table, kind) {
  if (!Array.isArray(indices) || indices.some(i => !Number.isInteger(i) || i < 0 || i >= table.length)) {
    throw Error('Invalid ' + kind + ' reference')
  }
}

// Offset shared tracks perpendicular to travel, including at bends.
function lane(points, offset) {
  if (!offset) return points
  const normals = points.slice(1).map(([x, y], i) => {
    const dx = x - points[i][0], dy = y - points[i][1]
    const length = Math.hypot(dx, dy) || 1
    return [-dy / length, dx / length]
  })
  return points.map(([x, y], i) => {
    const a = normals[i - 1] ?? normals[0], b = normals[i] ?? normals.at(-1)
    const scale = offset / Math.max(.25, 1 + a[0] * b[0] + a[1] * b[1])
    return [x + (a[0] + b[0]) * scale, y + (a[1] + b[1]) * scale]
  })
}

function draw({ name, lines, tracks, stations, labels, links = [], station_groups = [] }) {
  const svg = document.createElementNS(SVG, 'svg')
  svg.setAttribute('aria-label', name)
  if (![lines, tracks, stations, labels, links, station_groups].every(Array.isArray)) {
    throw Error('Expected map data in arrays')
  }
  for (const line of lines) {
    if (!line || !CSS.supports('color', line.color)) throw Error('Invalid line color')
  }
  const ids = new Set()
  for (const station of stations) {
    if (typeof station?.id !== 'string' || !station.id.trim()) throw Error('Invalid station ID')
    ids.add(station.id)
    references(station.lines, lines, 'station line')
  }
  for (const pair of links) {
    references(pair, stations, 'walking transfer')
    if (pair.length !== 2) throw Error('Invalid walking transfer')
    append(svg, 'polyline', {
      points: pair.map(i => point(stations[i].at)).join(' '),
      stroke: '#798693', 'stroke-width': 2, 'stroke-dasharray': '4 6',
    })
  }
  for (const track of tracks) {
    references(track.lines, lines, 'track line')
    const points = track.points.map(point)
    if (points.length < 2 || !track.lines.length) throw Error('Invalid track')
    track.lines.forEach((index, i) => {
      const offset = (i - (track.lines.length - 1) / 2) * 7
      append(svg, 'polyline', {
        points: lane(points, offset).join(' '), 'data-line': index, stroke: lines[index].color, 'stroke-width': 6,
      })
    })
  }
  for (const group of station_groups) {
    references(group, stations, 'station group')
    if (group.length < 2 || group.some(i => stations[i].id !== stations[group[0]].id)) {
      throw Error('Invalid station group')
    }
    const points = group.map(i => point(stations[i].at)).join(' ')
    append(svg, 'polyline', { points, stroke: '#203346', 'stroke-width': 12 })
    append(svg, 'polyline', { points, stroke: 'white', 'stroke-width': 6 })
  }

  const names = new Map()
  for (const { station, text, at, angle, anchor, font_scale = 1, bilingual } of labels) {
    if (!ids.has(station)) throw Error('Invalid station label reference')
    if (!Array.isArray(text) || !text.every(row => typeof row === 'string') ||
        !Number.isFinite(angle) || !Number.isFinite(font_scale) || font_scale <= 0 ||
        !['start', 'middle', 'end'].includes(anchor)) throw Error('Invalid station label')
    const [x, y] = point(at)
    const size = .3 * CELL * font_scale
    const label = append(svg, 'text', {
      'data-station-id': station, 'text-anchor': anchor, transform: `rotate(${angle} ${x} ${y})`,
    })
    text.forEach((row, i) => {
      append(label, 'tspan', {
        x, y: y + i * size * 1.15, 'font-size': bilingual && i === 1 ? size * .67 : size,
      }).textContent = row
    })
    names.set(station, text.join(' '))
  }
  for (const { id, at, lines } of stations) {
    const [cx, cy] = point(at)
    append(svg, 'circle', {
      cx, cy, r: lines.length > 1 ? 10 : 6, 'data-station-id': id,
      tabindex: 0, role: 'button', 'aria-label': names.get(id) || id,
    })
  }
  return svg
}

// Hidden ancestors give getBBox() an empty drawing. Once visible, measure
// the rotated labels too, then let the viewBox handle all further resizes.
function fit(svg) {
  if (!svg.getClientRects().length) return false
  const { x, y, width, height } = svg.getBBox()
  const pad = CELL / 2
  svg.setAttribute('viewBox', [x - pad, y - pad, width + pad * 2, height + pad * 2].join(' '))
  return true
}

export class AutoMetroMap extends HTMLElement {
  #map
  #pendingFit
  #style = document.createElement('style')

  constructor() {
    super()
    this.attachShadow({ mode: 'open' })
    this.#style.textContent = styles
  }

  /** @param {import('../morph/model.ts').Map} map */
  set map(map) {
    this.#map = map
    if (this.isConnected) this.#render()
  }

  get map() { return this.#map }

  connectedCallback() {
    // A host can assign the property before this module finishes loading.
    if (Object.hasOwn(this, 'map')) {
      this.#map = this.map
      delete this.map
    }
    this.shadowRoot.addEventListener('click', this)
    this.shadowRoot.addEventListener('keydown', this)
    this.#render()
  }

  disconnectedCallback() {
    this.#cancelFit()
    this.shadowRoot.removeEventListener('click', this)
    this.shadowRoot.removeEventListener('keydown', this)
  }

  #cancelFit() {
    this.#pendingFit?.disconnect()
    this.#pendingFit = undefined
  }

  handleEvent(event) {
    const target = event.target.closest('[data-station-id]')
    if (!target) return
    if (event.type === 'keydown') {
      if (event.key !== 'Enter' && event.key !== ' ') return
      event.preventDefault()
      if (event.repeat) return
    }
    this.dispatchEvent(new CustomEvent('station-select', {
      bubbles: true, composed: true, detail: { stationId: target.dataset.stationId },
    }))
  }

  #render() {
    this.#cancelFit()
    const root = this.shadowRoot
    root.replaceChildren(this.#style)
    if (this.#map == null) return
    try {
      const svg = draw(this.#map)
      const credit = document.createElement('small')
      credit.textContent = this.#map.attribution
      root.append(svg, credit)
      if (!fit(svg)) {
        this.#pendingFit = new ResizeObserver(() => {
          if (fit(svg)) this.#cancelFit()
        })
        this.#pendingFit.observe(this)
      }
    } catch (error) {
      const alert = document.createElement('div')
      alert.setAttribute('role', 'alert')
      alert.textContent = 'Cannot display map. ' + error.message
      root.replaceChildren(this.#style, alert)
    }
  }
}

customElements.define('auto-metro-map', AutoMetroMap)
