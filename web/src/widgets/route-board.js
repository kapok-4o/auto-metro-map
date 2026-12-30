// Transfers are by station ID, with at most one direct walking link. A line
// serving both platforms (or several paths) gets just its same-station entry.
function transfersAt(network, lineId, nextId) {
  if (nextId === undefined) return []
  const walks = new Set()
  for (const [a, b] of network.links ?? []) {
    if (a === nextId) walks.add(b)
    if (b === nextId) walks.add(a)
  }
  const transfers = []
  for (const line of network.lines) {
    if (line.id === lineId) continue
    const stops = line.paths.flat()
    if (stops.includes(nextId)) {
      transfers.push({ line })
    } else {
      const via = stops.find(id => walks.has(id))
      if (via !== undefined) transfers.push({ line, via })
    }
  }
  return transfers
}

/**
 * Indices are zero-based. Every occurrence counts, including the last stop
 * on a loop. A null stopIndex means the rider needs to choose a position.
 * @param {import('../network.ts').Network} network
 */
export function routeBoard(network, lineId, pathIndex, stopIndex) {
  const line = network.lines.find(item => item.id === lineId)
  const path = line?.paths[pathIndex]
  if (!path?.length) return null
  const current = Number.isInteger(stopIndex) && path[stopIndex] !== undefined ? stopIndex : null
  const nextId = current === null ? undefined : path[current + 1]
  const stops = path.map((id, index) => ({
    id, index, state: current === null ? 'unknown' :
      index < current ? 'passed' : index === current ? 'current' : 'upcoming',
  }))
  return { line, stops, current, nextId, terminalId: path.at(-1), transfers: transfersAt(network, lineId, nextId) }
}

function element(tag, text) {
  const node = document.createElement(tag)
  node.textContent = text
  return node
}

const callNumber = index => String(index + 1).padStart(2, '0')
const status = { current: '当前', passed: '已过', upcoming: '未到' }

/**
 * Mount a carriage display and return a function that stops observing its size.
 * Optional pathNames are indexed by line ID and the original path index.
 * @param {HTMLElement} root
 * @param {import('../network.ts').Network} network
 */
