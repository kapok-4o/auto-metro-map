function cellCode(column, row) {
  let letters = ''
  for (let i = column; i >= 0; i = Math.floor(i / 26) - 1) {
    letters = String.fromCharCode(65 + i % 26) + letters
  }
  return letters + (row + 1)
}

// Compare in station coordinates. Scaling a fractional boundary back to an
// index and flooring can send a station on the line to the preceding cell.
function axisIndex(offset, length, count, origin, cell) {
  const start = origin + offset / cell
  const end = origin + (offset + length) / cell
  const span = length / cell
  return value => {
    if (!(value >= start && value <= end)) return -1
    let lo = 0, hi = count
    while (hi - lo > 1) {
      const mid = Math.floor((lo + hi) / 2)
      if (value < start + mid * span / count) hi = mid
      else lo = mid
    }
    return lo
  }
}

/** Index station.at grid coordinates against a fixed Box from view.ts, in drawing units. */
export function buildStationIndex({ box, stations, columns, rows }) {
  const { x, y, width, height, origin: [ox, oy] = [0, 0], cell = 40 } = box
  if (![x, y, width, height, ox, oy, cell].every(Number.isFinite) || Math.min(width, height, cell) <= 0) {
    throw new RangeError('Invalid map box')
  }
  if (![columns, rows].every(n => Number.isSafeInteger(n) && n > 0)) throw new RangeError('Invalid grid size')

  const cells = new Map()
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < columns; c++) {
      cells.set(cellCode(c, r), {
        x: x + c * width / columns, y: y + r * height / rows,
        width: width / columns, height: height / rows, stations: [],
      })
    }
  }

  const columnAt = axisIndex(x, width, columns, ox, cell)
  const rowAt = axisIndex(y, height, rows, oy, cell)
  const outside = []
  const entries = stations.map(station => {
    const [u, v] = station.at
    const c = columnAt(u), r = rowAt(v)
    const entry = { ...station, x: (u - ox) * cell, y: (v - oy) * cell, code: null }
    if (c >= 0 && r >= 0) {
      entry.code = cellCode(c, r)
      cells.get(entry.code).stations.push(entry)
    } else {
      outside.push(entry)
    }
    return entry
  })
  return { entries, cells, outside }
}

function svgNode(name, attrs) {
  const node = document.createElementNS('http://www.w3.org/2000/svg', name)
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value)
  return node
}

// The drawing, hit areas and markers share one camera. Never use its live
// viewBox for indexing, even when the user changes the grid while zoomed.
function camera(map, box) {
  const pad = box.width / 48
  const fit = { x: box.x - pad, y: box.y - pad, width: box.width + 2 * pad, height: box.height + 2 * pad }
  let view = fit
  function show(next) {
    view = next
    map.setAttribute('viewBox', [view.x, view.y, view.width, view.height].join(' '))
  }
  function zoom(factor, x = view.x + view.width / 2, y = view.y + view.height / 2) {
    const width = Math.min(fit.width, Math.max(fit.width / 16, view.width / factor))
    const ratio = width / view.width
    if (width === fit.width) show(fit)
    else show({ x: x + (view.x - x) * ratio, y: y + (view.y - y) * ratio, width, height: view.height * ratio })
  }
  map.addEventListener('wheel', event => {
    event.preventDefault()
    const point = new DOMPoint(event.clientX, event.clientY).matrixTransform(map.getScreenCTM().inverse())
    zoom(event.deltaY < 0 ? 1.25 : 0.8, point.x, point.y)
  }, { passive: false })

  let drag
  map.addEventListener('pointerdown', event => {
    if (!event.isPrimary || event.button !== 0) return
    drag = { id: event.pointerId, x: event.clientX, y: event.clientY, view }
    event.target.setPointerCapture(event.pointerId)
  })
  map.addEventListener('pointermove', event => {
    if (drag?.id !== event.pointerId) return
    const dx = event.clientX - drag.x, dy = event.clientY - drag.y
    if (!drag.moved && Math.hypot(dx, dy) < 4) return
    drag.moved = true
    const scale = map.getScreenCTM().a
    show({ ...drag.view, x: drag.view.x - dx / scale, y: drag.view.y - dy / scale })
  })
  map.addEventListener('pointerup', event => {
    if (drag?.id === event.pointerId) drag.id = null
  })
  map.addEventListener('pointercancel', event => {
    if (drag?.id === event.pointerId) drag = null
  })
  map.addEventListener('click', event => {
    if (drag?.moved) event.stopPropagation()
    drag = null
  }, true)
  show(fit)
  return {
    zoom,
    reset: () => show(fit),
    reveal({ x, y }) {
      const margin = pad / 2
      if (x >= view.x + margin && x <= view.x + view.width - margin &&
          y >= view.y + margin && y <= view.y + view.height - margin) return
      show({
        ...view,
        x: Math.max(fit.x, Math.min(x - view.width / 2, fit.x + fit.width - view.width)),
        y: Math.max(fit.y, Math.min(y - view.height / 2, fit.y + fit.height - view.height)),
      })
    },
  }
}

