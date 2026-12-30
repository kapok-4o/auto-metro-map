const list = new Intl.ListFormat('en')
let readerNumber = 0

function element(tag, text = '') {
  const node = document.createElement(tag)
  node.textContent = text
  return node
}

function displayNames(items) {
  const counts = new Map()
  for (const { name } of items) counts.set(name, (counts.get(name) ?? 0) + 1)
  return new Map(items.map(({ id, name }) => [
    id, !name.trim() ? id : counts.get(name) > 1 ? `${name} (${id})` : name,
  ]))
}

function indexTransfers(network, stationNames, lineNames) {
  const services = new Map()
  const walks = new Map()
  for (const { id } of network.stations) {
    services.set(id, new Set())
    walks.set(id, new Set())
  }
  for (const line of network.lines) {
    for (const path of line.paths) {
      for (const id of path) services.get(id).add(line.id)
    }
  }
  for (const [a, b] of network.links ?? []) {
    walks.get(a).add(b)
    walks.get(b).add(a)
  }

  return (id, currentLine) => {
    // Prefer an on-site interchange when the same service is also a walk away.
    const mentioned = new Set([currentLine])
    function connections(station) {
      const names = []
      for (const line of services.get(station)) {
        if (mentioned.has(line)) continue
        mentioned.add(line)
        names.push(lineNames.get(line))
      }
      return list.format(names)
    }
    const direct = connections(id)
    const notes = direct ? [`Transfer to ${direct}.`] : []
    for (const target of walks.get(id)) {
      const lines = connections(target)
      if (lines) notes.push(`Walk to ${stationNames.get(target)} for ${lines}.`)
    }
    return notes
  }
}

function describePath(path, reverse, stations) {
  const route = reverse ? [...path].reverse() : [...path]
  const origin = stations.get(route[0])
  const end = stations.get(route.at(-1))
  if (route.length < 3 || route[0] !== route.at(-1)) {
    return { route, journey: route.length === 1 ? origin : `${origin} to ${end}` }
  }
  // A lap closes on the origin. Retracing the first edge is a return visit.
  const loop = route[1] !== route.at(-2)
  if (loop) route.pop()
  const journey = `${loop ? 'Loop' : 'Return trip'} from ${origin} via ${stations.get(route[1])}`
  return { route, journey, loop }
}

/** Mount below a page heading. Each path is a separate itinerary in reading order.
 * @param {HTMLElement} root
 * @param {import('../network.ts').Network} network
 */
export function mountLineReader(root, network) {
  const prefix = `line-reader-${++readerNumber}`
  const stations = displayNames(network.stations)
  const lines = displayNames(network.lines)
  const transfers = indexTransfers(network, stations, lines)
  const controls = element('div')
  function select(label) {
    const field = element('label', label)
    const input = element('select')
    field.append(input)
    controls.append(field)
    return input
  }
  const line = select('Line')
  const direction = select('Direction')
  for (const service of network.lines) {
    if (service.paths.some(path => path.length)) {
      line.add(new Option(lines.get(service.id), service.id))
    }
  }
  direction.add(new Option('Forward', 'forward'))
  direction.add(new Option('Reverse', 'reverse'))
  const next = element('button', 'Next transfer')
  const start = element('button', 'Back to start')
  next.type = start.type = 'button'
  controls.append(next, start)
  const status = element('div')
  status.setAttribute('role', 'status')
  status.setAttribute('aria-label', 'Reading progress')
  status.setAttribute('aria-live', 'polite')
  status.setAttribute('aria-atomic', 'true')
  const itinerary = element('section')
  root.replaceChildren(controls, status, itinerary)

  // Index visits, not station IDs. A return trip can call at the same stop twice.
  const visits = []
  let position = 0
  function mark(index, focus, message = '') {
    visits[position]?.item.removeAttribute('aria-current')
    position = index
    const { item, progress } = visits[index]
    item.setAttribute('aria-current', 'step')
    if (focus) item.focus()
    status.textContent = progress + message
  }

  function render() {
    const service = network.lines.find(candidate => candidate.id === line.value)
    const title = `${lines.get(line.value)} · ${direction.selectedOptions[0].text}`
    const paths = service.paths.filter(path => path.length)
    const branches = new Map()
    paths.forEach((path, index) => {
      for (const id of new Set(path)) {
        if (!branches.has(id)) branches.set(id, [])
        branches.get(id).push(String(index + 1))
      }
    })
    visits.length = 0
    itinerary.replaceChildren(element('h2', title))
    paths.forEach((path, index) => {
      const { route, journey, loop } = describePath(path, direction.value === 'reverse', stations)
      const branch = paths.length > 1 ? `Branch ${index + 1}` : ''
      const heading = element('h3', branch ? `${branch} · ${journey}` : journey)
      heading.id = `${prefix}-path-${index}`
      const stops = element('ol')
      stops.setAttribute('aria-labelledby', heading.id)
      itinerary.append(heading, stops)

      route.forEach((id, stop) => {
        const item = element('li')
        const name = element('h4', stations.get(id))
        const details = element('div')
        name.id = `${heading.id}-stop-${stop}`
        details.id = `${name.id}-details`
        item.tabIndex = -1
        item.setAttribute('aria-labelledby', name.id)
        item.setAttribute('aria-describedby', details.id)
        const notes = transfers(id, service.id)
        if (!notes.length) details.append(element('p', 'No transfers.'))
        for (const note of notes) details.append(element('p', note))
        const shared = branches.get(id)
        if (shared.length > 1) details.append(element('small', `Shared by branches ${list.format(shared)}.`))
        if (stop > 0 && route[stop - 1] === route[stop + 1]) {
          details.append(element('small', 'Turns back here.'))
        }
        if (loop && stop === route.length - 1) {
          details.append(element('small', `Loop returns to ${stations.get(route[0])}.`))
        }
        item.append(name, details)
        stops.append(item)
        const progress = `${title}. ${branch ? branch + '. ' : ''}Stop ${stop + 1} of ${route.length}. ${name.textContent}.`
        visits.push({ item, progress, transfer: notes.length > 0 })
      })
    })
    mark(0, false)
  }

  line.addEventListener('change', () => {
    direction.value = 'forward'
    render()
  })
  direction.addEventListener('change', render)
  next.addEventListener('click', () => {
    for (let i = position + 1; i < visits.length; i++) {
      if (visits[i].transfer) return mark(i, true)
    }
    mark(position, true, ' No more transfers.')
  })
  start.addEventListener('click', () => mark(0, true))
  render()
}
