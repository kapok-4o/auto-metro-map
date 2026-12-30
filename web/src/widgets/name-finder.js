function folded(value) {
  return value
    .normalize('NFD')
    .toLowerCase()
    .replace(/\p{M}/gu, '')
    .replace(/\s+/gu, '')
}

function editDistanceAtMostOne(left, right) {
  const a = [...left]
  const b = [...right]
  if (Math.abs(a.length - b.length) > 1) return null
  if (a.length === b.length) {
    let differences = 0
    for (let i = 0; i < a.length; i += 1) {
      if (a[i] !== b[i]) differences += 1
      if (differences > 1) return null
    }
    return differences
  }

  const longer = a.length > b.length ? a : b
  const shorter = a.length > b.length ? b : a
  let leftIndex = 0
  let rightIndex = 0
  let skipped = false
  while (leftIndex < longer.length && rightIndex < shorter.length) {
    if (longer[leftIndex] === shorter[rightIndex]) {
      leftIndex += 1
      rightIndex += 1
    } else if (skipped) {
      return null
    } else {
      skipped = true
      leftIndex += 1
    }
  }
  return 1
}

function fieldList(station, stationAliases) {
  const fields = [{ kind: 'name', field: 'name', text: station.name }]
  const names = Object.entries(station.names ?? {}).sort(([left], [right]) => (
    left < right ? -1 : left > right ? 1 : 0
  ))
  for (const [locale, text] of names) {
    fields.push({ kind: 'translation', field: `names.${locale}`, text })
  }
  for (const text of stationAliases) fields.push({ kind: 'alias', field: 'alias', text })
  return fields.filter(item => typeof item.text === 'string' && item.text.length > 0)
}

function aliasMap(aliases) {
  const map = new Map()
  const add = (stationId, text) => {
    if (typeof stationId !== 'string' || typeof text !== 'string' || !text) return
    const values = map.get(stationId) ?? []
    values.push(text)
    map.set(stationId, values)
  }

  if (Array.isArray(aliases)) {
    for (const alias of aliases) {
      if (!alias || typeof alias !== 'object') continue
      const stationId = alias.stationId ?? alias.id
      const text = alias.name ?? alias.alias ?? alias.text
      for (const value of Array.isArray(text) ? text : [text]) add(stationId, value)
    }
  } else if (aliases && typeof aliases === 'object') {
    for (const [stationId, values] of Object.entries(aliases)) {
      for (const text of Array.isArray(values) ? values : [values]) add(stationId, text)
    }
  }
  return map
}

function match(query, text) {
  if (query === text) return { rank: 0, level: 'exact' }
  const normalizedQuery = folded(query)
  const normalizedText = folded(text)
  if (normalizedQuery === normalizedText) return { rank: 1, level: 'normalized' }
  if (!normalizedQuery || !normalizedText) return null
  if (editDistanceAtMostOne(normalizedQuery, normalizedText) === 1) {
    return { rank: 2, level: 'one-edit' }
  }
  return null
}

function bestMatch(query, station, stationAliases) {
  let best = null
  for (const [fieldIndex, field] of fieldList(station, stationAliases).entries()) {
    const result = match(query, field.text)
    if (!result) continue
    const candidate = { ...result, ...field, fieldIndex }
    if (!best || candidate.rank < best.rank ||
        (candidate.rank === best.rank && candidate.fieldIndex < best.fieldIndex)) best = candidate
  }
  return best
}

function resultButton(result) {
  const button = document.createElement('button')
  button.type = 'button'
  button.dataset.nameFinderResult = ''
  button.dataset.stationId = result.station.id
  button.dataset.stationNumber = String(result.stationNumber)
  button.dataset.nameFinderField = result.field
  button.dataset.nameFinderText = result.text
  button.dataset.nameFinderLevel = result.level
  button.className = 'name-finder__result'
  button.innerHTML = `
    <span class="name-finder__station"></span>
    <span class="name-finder__field"></span>
    <span class="name-finder__text"></span>
  `
  button.querySelector('.name-finder__station').textContent = result.station.name
  button.querySelector('.name-finder__field').textContent = result.field
  button.querySelector('.name-finder__text').textContent = result.text
  return button
}

export function mountNameFinder(container, options = {}) {
  if (!(container instanceof HTMLElement)) throw TypeError('Name finder needs an HTMLElement')
  const stations = Array.isArray(options.stations) ? options.stations : []
  const aliases = aliasMap(options.aliases)
  const input = document.createElement('input')
  const results = document.createElement('div')
  const empty = document.createElement('p')
  let composing = false

  container.replaceChildren()
  container.dataset.nameFinder = ''
  container.classList.add('name-finder')
  input.type = 'search'
  input.autocomplete = 'off'
  input.placeholder = options.placeholder ?? 'Search stations'
  input.setAttribute('aria-label', options.label ?? 'Search stations')
  input.dataset.nameFinderInput = ''
  results.dataset.nameFinderResults = ''
  results.setAttribute('role', 'listbox')
  empty.dataset.nameFinderEmpty = ''
  empty.hidden = true
  container.append(input, results, empty)

  function render() {
    const query = input.value
    results.replaceChildren()
    if (!folded(query)) {
      empty.hidden = false
      empty.textContent = options.emptyText ?? '请输入站名'
      return
    }

    const matches = []
    stations.forEach((station, index) => {
      const hit = bestMatch(query, station, aliases.get(station.id) ?? [])
      if (hit) matches.push({ ...hit, station, stationNumber: index + 1, index })
    })
    matches.sort((left, right) => left.rank - right.rank || left.index - right.index)
    for (const result of matches) {
      const button = resultButton(result)
      button.addEventListener('click', () => {
        container.dispatchEvent(new CustomEvent('station-select', {
          bubbles: true,
          detail: { stationId: result.station.id },
        }))
      })
      results.append(button)
    }
    empty.hidden = matches.length > 0
    empty.textContent = options.noResultsText ?? '没有匹配的站'
  }

  input.addEventListener('compositionstart', () => { composing = true })
  input.addEventListener('compositionend', () => {
    composing = false
    render()
  })
  input.addEventListener('input', () => {
    if (!composing) render()
  })
  render()

  return {
    input,
    results,
    refresh: render,
    destroy() { container.replaceChildren() },
  }
}

export { editDistanceAtMostOne, folded }
