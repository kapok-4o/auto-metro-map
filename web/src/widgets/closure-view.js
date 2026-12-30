// Keep the first path's display order, but identify a section in either direction.
function pair(from, to) {
  return from < to ? [from, to] : [to, from]
}

function sectionKey({ line, from, to }) {
  return JSON.stringify([line, ...pair(from, to)])
}

function serviceSections(network) {
  const sections = new Map()
  for (const { id: line, paths } of network.lines) {
    for (const path of paths) {
      for (let i = 1; i < path.length; i++) {
        const from = path[i - 1], to = path[i]
        if (from === to) continue
        const section = { line, from, to }
        const key = sectionKey(section)
        if (!sections.has(key)) sections.set(key, section)
      }
    }
  }
  return sections
}

/**
 * @param {import('../network.ts').Network} network
 * @param {string} origin Station ID
 * @param {{line: string, from: string, to: string}[]} closures
 * @param {boolean} walking Include the network's bidirectional walking links
 * @returns {Set<string>} Reachable station IDs, including the origin
 */
export function reachableStations(network, origin, closures = [], walking = false) {
  const neighbors = new Map(network.stations.map(({ id }) => [id, []]))
  if (!neighbors.has(origin)) return new Set()
  function connect(a, b) {
    neighbors.get(a).push(b)
    neighbors.get(b).push(a)
  }

  // Filter individual services before merging them into station adjacency.
  const suspended = new Set(closures.map(sectionKey))
  for (const [key, section] of serviceSections(network)) {
    if (!suspended.has(key)) connect(section.from, section.to)
  }
  if (walking) {
    for (const [a, b] of network.links ?? []) connect(a, b)
  }

  const reached = new Set([origin])
  const queue = [origin]
  for (const station of queue) {
    for (const next of neighbors.get(station)) {
      if (!reached.has(next)) {
        reached.add(next)
        queue.push(next)
      }
    }
  }
  return reached
}

function drawMap(svg, network, sections, lines) {
  function append(parent, tag, attrs) {
    const node = document.createElementNS(svg.namespaceURI, tag)
    for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value)
    parent.append(node)
    return node
  }

  const longitudes = network.stations.map(s => s.lon)
  const latitudes = network.stations.map(s => s.lat)
  const west = Math.min(...longitudes), east = Math.max(...longitudes)
  const south = Math.min(...latitudes), north = Math.max(...latitudes)
  const scale = Math.max((east - west) / 600, (north - south) / 200) || 1
  const points = new Map(network.stations.map(({ id, lon, lat }) => [id, {
    x: 360 + (lon - (west + east) / 2) / scale,
    y: 160 + ((north + south) / 2 - lat) / scale,
  }]))

  function edge(a, b, attrs) {
    return append(svg, 'line', { x1: a.x, y1: a.y, x2: b.x, y2: b.y, ...attrs })
  }
  const walks = (network.links ?? []).map(([a, b]) =>
    edge(points.get(a), points.get(b), { 'data-walk': '' }))

  // Draw all lanes on a shared track in the same direction for consistent offsets.
  const tracks = new Map()
  for (const section of sections) {
    const key = JSON.stringify(pair(section.from, section.to))
    if (!tracks.has(key)) tracks.set(key, [])
    tracks.get(key).push(section)
  }
  const lanes = new Map()
  for (const track of tracks.values()) {
    const a = points.get(track[0].from), b = points.get(track[0].to)
    const dx = b.x - a.x, dy = b.y - a.y
    track.forEach((section, i) => {
      const offset = (i - (track.length - 1) / 2) * 10 / (Math.hypot(dx, dy) || 1)
      lanes.set(section, edge(a, b, {
        transform: `translate(${-dy * offset} ${dx * offset})`,
        stroke: lines.get(section.line).color, 'data-line': section.line,
      }))
    })
  }
  const marks = new Map()
  for (const { id, name } of network.stations) {
    const { x, y } = points.get(id)
    const mark = append(svg, 'g', { transform: `translate(${x} ${y})`, 'data-station': id })
    append(mark, 'circle', { r: 10 })
    append(mark, 'path', { d: 'M-4 -4L4 4M-4 4L4 -4' })
    append(mark, 'text', { y: y < 160 ? -22 : 36, 'text-anchor': 'middle' }).textContent = name
    marks.set(id, mark)
  }
  return { lanes, walks, marks }
}

