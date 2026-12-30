function stationDetails(stations, id) {
  const station = stations.get(id)
  return { id, name: station?.name ?? id }
}

function lineDetails(line, index) {
  return {
    index,
    id: line.id,
    name: line.name ?? line.id,
    label: line.short ?? line.name ?? line.id,
    stationIds: new Set((line.paths ?? []).flat()),
  }
}

function walkingPair(left, right, a, b, stations) {
  if (left.stationIds.has(a) && right.stationIds.has(b)) {
    return [stationDetails(stations, a), stationDetails(stations, b)]
  }
  if (left.stationIds.has(b) && right.stationIds.has(a)) {
    return [stationDetails(stations, b), stationDetails(stations, a)]
  }
  return null
}

function transferCell(left, right, network, stations) {
  const sharedStations = [...left.stationIds]
    .filter(id => right.stationIds.has(id))
    .map(id => stationDetails(stations, id))
  const walkingPairs = []
  const seen = new Set()
  for (const link of network.links ?? []) {
    if (!Array.isArray(link) || link.length !== 2 || link[0] === link[1]) continue
    const pair = walkingPair(left, right, link[0], link[1], stations)
    if (!pair) continue
    const key = [pair[0].id, pair[1].id].sort().join('\u0000')
    if (seen.has(key)) continue
    seen.add(key)
    walkingPairs.push({ from: pair[0].name, to: pair[1].name, stations: pair })
  }
  return {
    lineIndices: [left.index, right.index],
    sharedStations,
    walkingPairs,
    sharedCount: sharedStations.length,
    walkCount: walkingPairs.length,
  }
}

/** Build a symmetric line-by-line transfer matrix from a parsed Network. */
export function buildTransferGrid(network) {
  const stations = new Map((network.stations ?? []).map(station => [station.id, station]))
  const lines = (network.lines ?? []).map(lineDetails)
  const cells = lines.map(() => Array(lines.length).fill(null))
  for (let left = 0; left < lines.length; left += 1) {
    for (let right = left + 1; right < lines.length; right += 1) {
      const cell = transferCell(lines[left], lines[right], network, stations)
      cells[left][right] = cell
      cells[right][left] = cell
    }
  }
  return { lines, cells }
}

function countText(count, singular, plural = singular + 's') {
  return `${count} ${count === 1 ? singular : plural}`
}

function lineText(line) {
  return `${line.label} ${line.name}`
}

function cellLabel(left, right, cell) {
  return `${lineText(left)} and ${lineText(right)}, ${countText(cell.sharedCount, 'shared station')} and ${countText(cell.walkCount, 'one-link walk')}`
}

function detailList(title, entries, render) {
  const section = document.createElement('section')
  const heading = document.createElement('h4')
  heading.textContent = `${title} (${entries.length})`
  section.append(heading)
  if (!entries.length) {
    const empty = document.createElement('p')
    empty.textContent = 'None'
    section.append(empty)
    return section
  }
  const list = document.createElement('ul')
  for (const entry of entries) {
    const item = document.createElement('li')
    render(item, entry)
    list.append(item)
  }
  section.append(list)
  return section
}

function makeCellButton(cell, left, right, row, column) {
  const button = document.createElement('button')
  button.type = 'button'
  button.dataset.transferCell = `${row}-${column}`
  button.className = 'transfer-grid__cell'
  button.setAttribute('aria-label', cellLabel(left, right, cell))

  const shared = document.createElement('span')
  shared.dataset.transferShared = ''
  shared.textContent = `共站 ${cell.sharedCount}`
  const walking = document.createElement('span')
  walking.dataset.transferWalk = ''
  walking.textContent = `一段步行 ${cell.walkCount}`
  button.append(shared, walking)
  return button
}

