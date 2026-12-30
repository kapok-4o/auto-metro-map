function callsAt(line, stationId) {
  const calls = []
  for (const [pathIndex, path] of line.paths.entries()) {
    const startId = path[0]
    const endId = path.at(-1)
    // The last ID closes the ring. All other visits, even to the origin, count.
    const loop = path.length > 1 && startId === endId
    const length = loop ? path.length - 1 : path.length
    let visit = 0
    for (let index = 0; index < length; index++) {
      if (path[index] !== stationId) continue
      const previousId = path[loop && index === 0 ? length - 1 : index - 1]
      const nextId = path[index + 1]
      calls.push({ pathIndex, index, visit: ++visit, startId, endId, previousId, nextId, loop })
    }
  }
  return calls
}

function directionsAt(calls, stationId) {
  const directions = new Map()
  for (const { previousId, nextId, startId, endId, loop, visit } of calls) {
    // Shared branches can agree on just the next stop, or just the terminus.
    // Keep repeat visits on one path separate from duplicates across paths.
    function add(nextId, destinationId, reverse) {
      if (nextId === undefined || nextId === stationId) return
      const key = JSON.stringify([nextId, destinationId, loop, visit])
      if (!directions.has(key)) {
        directions.set(key, { nextId, destinationId, loop, visit, reverse })
      }
    }
    add(previousId, startId, true)
    add(nextId, endId, false)
  }
  return [...directions.values()]
}

/**
 * Calls preserve path positions. Directions are the distinct choices to display.
 * @param {import('../network.ts').Network} network
 * @param {string} stationId
 */
export function stopBoard(network, stationId) {
  const station = network.stations.find(s => s.id === stationId)
  if (!station) return null

  const lines = []
  for (const line of network.lines) {
    const calls = callsAt(line, stationId)
    if (calls.length) lines.push({ line, calls, directions: directionsAt(calls, stationId) })
  }
  const transfers = new Set()
  for (const [a, b] of network.links ?? []) {
    if (a === b) continue
    if (a === stationId) transfers.add(b)
    if (b === stationId) transfers.add(a)
  }
  return { station, lines, transfers: [...transfers] }
}

function element(tag, text) {
  const node = document.createElement(tag)
  if (text !== undefined) node.textContent = text
  if (tag === 'button') node.type = 'button'
  return node
}

/** Update the card and notify the host of the current station ID, including on Back. */
export function mountStopBoard(root, network, initialId, onChange) {
  const stations = new Map(network.stations.map(s => [s.id, s]))
  const history = []

  function label(id) {
    const name = stations.get(id)?.name
    const span = element('span', name || id)
    if (name) span.append(element('small', id))
    return span
  }

  function render(stationId) {
    const board = stopBoard(network, stationId)
    const header = element('header')
    const heading = element('h2')
    heading.tabIndex = -1
    heading.append(board ? label(stationId) : '未知车站')
    const back = element('button', '返回')
    back.dataset.back = ''
    back.disabled = history.length === 0
    back.addEventListener('click', () => {
      const { id, index } = history.pop()
      render(id).buttons[index].focus()
    })
    header.append(heading, back)
    root.dataset.stationId = stationId
    root.replaceChildren(header)

    const buttons = []
    function neighbor(id) {
      const button = element('button')
      const index = buttons.push(button) - 1
      button.addEventListener('click', () => {
        // Two branches can lead to the same station from different buttons.
        history.push({ id: stationId, index })
        render(id).heading.focus()
      })
      return button
    }

    for (const { line, directions } of board?.lines ?? []) {
      if (!directions.length) continue
      const group = element('section')
      group.dataset.lineId = line.id
      const title = element('h3')
      const badge = element('span', line.short || line.id)
      badge.style.backgroundColor = line.color
      title.append(badge, line.name)
      group.append(title)
      for (const { nextId, destinationId, loop, visit, reverse } of directions) {
        const button = neighbor(nextId)
        button.dataset.nextId = nextId
        button.dataset.destinationId = destinationId
        const loopLabel = reverse ? '反向环行' : '正向环行'
        const direction = element('span', loop ? loopLabel + ' · 起讫 ' : '开往 ')
        direction.append(label(destinationId))
        if (visit > 1) direction.append(`（第 ${visit} 次停靠）`)
        const next = element('span', '下一站 ')
        next.append(label(nextId))
        button.append(direction, next)
        group.append(button)
      }
      root.append(group)
    }
    if (board?.transfers.length) {
      const group = element('section')
      group.dataset.transfers = ''
      group.append(element('h3', '步行换乘'))
      for (const id of board.transfers) {
        const button = neighbor(id)
        button.dataset.transferId = id
        button.append(label(id))
        group.append(button)
      }
      root.append(group)
    }
    if (board && !buttons.length) root.append(element('p', '暂无相邻车站'))
    onChange?.(stationId)
    return { heading, buttons }
  }

  render(initialId)
}