export function mountRouteBoard(root, network, options = {}) {
  const { lineId, pathIndex, stopIndex = 0, pathNames = {} } = options
  const stations = new Map(network.stations.map(s => [s.id, s.name || s.id]))
  const lines = network.lines.filter(line => line.paths.some(path => path.length))
  if (!lines.length) {
    root.textContent = '暂无停靠站'
    return () => {}
  }

  root.classList.add('route-board')
  root.innerHTML = `
    <div class="rb-controls">
      <label>线路<select name="line"></select></label>
      <label>行车路径<select name="path"></select></label>
      <label>当前站<select name="stop"></select></label>
      <button type="button" data-advance>前进一站 →</button>
    </div>
    <div class="rb-screen">
      <div class="rb-summary" role="status">
        <div class="rb-trip">
          <span class="rb-line"></span>
          <div>当前站<strong data-current></strong></div>
          <span class="rb-arrow" aria-hidden="true">→</span>
          <div>下一站<strong data-next></strong></div>
          <div>终点<strong data-terminal></strong></div>
        </div>
        <div class="rb-connections">下一站换乘<span data-transfers></span></div>
      </div>
      <ol aria-label="停靠顺序"></ol>
      <div class="rb-pages">
        <button type="button" data-prev>‹ 上一页</button>
        <span aria-live="polite"></span>
        <button type="button" data-next-page>下一页 ›</button>
      </div>
    </div>`

  const find = selector => root.querySelector(selector)
  const lineSelect = find('[name=line]')
  const pathSelect = find('[name=path]')
  const stopSelect = find('[name=stop]')
  const advance = find('[data-advance]')
  const strip = find('ol')
  const pages = find('.rb-pages')
  const previous = find('[data-prev]')
  const next = find('[data-next-page]')
  let board
  let page = 0
  const slots = () => Math.max(2, Math.floor(strip.clientWidth / 92))
  let capacity = slots()

  function showPage(requested) {
    const { stops, current } = board
    // Reserve one slot for the current stop. Page the other calls exactly
    // once and put the current one back in travel order, marking any gap.
    const rest = stops.filter(stop => stop.index !== current)
    const size = current === null ? capacity : capacity - 1
    const count = Math.max(1, Math.ceil(rest.length / size))
    page = Math.max(0, Math.min(requested ?? Math.floor((current ?? 0) / size), count - 1))
    const visible = rest.slice(page * size, (page + 1) * size)
    if (current !== null) {
      visible.push(stops[current])
      visible.sort((a, b) => a.index - b.index)
    }
    strip.replaceChildren()
    for (const [i, { id, index, state }] of visible.entries()) {
      const item = document.createElement('li')
      item.value = index + 1
      if (i && index > visible[i - 1].index + 1) item.className = 'rb-gap'
      const button = document.createElement('button')
      button.type = 'button'
      button.dataset.stationId = id
      button.dataset.index = index
      button.dataset.state = state
      button.append(element('span', callNumber(index)), element('b', stations.get(id)), element('small', id))
      if (state === 'current') button.setAttribute('aria-current', 'step')
      if (status[state]) button.append(element('em', status[state]))
      button.addEventListener('click', () => {
        update(index)
        strip.querySelector('[aria-current]').focus({ preventScroll: true })
      })
      item.append(button)
      strip.append(item)
    }
    pages.hidden = count === 1
    previous.disabled = page === 0
    next.disabled = page === count - 1
    pages.querySelector('span').textContent = `${page + 1} / ${count}`
  }

  function update(index) {
    board = routeBoard(network, lineSelect.value, Number(pathSelect.value), index)
    const { line, stops, current, nextId, terminalId, transfers } = board
    stopSelect.value = current === null ? '' : current
    advance.disabled = nextId === undefined
    root.style.setProperty('--line', line.color)
    find('.rb-line').textContent = line.short || line.id
    find('[data-current]').textContent = current === null ? '请重选当前站' : stations.get(stops[current].id)
    find('[data-next]').textContent = stations.get(nextId) ?? (current === null ? '—' : '已到终点')
    find('[data-terminal]').textContent = stations.get(terminalId)
    const connections = find('[data-transfers]')
    connections.replaceChildren()
    if (!transfers.length) connections.textContent = nextId === undefined ? '—' : '无'
    for (const { line, via } of transfers) {
      const badge = element('span', line.name || line.id)
      badge.dataset.lineId = line.id
      badge.style.borderColor = line.color
      if (via !== undefined) badge.append(' · 步行至' + stations.get(via))
      connections.append(badge)
    }
    showPage()
  }

  function choosePath(index) {
    const path = lines[lineSelect.selectedIndex].paths[Number(pathSelect.value)]
    stopSelect.replaceChildren(new Option('请重选当前站', ''))
    stopSelect.options[0].disabled = true
    path.forEach((id, i) => stopSelect.add(new Option(`${callNumber(i)}  ${stations.get(id)} · ${id}`, i)))
    update(index)
  }

  function chooseLine(initialPath, initialStop) {
    const line = lines[lineSelect.selectedIndex]
    pathSelect.replaceChildren()
    line.paths.forEach((path, i) => {
      if (!path.length) return
      const name = pathNames[line.id]?.[i] || i + 1
      const label = `${name} · ${stations.get(path[0])} → ${stations.get(path.at(-1))} · ${path.length} 站`
      pathSelect.add(new Option(label, i))
    })
    if (line.paths[initialPath]?.length) pathSelect.value = initialPath
    choosePath(initialStop)
  }

  for (const line of lines) lineSelect.add(new Option(line.name || line.id, line.id))
  if (lines.some(line => line.id === lineId)) lineSelect.value = lineId
  lineSelect.onchange = () => chooseLine(undefined, null)
  pathSelect.onchange = () => {
    const { stops, line, current } = board
    const path = line.paths[Number(pathSelect.value)]
    // Rejoining after a skipped stop or a fork cannot restore progress.
    const shared = current !== null && stops.slice(0, current + 1).every(stop => path[stop.index] === stop.id)
    choosePath(shared ? current : null)
  }
  stopSelect.onchange = () => update(Number(stopSelect.value))
  advance.onclick = () => update(board.current + 1)
  previous.onclick = () => showPage(page - 1)
  next.onclick = () => showPage(page + 1)

  chooseLine(pathIndex, stopIndex)
  const observer = new ResizeObserver(() => {
    const widthInStops = slots()
    if (capacity === widthInStops) return
    capacity = widthInStops
    showPage()
  })
  observer.observe(strip)
  return () => observer.disconnect()
}
