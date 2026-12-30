// The drawing is in view.ts Box coordinates. All paper measurements are in mm.
export function planTiles(box, { paperWidth, paperHeight, margin, cellSize, overlap }) {
  const { x, y, width, height, cell = 40 } = box
  if (![x, y, width, height, cell].every(Number.isFinite) || Math.min(width, height, cell) <= 0) {
    throw new RangeError('Invalid map dimensions.')
  }
  if (![paperWidth, paperHeight, margin, cellSize, overlap].every(Number.isFinite)) {
    throw new RangeError('Enter a number in every field.')
  }
  if (cellSize <= 0 || margin < 0 || overlap < 0) {
    throw new RangeError('Enter a positive cell size and non-negative margins and overlap.')
  }
  const usableWidth = paperWidth - 2 * margin, usableHeight = paperHeight - 2 * margin
  if (Math.min(usableWidth, usableHeight) <= 0) {
    throw new RangeError('Leave room for the map inside the paper margins.')
  }
  if (overlap >= Math.min(usableWidth, usableHeight)) {
    throw new RangeError('Overlap must be smaller than both printable sides.')
  }

  const scale = cellSize / cell
  function axis(length, usable) {
    const step = usable - overlap
    const size = length * scale
    // Only the first sheet contributes the full usable length. Allow for
    // round-off when a decimal measurement lands exactly on a sheet boundary.
    const extra = size - usable - Number.EPSILON * 8 * Math.max(size, usable)
    const count = 1 + Math.max(0, Math.ceil(extra / step))
    return { count, step, size }
  }
  const across = axis(width, usableWidth), down = axis(height, usableHeight)
  const columns = across.count, rows = down.count
  if (!Number.isSafeInteger(rows * columns)) throw new RangeError('Invalid print size.')

  function page(row, column) {
    const left = column * across.step, top = row * down.step
    const w = column === columns - 1 ? across.size - left : usableWidth
    const h = row === rows - 1 ? down.size - top : usableHeight
    return {
      number: row * columns + column + 1,
      width: w, height: h,
      viewBox: [x + left / scale, y + top / scale, w / scale, h / scale],
    }
  }
  return { columns, rows, page }
}

function svgElement(name, attributes) {
  const node = document.createElementNS('http://www.w3.org/2000/svg', name)
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value)
  return node
}

function sheet(drawing, attribution, settings, plan, row, column) {
  const { paperWidth, paperHeight, margin, overlap } = settings
  const { rows, columns } = plan
  const { number, width, height, viewBox } = plan.page(row, column)
  const label = `Page ${number} / ${rows * columns}`
  const paper = svgElement('svg', {
    class: 'tile-page', role: 'img', 'aria-label': label,
    width: paperWidth + 'mm', height: paperHeight + 'mm', viewBox: `0 0 ${paperWidth} ${paperHeight}`,
  })
  const map = document.importNode(drawing, true)
  map.setAttribute('x', margin)
  map.setAttribute('y', margin)
  map.setAttribute('width', width)
  map.setAttribute('height', height)
  map.setAttribute('viewBox', viewBox.join(' '))
  map.setAttribute('overflow', 'hidden')
  paper.append(map)

  // Opposing ticks meet halfway through the shared strip. Stop at the actual
  // map edges, including on a short final row or column.
  const right = margin + width, bottom = margin + height
  const tick = Math.min(5, Math.max(2, margin * .65))
  function join(edge, neighbor, x1, y1, x2, y2) {
    const dx = x1 === x2 ? 0 : tick, dy = y1 === y2 ? 0 : tick
    const start = Math.max(0, x1 - dx), top = Math.max(0, y1 - dy)
    const end = Math.min(paperWidth, x2 + dx), base = Math.min(paperHeight, y2 + dy)
    paper.append(svgElement('path', {
      class: 'tile-join', 'data-edge': edge, 'data-neighbor': neighbor,
      d: `M${start} ${top}l${dx} ${dy}M${end} ${base}l${-dx} ${-dy}`,
    }))
    paper.append(svgElement('line', { class: 'tile-guide', x1, y1, x2, y2 }))
  }
  const inset = margin + overlap / 2
  if (column > 0) join('left', number - 1, inset, margin, inset, bottom)
  if (column + 1 < columns) join('right', number + 1, right - overlap / 2, margin, right - overlap / 2, bottom)
  if (row > 0) join('top', number - columns, margin, inset, right, inset)
  if (row + 1 < rows) join('bottom', number + columns, margin, bottom - overlap / 2, right, bottom - overlap / 2)

  const offset = Math.max(3, margin / 2)
  function caption(name, y, value) {
    const text = svgElement('text', { class: name, x: paperWidth / 2, y, 'text-anchor': 'middle',
      'dominant-baseline': 'central' })
    text.textContent = value
    paper.append(text)
  }
  caption('tile-number', offset, label)
  caption('tile-source', paperHeight - offset, attribution)
  return paper
}