/** Mount a connectivity preview without changing the supplied Network. */
export function mountClosureView(root, network) {
  root.innerHTML = `
    <div class="controls">
      <label>From station<select name="origin"></select></label>
      <label>Line<select name="line"></select></label>
      <label>Adjacent stations<select name="section"></select></label>
      <button type="button" name="suspend">Suspend section</button>
    </div>
    <div class="workspace">
      <div>
        <figure>
          <div class="map-header">
            <div class="lines"></div>
            <label><input type="checkbox" name="walking">Walking links</label>
          </div>
          <svg viewBox="0 0 720 320" role="img"></svg>
          <figcaption>
            <span class="origin">Origin</span><span class="reachable">Reachable</span>
            <span class="unreachable">Unreachable</span><span class="closed">Suspended</span>
          </figcaption>
        </figure>
        <section class="suspensions">
          <header>
            <h2>Suspended sections</h2>
            <button type="button" name="undo">Undo</button>
            <button type="button" name="clear">Clear all</button>
          </header>
          <p>All sections are in service.</p>
          <ul></ul>
        </section>
      </div>
      <section class="stations">
        <h2>Station status</h2>
        <output></output>
        <ul></ul>
        <p>This simulation checks connectivity only. It ignores timetables and travel times.</p>
      </section>
    </div>`

  const find = selector => root.querySelector(selector)
  const origin = find('[name="origin"]')
  const line = find('[name="line"]')
  const segment = find('[name="section"]')
  const suspend = find('[name="suspend"]')
  const walking = find('[name="walking"]')
  const undo = find('[name="undo"]')
  const clear = find('[name="clear"]')
  const lines = new Map(network.lines.map(line => [line.id, line]))
  const stations = new Map(network.stations.map(s => [s.id, s.name]))
  const sections = [...serviceSections(network).values()]
  const closures = []

  function lineLabel(id) {
    const label = document.createElement('span')
    label.style.setProperty('--line', lines.get(id).color)
    label.textContent = lines.get(id).name
    return label
  }
  function sectionName({ from, to }) {
    return `${stations.get(from)} – ${stations.get(to)}`
  }
  for (const id of new Set(sections.map(s => s.line))) {
    line.add(new Option(lines.get(id).name, id))
    find('.lines').append(lineLabel(id))
  }
  const rows = new Map()
  for (const [id, name] of stations) {
    origin.add(new Option(name, id))
    const row = document.createElement('li')
    row.dataset.station = id
    row.append(name, document.createElement('span'))
    find('.stations ul').append(row)
    rows.set(id, row)
  }
  walking.disabled = !network.links?.length
  const svg = find('svg')
  const { lanes, walks, marks } = drawMap(svg, network, sections, lines)

  function updateButton() {
    suspend.disabled = !segment.value || closures.includes(sections[segment.value])
  }
  function changeLine() {
    segment.replaceChildren()
    sections.forEach((section, i) => {
      if (section.line === line.value) segment.add(new Option(sectionName(section), String(i)))
    })
    updateButton()
  }
  function update() {
    const reached = reachableStations(network, origin.value, closures, walking.checked)
    const summary = `${reached.size} / ${stations.size} reachable`
    find('output').textContent = summary
    svg.setAttribute('aria-label', `${network.name} from ${stations.get(origin.value)}, ${summary}`)
    for (const [id, row] of rows) {
      const status = id === origin.value ? 'Origin' : reached.has(id) ? 'Reachable' : 'Unreachable'
      marks.get(id).dataset.status = status
      row.dataset.status = status
      row.lastElementChild.textContent = status
    }
    for (const walk of walks) walk.style.display = walking.checked ? '' : 'none'
    const closed = new Set(closures)
    for (const [section, lane] of lanes) lane.dataset.closed = String(closed.has(section))
    const list = find('.suspensions ul')
    list.replaceChildren()
    for (const section of closures) {
      const item = document.createElement('li')
      item.append(lineLabel(section.line), sectionName(section))
      list.append(item)
    }
    find('.suspensions p').hidden = closures.length > 0
    undo.disabled = clear.disabled = closures.length === 0
    updateButton()
  }

  line.addEventListener('change', changeLine)
  segment.addEventListener('change', updateButton)
  origin.addEventListener('change', update)
  walking.addEventListener('change', update)
  suspend.addEventListener('click', () => {
    closures.push(sections[segment.value])
    update()
  })
  undo.addEventListener('click', () => {
    closures.pop()
    update()
  })
  clear.addEventListener('click', () => {
    closures.length = 0
    update()
  })
  changeLine()
  update()
}
