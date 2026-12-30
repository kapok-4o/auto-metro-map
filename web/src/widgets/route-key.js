const modes = [
  ['metro', 'Metro'], ['rail', 'Rail'], ['tram', 'Tram'], ['monorail', 'Monorail'],
]
const numbers = new Intl.Collator('en', { numeric: true })
let nextKey = 0

// Network paths can overlap or close a loop. On a rendered map, several
// station markers can share an ID and the services refer to line indices.
function stopCounts({ lines, stations = [] }) {
  const stops = lines.map(line => new Set(line.paths?.flat()))
  for (const station of stations) {
    for (const index of station.lines ?? []) stops[index].add(station.id)
  }
  return stops.map(ids => ids.size)
}

function button(text) {
  const node = document.createElement('button')
  node.type = 'button'
  node.textContent = text
  return node
}

function field(name, text) {
  const span = document.createElement('span')
  span.className = name
  span.textContent = text
  return span
}

function routeRow(line, index, count, select) {
  const item = document.createElement('li')
  const route = button('')
  route.dataset.lineId = line.id
  route.setAttribute('aria-pressed', 'false')
  route.addEventListener('click', () => select(route, line.id))

  const short = line.short || line.id
  const swatch = field('swatch', '')
  swatch.style.cssText = 'display:inline-block; width:1.35em; height:.5em'
  swatch.style.backgroundColor = line.color
  route.append(swatch, ' ', field('short', short), ' ', field('name', line.name), ' ',
    field('stops', `${count} ${count === 1 ? 'stop' : 'stops'}`))
  item.append(route)
  return { item, short, count, index }
}

/**
 * Mount a route key. Activating a line emits a bubbling line-select event
 * with detail.lineId, even when several lines share a badge.
 * @param {HTMLElement} root
 * @param {Pick<import('../morph/model.ts').Network, 'lines'> | Pick<import('../morph/model.ts').Map, 'lines' | 'stations'>} network
 */
export function mountRouteKey(root, network) {
  root.replaceChildren()
  if (!network.lines.length) {
    root.textContent = 'No lines to show.'
    return
  }

  const prefix = `route-key-${++nextKey}`
  const counts = stopCounts(network)
  const groups = []
  let selected

  function select(route, lineId) {
    selected?.setAttribute('aria-pressed', 'false')
    selected = route
    selected.setAttribute('aria-pressed', 'true')
    root.dispatchEvent(new CustomEvent('line-select', { bubbles: true, detail: { lineId } }))
  }

  const sort = document.createElement('div')
  sort.setAttribute('role', 'group')
  sort.setAttribute('aria-label', 'Sort lines by')
  for (const [value, label] of [['number', 'Line number'], ['stops', 'Most stops']]) {
    const choice = button(label)
    choice.dataset.sort = value
    choice.addEventListener('click', () => reorder(value))
    sort.append(choice)
  }
  root.append(sort)

  for (const [mode, name] of modes) {
    const rows = []
    for (const [index, line] of network.lines.entries()) {
      if ((line.mode ?? 'metro') !== mode) continue
      rows.push(routeRow(line, index, counts[index], select))
    }
    if (!rows.length) continue

    const section = document.createElement('section')
    section.dataset.mode = mode
    const heading = document.createElement('h2')
    const toggle = button(name)
    const list = document.createElement('ul')
    list.id = `${prefix}-${mode}`
    toggle.setAttribute('aria-controls', list.id)
    toggle.setAttribute('aria-expanded', 'true')
    toggle.addEventListener('click', () => {
      list.hidden = !list.hidden
      toggle.setAttribute('aria-expanded', String(!list.hidden))
    })
    heading.append(toggle)
    section.append(heading, list)
    root.append(section)
    groups.push({ list, rows })
  }

  function reorder(by) {
    for (const choice of sort.children) {
      choice.setAttribute('aria-pressed', String(choice.dataset.sort === by))
    }
    for (const { list, rows } of groups) {
      rows.sort((a, b) => {
        if (by === 'stops' && a.count !== b.count) return b.count - a.count
        return numbers.compare(a.short, b.short) || a.index - b.index
      })
      // Moving a focused button through replaceChildren drops browser focus.
      const focused = document.activeElement
      const restore = list.contains(focused)
      list.replaceChildren(...rows.map(row => row.item))
      if (restore) focused.focus()
    }
  }

  reorder('number')
}
