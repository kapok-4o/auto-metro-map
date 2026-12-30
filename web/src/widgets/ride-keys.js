function adjacent(stop, direction) {
  const { stops, loop } = stop.route
  const index = stop.index + direction
  return stops[loop ? (index + stops.length) % stops.length : index]
}

/** @param {import('../network.ts').Network} network */
export function mountRideKeys(root, network) {
  const stations = new Map(network.stations.map(station => [station.id, station]))
  const services = new Map()
  const history = []
  let current
  let first

  root.dataset.rideKeys = ''
  root.innerHTML = `
    <div role="status" aria-live="polite" aria-atomic="true">
      <div><span data-service></span><strong data-station></strong></div>
      <div><div data-direction></div><div data-transfers></div></div>
    </div>
    <div data-routes></div>
    <button type="button" data-back disabled>回退一步</button>
  `
  const routes = root.querySelector('[data-routes]')
  const back = root.querySelector('[data-back]')
  back.addEventListener('click', goBack)

  for (const line of network.lines) {
    for (const [pathIndex, path] of line.paths.entries()) {
      if (!path.length) continue
      // Only the closing copy is redundant. A reversal can visit a station twice.
      const loop = path.length > 1 && path[0] === path.at(-1)
      const ids = loop ? path.slice(0, -1) : path
      const label = line.paths.length > 1 ? `${line.name} · 交路 ${pathIndex + 1}` : line.name
      const route = { line, loop, label, stops: [] }
      const row = document.createElement('div')
      row.setAttribute('role', 'group')
      row.setAttribute('aria-label', label)
      row.style.setProperty('--line-color', line.color)
      const title = document.createElement('span')
      title.textContent = label
      row.append(title)
      routes.append(row)

      for (const [index, id] of ids.entries()) {
        const button = document.createElement('button')
        button.type = 'button'
        button.tabIndex = index === 0 ? 0 : -1
        Object.assign(button.dataset, { lineId: line.id, pathIndex, stopIndex: index, stationId: id })
        const name = stations.get(id).name
        button.textContent = name
        button.setAttribute('aria-label', `${name}，第 ${index + 1} 站，共 ${ids.length} 站`)
        const stop = { route, index, id, name, button }
        route.stops.push(stop)
        first ??= stop
        if (!services.has(id)) services.set(id, new Map())
        const choices = services.get(id)
        if (!choices.has(route)) choices.set(route, stop)

        button.addEventListener('focus', () => visit(stop))
        button.addEventListener('click', () => button.focus())
        button.addEventListener('keydown', onKey)
        row.append(button)
      }
      route.tabStop = route.stops[0].button
    }
  }

  function announce() {
    const { stop, direction } = current
    const { route, name, index, id } = stop
    const { stops, loop, label, line } = route
    const next = adjacent(stop, direction)
    const heading = loop
      ? (direction > 0 ? '正向环行' : '反向环行')
      : `往${stops.at(direction > 0 ? -1 : 0).name}方向`
    const otherLines = new Set()
    let branch = false
    for (const choice of services.get(id).keys()) {
      if (choice.line !== line) otherLines.add(choice.line)
      else if (choice !== route) branch = true
    }
    const transfers = []
    if (branch) transfers.push('可转本线其他交路')
    if (otherLines.size) transfers.push('可换乘' + [...otherLines].map(item => item.name).join('、'))

    root.querySelector('[data-service]').textContent = `${label} · 第 ${index + 1} 站`
    root.querySelector('[data-station]').textContent = name
    root.querySelector('[data-direction]').textContent = stops.length === 1
      ? '仅此一站，已到终点'
      : `${heading} · ${next ? '下一站' + next.name : '已到终点'}`
    root.querySelector('[data-transfers]').textContent = transfers.join('，') || '本站无换乘'
  }

  function show(state, focus = true) {
    current?.stop.button.removeAttribute('aria-current')
    current = state
    const { stop } = state
    const { route, button } = stop
    // One entry per route, remembering which visit to resume at this station.
    services.get(stop.id).set(route, stop)
    route.tabStop.tabIndex = -1
    route.tabStop = button
    button.tabIndex = 0
    button.setAttribute('aria-current', 'step')
    back.disabled = history.length === 0
    announce()
    if (focus) button.focus()
  }

  function visit(stop, direction = adjacent(stop, 1) ? 1 : -1) {
    if (stop === current.stop) return
    history.push(current)
    show({ stop, direction })
  }

  function goBack() {
    if (history.length) show(history.pop())
  }

  function onKey(event) {
    if (event.defaultPrevented || event.isComposing || event.altKey || event.ctrlKey ||
        event.metaKey || event.shiftKey || event.currentTarget !== document.activeElement) return
    const { key } = event
    const { stop } = current
    if (key === 'ArrowRight' || key === 'ArrowLeft') {
      const direction = key === 'ArrowRight' ? 1 : -1
      const next = adjacent(stop, direction)
      if (next) visit(next, direction)
      else {
        current.direction = direction
        announce()
      }
    } else if (key === 'ArrowDown' || key === 'ArrowUp') {
      const choices = [...services.get(stop.id).values()]
      const offset = key === 'ArrowDown' ? 1 : -1
      visit(choices[(choices.indexOf(stop) + offset + choices.length) % choices.length])
    } else if (key === 'Backspace') {
      goBack()
    } else {
      return
    }
    event.preventDefault()
  }

  if (first) show({ stop: first, direction: 1 }, false)
  else root.querySelector('[data-station]').textContent = '暂无可乘交路'
}