/**
 * Mount an SVG drawing with its original viewBox, data-origin and data-cell.
 * Stations are { id, name, at: [gridX, gridY] }. The drawing provides the
 * background and labels, the index adds interactive markers and cells.
 */
export function mountStationIndex(host, { map, stations, columns = 4, rows = 3 }) {
  const { x, y, width, height } = map.viewBox.baseVal
  const origin = map.dataset.origin?.trim().split(/\s+/).map(Number)
  const box = { x, y, width, height, origin, cell: Number(map.dataset.cell ?? 40) }
  const names = new Map()
  for (const { name } of stations) names.set(name, (names.get(name) ?? 0) + 1)

  host.dataset.stationIndex = ''
  host.innerHTML = `
    <style>
      [data-station-index] .si-frame svg { display: block; width: 100%; user-select: none; touch-action: none; }
      [data-station-index] .si-grid rect {
        fill: transparent; stroke: #91a7b5; stroke-width: 1; stroke-dasharray: 3 4;
        vector-effect: non-scaling-stroke; cursor: pointer; pointer-events: fill;
      }
      [data-station-index] .si-grid rect:hover { fill: #3668750b; }
      [data-station-index] .si-grid rect.is-selected {
        fill: #12b5911c; stroke: var(--accent, #066455); stroke-width: 2; stroke-dasharray: none;
      }
      [data-station-index] .si-grid text {
        pointer-events: none; fill: #617b8b; font-weight: 700; stroke: white; stroke-width: .22em; paint-order: stroke;
      }
      [data-station-index] .si-grid .is-selected + text { fill: var(--accent, #066455); }
      [data-station-index] .si-markers circle { cursor: pointer; fill: white; stroke: #193143; stroke-width: 2.6; }
      [data-station-index] .si-markers circle.is-member { stroke: var(--accent, #066455); stroke-width: 4; }
      [data-station-index] .si-markers circle:hover, [data-station-index] .si-markers circle.is-selected {
        fill: #ffcd44; stroke: #163147; stroke-width: 3; filter: drop-shadow(0 0 4px #ec970a);
      }
    </style>
    <section class="si-panel">
      <div class="si-tools">
        <label>列 <input name="columns" type="number" required min="1" max="100"></label>
        <label>行 <input name="rows" type="number" required min="1" max="100"></label>
        <button type="button" data-zoom="out" aria-label="缩小">−</button>
        <button type="button" data-zoom="in" aria-label="放大">+</button>
        <button type="button" data-zoom="reset">全图</button>
      </div>
      <div class="si-frame"></div>
      <div class="si-detail">
        <select aria-label="按格号查站"></select>
        <div class="si-members" aria-live="polite"></div>
      </div>
    </section>
    <aside>
      <h2>站名索引</h2>
      <div class="si-list"></div>
      <section class="si-outside"><h2>图外</h2><div></div></section>
    </aside>`
  const find = selector => host.querySelector(selector)
  const colInput = find('[name="columns"]'), rowInput = find('[name="rows"]')
  colInput.value = columns
  rowInput.value = rows
  const picker = find('select')
  const members = find('.si-members')
  const grid = svgNode('g', { class: 'si-grid' })
  const markers = svgNode('g', { class: 'si-markers' })
  map.append(grid, markers)
  find('.si-frame').append(map)
  const view = camera(map, box)
  find('[data-zoom="out"]').onclick = () => view.zoom(1 / 1.5)
  find('[data-zoom="in"]').onclick = () => view.zoom(1.5)
  find('[data-zoom="reset"]').onclick = view.reset

  let index, selected
  const buttons = new Map(), dots = new Map(), tiles = new Map()
  function stationButton(entry, showCode) {
    const button = document.createElement('button')
    button.type = 'button'
    button.dataset.stationId = entry.id
    button.append(entry.name)
    if (names.get(entry.name) > 1) {
      const id = document.createElement('small')
      id.textContent = entry.id
      button.append(' ', id)
    }
    if (showCode && entry.code) {
      const code = document.createElement('b')
      code.textContent = entry.code
      button.append(' ', code)
    }
    button.onclick = () => select(entry.code, entry)
    return button
  }

  function select(code, station) {
    selected = station
    picker.value = code ?? 'outside'
    const group = code ? index.cells.get(code) : null
    if (station?.code) view.reveal(station)
    else if (group) view.reveal({ x: group.x + group.width / 2, y: group.y + group.height / 2 })
    for (const [key, tile] of tiles) tile.classList.toggle('is-selected', key === code)
    for (const [entry, dot] of dots) {
      dot.classList.toggle('is-member', entry.code === code)
      dot.classList.toggle('is-selected', entry === station)
    }
    for (const [entry, button] of buttons) {
      button.setAttribute('aria-pressed', String(entry === station))
      button.classList.toggle('is-member', entry.code === code)
    }
    const entries = group ? group.stations : index.outside
    members.replaceChildren(...entries.map(entry => {
      const button = stationButton(entry, false)
      button.setAttribute('aria-pressed', String(entry === station))
      return button
    }))
    if (!entries.length) members.textContent = '此格无站'
  }

  function drawGrid() {
    grid.replaceChildren()
    tiles.clear()
    const options = document.createDocumentFragment()
    for (const [code, { x, y, width, height, stations }] of index.cells) {
      const tile = svgNode('rect', { x, y, width, height, 'data-cell-code': code })
      tile.onclick = () => select(code)
      tiles.set(code, tile)
      const size = Math.min(box.width / 60, width / (code.length + 1), height / 3)
      const label = svgNode('text', { x: x + size / 2, y: y + size * 1.4, 'font-size': size })
      label.textContent = code
      grid.append(tile, label)
      options.append(new Option(`${code} · ${stations.length} 站`, code))
    }
    if (index.outside.length) options.append(new Option(`图外 · ${index.outside.length} 站`, 'outside'))
    picker.replaceChildren(options)
  }

  function rebuild() {
    if (!colInput.validity.valid || !rowInput.validity.valid) return
    const previous = picker.value
    const position = selected ? index.entries.indexOf(selected) : -1
    index = buildStationIndex({ box, stations, columns: colInput.valueAsNumber, rows: rowInput.valueAsNumber })
    drawGrid()
    buttons.clear()
    dots.clear()
    markers.replaceChildren()
    const list = find('.si-list'), outside = find('.si-outside div')
    list.replaceChildren()
    outside.replaceChildren()
    find('.si-outside').hidden = !index.outside.length
    for (const entry of [...index.entries].sort((a, b) => a.name.localeCompare(b.name, 'zh'))) {
      const button = stationButton(entry, true)
      buttons.set(entry, button)
      if (!entry.code) {
        outside.append(button)
        continue
      }
      list.append(button)
      const dot = svgNode('circle', { cx: entry.x, cy: entry.y, r: box.width / 120, 'data-station-id': entry.id })
      dot.onclick = () => select(entry.code, entry)
      dots.set(entry, dot)
      markers.append(dot)
    }
    const station = index.entries[position]
    if (station) select(station.code, station)
    else if (previous === 'outside') select(null)
    else select(index.cells.has(previous) ? previous : 'A1')
  }

  picker.onchange = () => select(picker.value === 'outside' ? null : picker.value)
  colInput.oninput = rowInput.oninput = rebuild
  rebuild()
}
