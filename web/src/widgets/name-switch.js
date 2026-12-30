// Match the map engine: an exact station language key, or the original name.
// A regional code is independent of the corresponding UI locale.
export function resolveName({ name, names }, code) {
  if (!code) return { text: name, missing: false }
  const text = Object.hasOwn(names ?? {}, code) ? names[code] : ''
  if (typeof text === 'string' && text.trim()) return { text, missing: false }
  return { text: name, missing: true }
}

function languages(stations) {
  const codes = new Set()
  for (const station of stations) {
    for (const code of Object.keys(station.names ?? {})) if (code.trim()) codes.add(code)
  }
  return [...codes].sort()
}

function languageLabel(code) {
  if (code === 'local') return '本地名 · local'
  try {
    const name = new Intl.DisplayNames(['zh'], { type: 'language' }).of(code)
    if (name && name !== code) return name + ' · ' + code
  } catch {
    // Networks can also use custom keys.
  }
  return code
}

function isolated(text) {
  const name = document.createElement('bdi')
  name.dir = 'auto'
  name.textContent = text
  return name
}

function fillCell(cell, name) {
  cell.replaceChildren(isolated(name.text))
  if (name.missing) {
    const fallback = document.createElement('small')
    fallback.textContent = '缺译 · 回退原文'
    cell.append(fallback)
  }
}

// Each station adds an `at` point and optional label `side` to its id, name
// and names. Track points and stations share a 0–100 schematic grid.
export function mountNameSwitch(root, network) {
  function setNetwork({ stations, tracks }) {
    root.dataset.nameSwitch = ''
    root.innerHTML = `
      <div class="controls">
        <label>左列<select aria-label="左列语言"></select></label>
        <button type="button" class="swap" aria-label="交换两列" title="交换两列">⇄</button>
        <label>右列<select aria-label="右列语言"></select></label>
        <input type="search" dir="auto" placeholder="查找站名或站号" aria-label="查找站名或站号">
        <label title="按两列实际显示的站名比较"><input type="checkbox">只显示差异</label>
      </div>
      <div class="comparison">
        <figure>
          <figcaption>线路简图 <span></span></figcaption>
          <div class="diagram">
            <svg aria-hidden="true" viewBox="0 0 100 100" fill="none"></svg>
          </div>
          <output>点选图上车站或表格行，查看原名</output>
        </figure>
        <div class="listing">
          <div class="scroll">
            <table aria-label="站名对照">
              <thead><tr><th>站号</th><th></th><th></th></tr></thead>
              <tbody></tbody>
            </table>
          </div>
          <output></output>
        </div>
      </div>`
    const [left, right] = root.querySelectorAll('select')
    const search = root.querySelector('input[type=search]')
    const different = root.querySelector('input[type=checkbox]')
    const diagram = root.querySelector('.diagram')
    const svg = diagram.querySelector('svg')
    const [selection, count] = root.querySelectorAll('output')
    const table = root.querySelector('table')
    const codes = languages(stations)
    left.add(new Option('原名', ''))
    for (const code of codes) left.add(new Option(languageLabel(code), code))
    for (const option of left.options) right.add(option.cloneNode(true))
    right.value = codes.includes('en') ? 'en' : codes[0] ?? ''

    for (const track of tracks) {
      const path = document.createElementNS(svg.namespaceURI, 'polyline')
      path.setAttribute('points', track.points.join(' '))
      path.setAttribute('stroke', track.color)
      svg.append(path)
    }

    const entries = stations.map(station => {
      const marker = document.createElement('button')
      marker.type = 'button'
      marker.dataset.stationId = station.id
      marker.dataset.side = station.side ?? 'right'
      marker.style.left = station.at[0] + '%'
      marker.style.top = station.at[1] + '%'
      marker.append(station.id, isolated(''))
      diagram.append(marker)

      const row = table.tBodies[0].insertRow()
      row.dataset.stationId = station.id
      const header = document.createElement('th')
      header.scope = 'row'
      const number = document.createElement('button')
      number.type = 'button'
      number.textContent = station.id
      const badge = document.createElement('small')
      badge.textContent = '同文'
      header.append(number, badge)
      row.append(header)
      const entry = { station, marker, row, badge, left: row.insertCell(), right: row.insertCell() }
      marker.addEventListener('click', () => select(entry, true))
      row.addEventListener('click', () => select(entry, false))
      return entry
    })

    let selected
    function select(entry, fromMap) {
      if (selected) {
        selected.marker.removeAttribute('aria-current')
        selected.row.removeAttribute('aria-current')
      }
      selected = entry
      const { station, marker, row } = entry
      marker.setAttribute('aria-current', 'true')
      row.setAttribute('aria-current', 'true')
      selection.replaceChildren(isolated(station.id), ' 原名 ', isolated(station.name))
      // A hidden row must be reachable from its marker.
      if (fromMap && row.hidden) {
        if (entry.same) different.checked = false
        if (!entry.matches) search.value = ''
        filterRows()
      }
      const target = fromMap ? row : marker
      target.scrollIntoView({ block: 'nearest' })
    }

    function filterRows() {
      const query = search.value.trim()
      const needle = query.toLowerCase()
      let visible = 0
      for (const entry of entries) {
        entry.matches = !needle || entry.terms.some(term => term.toLowerCase().includes(needle))
        entry.row.hidden = (different.checked && entry.same) || !entry.matches
        if (!entry.row.hidden) visible++
      }
      count.textContent = visible + ' / ' + entries.length + ' 站'
      if (!visible) {
        if (query) count.append(' · 未找到 ', isolated(query))
        else count.append(' · 没有符合条件的车站')
      }
    }

    function compare() {
      const headings = table.tHead.rows[0].cells
      headings[1].textContent = left.selectedOptions[0].text
      headings[2].textContent = right.selectedOptions[0].text
      root.querySelector('figcaption span').textContent = '左列 · ' + headings[1].textContent
      for (const entry of entries) {
        const { station, marker } = entry
        const a = resolveName(station, left.value)
        const b = resolveName(station, right.value)
        fillCell(entry.left, a)
        fillCell(entry.right, b)
        entry.same = a.text === b.text
        entry.badge.hidden = !entry.same
        marker.querySelector('bdi').textContent = a.text
        entry.terms = [station.id, station.name, a.text, b.text]
      }
      filterRows()
    }

    left.addEventListener('change', compare)
    right.addEventListener('change', compare)
    search.addEventListener('input', filterRows)
    different.addEventListener('change', filterRows)
    root.querySelector('.swap').addEventListener('click', () => {
      const code = left.value
      left.value = right.value
      right.value = code
      compare()
    })
    compare()
  }

  setNetwork(network)
  return { setNetwork }
}