/** Mount a trusted local SVG with its Box from view.ts and a source credit. */
export function mountTilePrint(host, { svg, box, attribution }, initial = {}) {
  const drawing = new DOMParser().parseFromString(svg, 'image/svg+xml').documentElement
  if (drawing.localName !== 'svg') throw new Error('Invalid SVG map')
  if (!attribution?.trim()) throw new Error('Missing map attribution')
  // Measure at the printed font size. System fonts can change proportions at display sizes.
  const ruler = document.createElement('canvas').getContext('2d')
  ruler.font = '3.5px system-ui'
  const creditWidth = ruler.measureText(attribution).width / 3.5
  const root = document.createElement('div')
  root.className = 'tile-print'
  root.innerHTML = `
    <style>
      .tile-page { display: block; background: white; }
      .tile-join { stroke: #172335; stroke-width: .35; }
      .tile-guide { stroke: #172335; stroke-width: .35; stroke-dasharray: 2 2; opacity: .55; }
      .tile-number, .tile-source { font: 3.5px system-ui; fill: #172335; stroke: white; stroke-width: 1; paint-order: stroke; }
      .tile-number { font-weight: 700; }
      .tile-source { font-size: min(3.5px, var(--credit-size)); }
      @media screen {
        .tile-pages { display: grid; grid-template-columns: repeat(var(--columns), minmax(8rem, 1fr)); gap: 12px; overflow: auto; }
        .tile-page { width: 100%; height: auto; }
        .tile-number { font-size: 6px; }
        .tile-source { font-size: min(5px, var(--credit-size)); }
      }
      @media print {
        .tile-controls, .tile-guide { display: none; }
        .tile-page { break-inside: avoid; print-color-adjust: exact; }
        .tile-page:not(:last-child) { break-after: page; }
      }
    </style>
    <style media="print"></style>
    <div class="tile-controls">
      <fieldset>
        <legend>Paper size (mm)</legend>
        <div class="tile-orientation">
          <button type="button" data-orientation="portrait">Portrait</button>
          <button type="button" data-orientation="landscape">Landscape</button>
        </div>
        <label>Width <input name="paperWidth" type="number" min="0" step="any" required></label>
        <label>Height <input name="paperHeight" type="number" min="0" step="any" required></label>
      </fieldset>
      <fieldset>
        <legend>Map settings (mm)</legend>
        <label>Cell size <input name="cellSize" type="number" min="0" step="any" required></label>
        <label>Margin <input name="margin" type="number" min="0" step="any" required></label>
        <label>Overlap <input name="overlap" type="number" min="0" step="any" required></label>
      </fieldset>
      <output aria-live="polite"></output>
      <button type="button" class="tile-submit">Print sheets</button>
    </div>
    <div class="tile-pages"></div>`
  const sizeRule = root.querySelector('style[media]')
  const pages = root.querySelector('.tile-pages')
  const summary = root.querySelector('output')
  const submit = root.querySelector('.tile-submit')
  const defaults = { paperWidth: 210, paperHeight: 297, margin: 12, cellSize: 10, overlap: 8 }
  const inputs = {}
  for (const input of root.querySelectorAll('input')) {
    inputs[input.name] = input
    input.value = initial[input.name] ?? defaults[input.name]
  }
  const orientations = root.querySelectorAll('[data-orientation]')
  function update() {
    const settings = {}
    for (const [name, input] of Object.entries(inputs)) settings[name] = input.valueAsNumber
    const { paperWidth, paperHeight } = settings
    const orientation = paperWidth > paperHeight ? 'landscape' : 'portrait'
    for (const button of orientations) button.setAttribute('aria-pressed', button.dataset.orientation === orientation)
    let plan
    try {
      plan = planTiles(box, settings)
      // Near-total overlap can otherwise create millions of complete SVG trees.
      if (plan.rows * plan.columns > 1000) throw new RangeError('More than 1,000 sheets. Reduce cell size or overlap.')
    } catch (error) {
      if (!(error instanceof RangeError)) throw error
      submit.disabled = true
      summary.textContent = error.message
      sizeRule.textContent = ''
      pages.replaceChildren()
      return
    }
    const { rows, columns } = plan
    const sheets = document.createDocumentFragment()
    for (let row = 0; row < rows; row++) {
      for (let col = 0; col < columns; col++) sheets.append(sheet(drawing, attribution, settings, plan, row, col))
    }
    sizeRule.textContent = `@page { size: ${paperWidth}mm ${paperHeight}mm; margin: 0; }`
    pages.style.setProperty('--columns', columns)
    pages.style.setProperty('--credit-size', paperWidth * .9 / creditWidth + 'px')
    pages.replaceChildren(sheets)
    summary.textContent = `${columns} × ${rows} · ${rows * columns} ${rows * columns === 1 ? 'sheet' : 'sheets'}`
    submit.disabled = false
  }

  root.addEventListener('input', update)
  for (const button of orientations) {
    button.addEventListener('click', () => {
      if (button.getAttribute('aria-pressed') === 'true') return
      const { paperWidth, paperHeight } = inputs
      ;[paperWidth.value, paperHeight.value] = [paperHeight.value, paperWidth.value]
      update()
    })
  }
  submit.addEventListener('click', () => window.print())
  update()
  host.replaceChildren(root)
}
