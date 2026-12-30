/**
 * Keep the original line table. Both lane order and stopping services come
 * from the individual features, independently of the order of selection.
 * @param {import('../morph/model.ts').Map} map
 * @param {Iterable<number>} selected Indices into map.lines
 */
export function filterMap(map, selected) {
  const selection = new Set(selected)
  const matches = line => selection.has(line)
  const tracks = map.tracks
    .map(track => ({ ...track, lines: track.lines.filter(matches) }))
    .filter(track => track.lines.length)

  const stations = []
  const ids = new Set()
  const indices = new Map()
  for (const [index, station] of map.stations.entries()) {
    const lines = station.lines.filter(matches)
    if (!lines.length) continue
    indices.set(index, stations.length)
    ids.add(station.id)
    stations.push({ ...station, lines })
  }

  // Split markers share a name and count as one stop. Links and groups
  // reference marker positions in the station array, not station IDs.
  const view = {
    ...map, tracks, stations, stationCount: ids.size,
    labels: map.labels.filter(label => ids.has(label.station)),
  }
  function remap(groups) {
    return groups
      .map(group => group.filter(i => indices.has(i)).map(i => indices.get(i)))
      .filter(group => group.length >= 2)
  }
  if (map.links) view.links = remap(map.links)
  if (map.station_groups) view.station_groups = remap(map.station_groups)
  return view
}

/** Render a fresh view on mount and after each change. Treat shared geometry as read-only. */
export function mountLineFilter(root, initialMap, render) {
  function setMap(map) {
    const field = document.createElement('fieldset')
    const legend = document.createElement('legend')
    legend.textContent = 'Lines'
    const all = document.createElement('button')
    all.type = 'button'
    all.dataset.all = ''
    all.textContent = 'Show all'
    const count = document.createElement('output')
    field.append(legend, all)

    function update() {
      const selected = inputs.filter(input => input.checked).map(input => Number(input.value))
      const view = filterMap(map, selected)
      count.textContent = `${view.stationCount} ${view.stationCount === 1 ? 'station' : 'stations'}`
      all.disabled = selected.length === inputs.length
      render(view)
    }

    function select(only) {
      inputs.forEach((input, i) => { input.checked = only === undefined || i === only })
      update()
    }

    const inputs = map.lines.map((line, i) => {
      const row = document.createElement('div')
      const label = document.createElement('label')
      const input = document.createElement('input')
      input.type = 'checkbox'
      input.value = String(i)
      input.checked = true
      input.addEventListener('change', update)
      const badge = document.createElement('span')
      badge.style.backgroundColor = line.color
      badge.textContent = line.short
      label.append(input, badge, line.name)
      const only = document.createElement('button')
      only.type = 'button'
      only.dataset.only = String(i)
      only.textContent = 'Only'
      only.setAttribute('aria-label', `Only show ${line.name}`)
      only.addEventListener('click', () => select(i))
      row.append(label, only)
      field.append(row)
      return input
    })
    all.addEventListener('click', () => select())
    field.append(count)
    root.replaceChildren(field)
    update()
  }

  setMap(initialMap)
  return { setMap }
}
