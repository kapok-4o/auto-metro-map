/**
 * Stops have unique string IDs and x/y in CSS pixels relative to the marker layer.
 * Process IDs in lexical order. Join the nearest eligible existing anchor (lower
 * ID wins ties), or start a group. Only anchors attract stops: A-B-C doesn't
 * pull C into A's group through B. Anchors never move, so the diameter is at
 * most 2 * radius. A tighter limit applies to every pair, including the anchor.
 */
export function clusterStops(stops, radius, maxDiameter = 2 * radius) {
  if (![radius, maxDiameter].every(Number.isFinite) || radius < 0 || maxDiameter < 0) {
    throw new RangeError('Expected non-negative pixel distances')
  }
  const groups = []
  const byId = new Map()
  const cells = new Map()
  const size = radius || 1
  const ordered = [...stops].sort((a, b) => a.id < b.id ? -1 : a.id > b.id ? 1 : 0)

  for (const stop of ordered) {
    const { id, x, y } = stop
    if (byId.has(id)) throw new Error('Duplicate stop ID')
    if (!Number.isFinite(x) || !Number.isFinite(y)) throw new Error('Invalid stop position')
    const col = Math.floor(x / size), row = Math.floor(y / size)
    let best
    let nearest = radius
    // Index only anchors. A radius search crosses at most one cell per axis.
    for (let dx = -1; dx <= 1; dx++) {
      for (let dy = -1; dy <= 1; dy++) {
        const candidates = cells.get(`${col + dx}:${row + dy}`)
        if (!candidates) continue
        for (const group of candidates) {
          const distance = Math.hypot(group.x - x, group.y - y)
          if (distance > nearest || (distance === nearest && best && group.id > best.id)) continue
          if (maxDiameter < 2 * radius &&
              group.members.some(p => Math.hypot(p.x - x, p.y - y) > maxDiameter)) continue
          best = group
          nearest = distance
        }
      }
    }
    if (!best) {
      best = { id, x, y, members: [] }
      groups.push(best)
      const key = `${col}:${row}`
      if (!cells.has(key)) cells.set(key, [])
      cells.get(key).push(best)
    }
    best.members.push(stop)
    byId.set(id, best)
  }
  return { groups, byId }
}

function button(text) {
  const node = document.createElement('button')
  node.type = 'button'
  node.textContent = text
  return node
}

/**
 * Mount on a positioned overlay. Call update with visible, projected stops after
 * each view or filter change. Selection emits station-select with the original ID.
 */
export function mountStopClusters(host, { radius = 34, maxDiameter } = {}) {
  let picker, selectedId
  host.tabIndex = -1

  function close(restoreFocus = false) {
    if (!picker) return
    const { marker, panel } = picker
    picker = null
    marker.setAttribute('aria-expanded', 'false')
    panel.remove()
    if (restoreFocus) marker.focus()
  }

  host.addEventListener('keydown', event => {
    if (picker && event.key === 'Escape') {
      event.preventDefault()
      close(true)
    }
  })
  host.addEventListener('focusout', event => {
    const next = event.relatedTarget
    if (picker && next !== picker.marker && !picker.panel.contains(next)) close()
  })

  function select(marker, stationId) {
    close(true)
    selectedId = stationId
    host.querySelector('[aria-current]')?.removeAttribute('aria-current')
    marker.setAttribute('aria-current', 'true')
    host.dispatchEvent(new CustomEvent('station-select', { bubbles: true, detail: { stationId } }))
  }

  function toggle(marker, group) {
    if (picker?.marker === marker) return close(true)
    close()
    marker.setAttribute('aria-expanded', 'true')
    const panel = document.createElement('div')
    picker = { marker, panel }
    panel.className = 'stop-picker'
    panel.setAttribute('role', 'group')
    panel.setAttribute('aria-label', 'Choose a station')
    for (const { id, name } of group.members) {
      const item = button(name ?? id)
      item.dataset.stationId = id
      item.addEventListener('click', () => select(marker, id))
      panel.append(item)
    }
    const gap = marker.offsetHeight / 2 + 4
    const below = group.y < host.clientHeight / 2
    panel.style.position = 'absolute'
    panel.style.maxHeight = Math.max(0, (below ? host.clientHeight - group.y : group.y) - gap) + 'px'
    panel.style.overflow = 'auto'
    marker.after(panel)
    const left = Math.min(group.x - panel.offsetWidth / 2, host.clientWidth - panel.offsetWidth)
    panel.style.left = Math.max(0, left) + 'px'
    panel.style.top = (below ? group.y + gap : group.y - gap - panel.offsetHeight) + 'px'
    panel.firstElementChild.focus()
  }

  function update(stops) {
    const { groups, byId } = clusterStops(stops, radius, maxDiameter)
    const active = document.activeElement
    const focusedId = host.contains(active) ? active.dataset.stationId ?? active.dataset.cluster : undefined
    close()
    if (!byId.has(selectedId)) selectedId = undefined
    const markers = groups.map(group => {
      const count = group.members.length
      const marker = button(count)
      marker.dataset.cluster = group.id
      marker.style.position = 'absolute'
      marker.style.transform = 'translate(-50%, -50%)'
      marker.style.left = group.x + 'px'
      marker.style.top = group.y + 'px'
      if (byId.get(selectedId) === group) marker.setAttribute('aria-current', 'true')
      if (count === 1) {
        marker.title = group.members[0].name ?? group.id
        marker.addEventListener('click', () => select(marker, group.id))
      } else {
        marker.title = `${count} stations`
        marker.setAttribute('aria-expanded', 'false')
        marker.addEventListener('click', () => toggle(marker, group))
      }
      marker.setAttribute('aria-label', marker.title)
      return marker
    })
    host.replaceChildren(...markers)
    if (focusedId !== undefined) {
      const target = markers[groups.indexOf(byId.get(focusedId))] ?? markers[0] ?? host
      target.focus({ preventScroll: true })
    }
    return { groups, byId }
  }

  return { update }
}
