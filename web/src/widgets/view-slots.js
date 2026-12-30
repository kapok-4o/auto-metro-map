// Mirror view.ts's xMidYMid meet projection in a native browser module.
// Keep the midpoint relative to the drawing origin until converting to cells.
function grid(frame) {
  if (!frame?.box) return null
  const { mapId, box, width, height } = frame
  if (!Number.isFinite(mapId) && !(typeof mapId === 'string' && mapId.trim())) return null
  const { x, y, width: w, height: h, origin = [0, 0], cell = 40 } = box
  if (!Array.isArray(origin) || origin.length !== 2 ||
      ![x, y, w, h, width, height, cell, ...origin].every(Number.isFinite) ||
      Math.min(w, h, width, height, cell) <= 0) return null
  const scale = Math.min(width / w, height / h) * cell
  if (!Number.isFinite(scale) || scale <= 0) return null
  return { origin, scale, x: (x + w / 2) / cell, y: (y + h / 2) / cell }
}

/** Convert a view.ts View into a viewport-independent snapshot. */
export function captureView(frame, view) {
  const g = grid(frame)
  if (!g || !view || ![view.x, view.y, view.zoom].every(Number.isFinite) || view.zoom <= 0) return null
  const scale = g.scale * view.zoom
  const center = [
    g.origin[0] + (g.x - view.x / scale),
    g.origin[1] + (g.y - view.y / scale),
  ]
  if (!center.every(Number.isFinite)) return null
  return { mapId: frame.mapId, center, zoom: view.zoom }
}

/** Compute the entire replacement first. A null result leaves the caller's view untouched. */
export function restoreView(frame, slot) {
  if (!slot || slot.mapId !== frame?.mapId) return null
  const g = grid(frame)
  const { center, zoom: saved } = slot
  if (!g || !Array.isArray(center) || center.length !== 2 ||
      !Number.isFinite(saved) || saved <= 0 || !center.every(Number.isFinite)) return null
  const zoom = Math.max(.25, Math.min(16, saved))
  const scale = g.scale * zoom
  const x = (g.x - (center[0] - g.origin[0])) * scale
  const y = (g.y - (center[1] - g.origin[1])) * scale
  return Number.isFinite(x) && Number.isFinite(y) ? { x, y, zoom } : null
}

/**
 * The host supplies a viewport, map id, view.ts Box and synchronous onView(view).
 * Call setView after panning or zooming and setMap when replacing the drawing.
 * Returning false from onView rejects a view before it becomes current.
 */