/** Mount an interactive transfer matrix into an HTMLElement. */
export function mountTransferGrid(host, network, options = {}) {
  if (!(host instanceof HTMLElement)) throw TypeError('Transfer grid needs an HTMLElement')
  const model = buildTransferGrid(network)
  const root = document.createElement('section')
  root.className = 'transfer-grid'
  root.dataset.transferGrid = ''

  const heading = document.createElement('h2')
  heading.textContent = options.title ?? 'Transfer matrix'
  root.append(heading)

  const table = document.createElement('table')
  table.className = 'transfer-grid__table'
  const caption = document.createElement('caption')
  caption.textContent = options.caption ?? 'Each cell lists shared stations and one-link walking transfers.'
  table.append(caption)
  const headerRow = document.createElement('tr')
  const corner = document.createElement('th')
  corner.scope = 'col'
  corner.textContent = 'Line'
  headerRow.append(corner)
  for (const line of model.lines) {
    const header = document.createElement('th')
    header.scope = 'col'
    header.textContent = lineText(line)
    header.dataset.transferLine = String(line.index)
    headerRow.append(header)
  }
  const head = document.createElement('thead')
  head.append(headerRow)
  table.append(head)

  const body = document.createElement('tbody')
  const buttons = model.lines.map(() => Array(model.lines.length).fill(null))
  for (const [row, line] of model.lines.entries()) {
    const tr = document.createElement('tr')
    const rowHeader = document.createElement('th')
    rowHeader.scope = 'row'
    rowHeader.textContent = lineText(line)
    rowHeader.dataset.transferLine = String(row)
    tr.append(rowHeader)
    for (const [column, other] of model.lines.entries()) {
      const td = document.createElement('td')
      if (row === column) {
        td.className = 'transfer-grid__diagonal'
        td.textContent = '—'
        td.setAttribute('aria-label', 'Same line')
      } else {
        const cell = model.cells[row][column]
        const button = makeCellButton(cell, line, other, row, column)
        buttons[row][column] = button
        td.append(button)
      }
      tr.append(td)
    }
    body.append(tr)
  }
  table.append(body)
  root.append(table)

  const detail = document.createElement('section')
  detail.className = 'transfer-grid__detail'
  detail.dataset.transferDetail = ''
  detail.tabIndex = -1
  detail.hidden = true
  root.append(detail)

  let selectedButton = null
  function closeDetail() {
    detail.hidden = true
    detail.replaceChildren()
    selectedButton?.focus()
  }

  function showDetail(row, column) {
    const left = model.lines[row]
    const right = model.lines[column]
    const cell = model.cells[row][column]
    selectedButton = buttons[row][column]
    detail.replaceChildren()
    const title = document.createElement('h3')
    title.textContent = `${lineText(left)} × ${lineText(right)}`
    detail.append(title)
    detail.append(detailList('Shared stations', cell.sharedStations, (item, station) => {
      item.append(station.name, ` (${left.label} / ${right.label})`)
    }))
    detail.append(detailList('One-link walking transfers', cell.walkingPairs, (item, transfer) => {
      item.append(`${transfer.from} ↔ ${transfer.to}`, ` (${left.label} / ${right.label})`)
    }))
    if (!cell.sharedCount && !cell.walkCount) {
      const empty = document.createElement('p')
      empty.textContent = 'No direct connection between these lines.'
      detail.append(empty)
    }
    detail.hidden = false
    detail.focus()
  }

  function candidates(row, column, rowStep, columnStep) {
    const result = []
    let nextRow = row
    let nextColumn = column
    for (let step = 0; step < model.lines.length; step += 1) {
      nextRow = (nextRow + rowStep + model.lines.length) % model.lines.length
      nextColumn = (nextColumn + columnStep + model.lines.length) % model.lines.length
      const button = buttons[nextRow][nextColumn]
      if (button) result.push(button)
      if (result.length) return result[0]
    }
    return null
  }

  function move(button, rowStep, columnStep) {
    const [row, column] = button.dataset.transferCell.split('-').map(Number)
    const next = candidates(row, column, rowStep, columnStep)
    if (!next) return
    button.tabIndex = -1
    next.tabIndex = 0
    next.focus()
  }

  for (const [row, rowButtons] of buttons.entries()) {
    for (const [column, button] of rowButtons.entries()) {
      if (!button) continue
      button.tabIndex = row === 0 && column === 1 ? 0 : -1
      button.addEventListener('click', () => showDetail(row, column))
      button.addEventListener('keydown', event => {
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault()
          showDetail(row, column)
        } else if (event.key === 'ArrowLeft') {
          event.preventDefault()
          move(button, 0, -1)
        } else if (event.key === 'ArrowRight') {
          event.preventDefault()
          move(button, 0, 1)
        } else if (event.key === 'ArrowUp') {
          event.preventDefault()
          move(button, -1, 0)
        } else if (event.key === 'ArrowDown') {
          event.preventDefault()
          move(button, 1, 0)
        }
      })
    }
  }
  detail.addEventListener('keydown', event => {
    if (event.key === 'Escape') {
      event.preventDefault()
      closeDetail()
    }
  })

  const style = document.createElement('style')
  style.textContent = `
    .transfer-grid { color: #172335; font: 15px/1.4 system-ui, sans-serif; }
    .transfer-grid__table { border-collapse: collapse; width: 100%; }
    .transfer-grid caption { caption-side: top; margin: 0 0 .75rem; text-align: left; }
    .transfer-grid th, .transfer-grid td { border: 1px solid #c8d0db; padding: .35rem; text-align: center; }
    .transfer-grid th { background: #f1f4f8; font-weight: 650; white-space: nowrap; }
    .transfer-grid__cell { background: white; border: 0; color: inherit; cursor: pointer; display: grid; gap: .15rem; min-width: 8rem; padding: .5rem; text-align: left; width: 100%; }
    .transfer-grid__cell:hover, .transfer-grid__cell:focus-visible { background: #e7efff; outline: 3px solid #275ad5; outline-offset: -3px; }
    .transfer-grid__cell span { display: block; }
    .transfer-grid__diagonal { color: #778294; }
    .transfer-grid__detail { border: 2px solid #275ad5; margin-top: 1rem; padding: .75rem 1rem; }
    .transfer-grid__detail:focus { outline: 3px solid #9ab8ff; }
    .transfer-grid__detail h3 { margin: 0 0 .5rem; }
    .transfer-grid__detail h4 { margin: .75rem 0 .2rem; }
    .transfer-grid__detail p, .transfer-grid__detail ul { margin: .2rem 0; }
  `
  root.prepend(style)
  host.replaceChildren(root)
  return { model, root, close: closeDetail }
}
