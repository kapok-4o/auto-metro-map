const earthRadiusKm = 6371.0088
const radians = Math.PI / 180

// Haversine on station coordinates, taking the short arc across the date line.
function distanceKm(a, b) {
  const delta = Math.abs(b.lon - a.lon)
  const lat = Math.sin((b.lat - a.lat) * radians / 2)
  const lon = Math.sin(Math.min(delta, 360 - delta) * radians / 2)
  const h = lat * lat + Math.cos(a.lat * radians) * Math.cos(b.lat * radians) * lon * lon
  return 2 * earthRadiusKm * Math.asin(Math.sqrt(Math.min(1, h)))
}

function isLoop(stops) {
  return stops.length > 2 && stops[0].id === stops.at(-1).id
}

/**
 * @param {import('../network.ts').Station[]} stops One path in calling order, including repeats.
 * @param {number} from Zero-based occurrence in stops.
 * @param {number} to Zero-based occurrence in stops.
 * @param {'forward' | 'reverse'} direction Only applies to loops.
 */
export function measureTrip(stops, from, to, direction = 'forward') {
  if (![from, to].every(i => Number.isInteger(i) && i >= 0 && i < stops.length)) {
    throw new RangeError('Stop position outside the selected path')
  }
  const loop = isLoop(stops)
  const step = loop ? (direction === 'reverse' ? -1 : 1) : Math.sign(to - from)
  const last = stops.length - 1
  let hops = Math.abs(to - from)
  // The closing call and the first call share a position when wrapping.
  // Selecting them explicitly measures one lap, whereas from === to is zero.
  if (loop && step * (to - from) < 0 && hops < last) hops = last - hops

  const visits = [{ index: from, legKm: 0 }]
  let alongKm = 0
  for (let i = 1; i <= hops; i++) {
    let index = from + i * step
    if (i === hops) index = to
    else if (loop) index = (index + last) % last
    const legKm = distanceKm(stops[visits.at(-1).index], stops[index])
    alongKm += legKm
    visits.push({ index, legKm })
  }
  return { hops, visits, alongKm, directKm: distanceKm(stops[from], stops[to]) }
}

/** @param {import('../network.ts').Network} network */
export function mountTripRuler(root, network) {
  const stations = new Map(network.stations.map(station => [station.id, station]))
  root.innerHTML = `
    <div class="controls">
      <label>行车路径<select name="path"></select></label>
      <label hidden>环线方向
        <select name="direction">
          <option value="forward">顺序</option>
          <option value="reverse">逆序</option>
        </select>
      </label>
      <div class="endpoints">
        <label>起点<select name="from"></select></label>
        <label>终点<select name="to"></select></label>
      </div>
      <div class="actions">
        <button type="button" data-swap>反选起终点</button>
        <button type="button" data-clear>清除</button>
      </div>
      <output>
        <span>乘坐站数<strong><b data-hops></b> 站</strong><small>含起终点共 <b data-count></b> 站</small></span>
        <span>沿途距离<strong><b data-along></b> km</strong></span>
        <span>两端直距<strong><b data-direct></b> km</strong></span>
      </output>
      <p>站间估算 · 按车站经纬度逐段累加球面距离，实际轨道里程可能不同。</p>
    </div>
    <section class="itinerary">
      <h2>沿途停站</h2>
      <p>请选择起点和终点。</p>
      <ol></ol>
    </section>`

  const find = selector => root.querySelector(selector)
  const path = find('[name=path]')
  const from = find('[name=from]')
  const to = find('[name=to]')
  const direction = find('[name=direction]')
  const swap = find('[data-swap]')
  const clear = find('[data-clear]')
  const list = find('ol')
  const paths = []
  let stops
  for (const line of network.lines) {
    for (const [index, ids] of line.paths.entries()) {
      if (ids.length < 2) continue
      const calls = ids.map(id => stations.get(id))
      const origin = calls[0].name
      const ends = isLoop(calls) ? `${origin}环行` : `${origin} → ${calls.at(-1).name}`
      path.add(new Option(`${line.name} · 路径 ${index + 1}（${ends}）`, String(paths.length)))
      paths.push({ stops: calls, color: line.color })
    }
  }

  function update() {
    const incomplete = !from.value || !to.value
    swap.disabled = incomplete
    clear.disabled = !from.value && !to.value
    find('output').hidden = incomplete
    find('.itinerary p').hidden = !incomplete
    list.replaceChildren()
    if (incomplete) return

    const trip = measureTrip(stops, Number(from.value), Number(to.value), direction.value)
    find('[data-hops]').textContent = trip.hops
    find('[data-count]').textContent = trip.visits.length
    find('[data-along]').textContent = trip.alongKm.toFixed(3)
    find('[data-direct]').textContent = trip.directKm.toFixed(3)
    for (const [i, { index, legKm }] of trip.visits.entries()) {
      const row = document.createElement('li')
      row.dataset.index = index
      const number = document.createElement('span')
      number.textContent = index + 1
      row.append(number, stops[index].name)
      if (i) {
        const leg = document.createElement('small')
        leg.textContent = `${legKm.toFixed(3)} km`
        row.append(leg)
      }
      list.append(row)
    }
  }

  function selectPath() {
    const selected = paths[path.selectedIndex]
    stops = selected.stops
    const loop = isLoop(stops)
    direction.parentElement.hidden = !loop
    direction.value = 'forward'
    list.style.setProperty('--line', selected.color)
    for (const input of [from, to]) {
      input.replaceChildren(new Option('选择车站', ''))
      stops.forEach((station, i) => {
        const closing = loop && i === stops.length - 1 ? '（回到首站）' : ''
        input.add(new Option(`${i + 1} · ${station.name}${closing}`, String(i)))
      })
    }
    from.value = '0'
    to.value = String(stops.length - 1)
    update()
  }

  path.addEventListener('change', selectPath)
  for (const input of [from, to, direction]) input.addEventListener('change', update)
  clear.addEventListener('click', () => {
    from.value = to.value = ''
    update()
  })
  swap.addEventListener('click', () => {
    const start = from.value
    from.value = to.value
    to.value = start
    if (isLoop(stops)) direction.value = direction.value === 'forward' ? 'reverse' : 'forward'
    update()
  })
  selectPath()
}