export function mountViewSlots(host, { viewport, mapId, box, onView }) {
  const slots = []
  let nextId = 1
  let current = null
  let editing = null
  let camera
  let view = { x: 0, y: 0, zoom: 1 }

  host.innerHTML = `
    <form>
      <input aria-label="Bookmark name" placeholder="Name this view" autocomplete="off">
      <button type="submit">Save</button>
      <button type="button" hidden>Cancel</button>
    </form>
    <p role="status"></p>
    <ol aria-label="Saved views"></ol>`
  const form = host.querySelector('form')
  const input = form.querySelector('input')
  const submit = form.querySelector('[type=submit]')
  const cancel = form.querySelector('[type=button]')
  const status = host.querySelector('[role=status]')
  const list = host.querySelector('ol')

  function frame() {
    // Rounding to clientWidth/clientHeight shifts off-centre stations at high zoom.
    const { width, height } = viewport.getBoundingClientRect()
    return { mapId, box, width, height }
  }

  function select(id) {
    if (current === id) return
    current = id
    for (const row of list.children) {
      row.querySelector('[data-action=restore]').setAttribute('aria-current', row.dataset.id === current)
    }
  }

  // Always reproject from the saved grid point, never from the last rounded pixel offset.
  function show(target, snapshot, id) {
    const next = restoreView(target, snapshot)
    if (!next || onView(next) === false) return false
    view = next
    camera = { mapId: snapshot.mapId, center: snapshot.center, zoom: next.zoom }
    select(id)
    return true
  }

  function setView(next) {
    const target = frame()
    return show(target, captureView(target, next), null)
  }

  function setMap(id, bounds) {
    const target = { ...frame(), mapId: id, box: bounds }
    const keep = camera && id === mapId
    const snapshot = keep ? camera : captureView(target, { x: 0, y: 0, zoom: 1 })
    if (!show(target, snapshot, keep ? current : null)) return false
    mapId = id
    box = bounds
    status.textContent = ''
    render()
    return true
  }

  function restore(id) {
    const slot = slots.find(item => item.id === id)
    if (slot && slot.mapId !== mapId) {
      status.textContent = 'Switch to ' + slot.mapId + ' to open this view.'
      return false
    }
    if (!show(frame(), slot, id)) {
      status.textContent = 'Cannot restore this view.'
      return false
    }
    status.textContent = 'Opened ' + slot.name + '.'
    return true
  }

  function edit(slot) {
    editing = slot ?? null
    input.value = slot?.name ?? ''
    submit.textContent = slot ? 'Rename' : 'Save'
    cancel.hidden = !slot
    status.textContent = ''
    input.focus()
    input.select()
  }

  form.addEventListener('submit', event => {
    event.preventDefault()
    const name = input.value.trim()
    if (!name) {
      status.textContent = 'Enter a bookmark name.'
      input.focus()
      return
    }
    if (editing) {
      editing.name = name
    } else {
      if (!camera || !grid(frame())) {
        status.textContent = 'Cannot save this view.'
        return
      }
      const id = String(nextId++)
      slots.push({ id, name, ...camera })
      current = id
    }
    edit(null)
    render()
    status.textContent = 'Saved ' + name + '.'
  })
  cancel.addEventListener('click', () => edit(null))
  input.addEventListener('keydown', event => {
    if (event.key === 'Escape' && editing) edit(null)
  })

  function focusRow(index, action = 'restore') {
    const row = list.children[index]
    if (!row) return input.focus()
    const button = row.querySelector('[data-action="' + action + '"]')
    if (!button.disabled) button.focus()
    else row.querySelector('button:enabled').focus()
  }

  function move(index, to) {
    const [slot] = slots.splice(index, 1)
    slots.splice(to, 0, slot)
    render()
    focusRow(to, to < index ? 'up' : 'down')
    status.textContent = slot.name + ' moved to position ' + (to + 1) + '.'
  }

  function remove(index) {
    const [slot] = slots.splice(index, 1)
    if (slot.id === current) current = null
    if (editing === slot) edit(null)
    render()
    focusRow(Math.min(index, slots.length - 1))
    status.textContent = 'Deleted ' + slot.name + '.'
  }

  function render() {
    list.replaceChildren()
    for (const [index, slot] of slots.entries()) {
      const row = document.createElement('li')
      const { id, name, mapId: map, center, zoom } = slot
      Object.assign(row.dataset, { id, mapId: map, center, zoom })
      row.innerHTML = `
        <button type="button" data-action="restore">
          <span class="slot-name"></span><small></small>
        </button>
        <button type="button" data-action="up" aria-label="Move up">↑</button>
        <button type="button" data-action="down" aria-label="Move down">↓</button>
        <button type="button" data-action="rename">Rename</button>
        <button type="button" data-action="delete">Delete</button>`
      const [open, up, down, rename, del] = row.querySelectorAll('button')
      row.querySelector('.slot-name').textContent = name
      const point = center.map(value => Number(value.toFixed(2))).join(', ')
      row.querySelector('small').textContent = `${map} · (${point}) · ${Number(zoom.toFixed(2))}×`
      open.disabled = map !== mapId
      open.setAttribute('aria-current', id === current)
      open.onclick = () => restore(id)
      rename.onclick = () => edit(slot)
      del.onclick = () => remove(index)
      up.disabled = index === 0
      down.disabled = index === slots.length - 1
      up.onclick = () => move(index, index - 1)
      down.onclick = () => move(index, index + 1)
      list.append(row)
    }
  }

  setMap(mapId, box)
  const observer = new ResizeObserver(() => {
    if (camera) show(frame(), camera, current)
    else setMap(mapId, box)
  })
  observer.observe(viewport)
  return {
    get view() { return { ...view } },
    setView, setMap, restore,
    destroy() {
      observer.disconnect()
      host.replaceChildren()
    },
  }
}
