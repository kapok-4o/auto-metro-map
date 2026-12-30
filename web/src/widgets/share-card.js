const limit = 8
const ordinal = index => String(index + 1).padStart(2, '0')

// Only plain display labels reach the canvas. Attribution can include links.
function label(text = '') {
  return text.replace(/(?:\b[a-z]+:\/\/|\/\/|www\.|mailto:)\S+/gi, '').replace(/\s+/g, ' ').trim()
}

function credit(attribution) {
  // Imported credits sometimes include filenames, bare domains or timestamps.
  const metadata = /\.[a-z]\w+\b|\d{4}[-/.年]\d{1,2}[-/.月]\d{1,2}|\d{1,2}[:：]\d{2}/i
  return label(attribution).split(' ').filter(word => !metadata.test(word)).join(' ') || '本地线网数据'
}

/** @param {import('../network.ts').Network} network */
function routesFor(network) {
  const stations = new Map(network.stations.map(({ id, name }) =>
    [id, { name: label(name), lines: new Set(), walk: new Set() }]))
  const routes = []
  for (const line of network.lines) {
    for (const [index, ids] of line.paths.entries()) {
      const stops = ids.map(id => stations.get(id))
      for (const stop of stops) stop.lines.add(line)
      if (stops.length >= 2) routes.push({ line, index, stops })
    }
  }
  for (const [a, b] of network.links ?? []) {
    const first = stations.get(a)
    const second = stations.get(b)
    for (const line of first.lines) if (!second.lines.has(line)) second.walk.add(line)
    for (const line of second.lines) if (!first.lines.has(line)) first.walk.add(line)
  }
  return routes
}

function transfers(stop, current) {
  const names = lines => [...lines].filter(line => line !== current)
    .map(line => label(line.short) || label(line.name)).join(' / ')
  const same = names(stop.lines)
  const walk = names(stop.walk)
  return [same && `换乘 ${same}`, walk && `步行换乘 ${walk}`].filter(Boolean).join(' · ')
}

function badgeInk(color) {
  const [r, g, b] = color.slice(1).match(/../g).map(hex => {
    const value = parseInt(hex, 16) / 255
    return value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4
  })
  return .2126 * r + .7152 * g + .0722 * b > .179 ? '#000' : '#fff'
}

function drawCard(canvas, line, stops, reverse, source, wide) {
  const width = canvas.width = wide ? 1600 : 1080
  const height = canvas.height = wide ? 900 : 1080
  const ctx = canvas.getContext('2d')
  const ink = '#142c40'
  const muted = '#526779'
  const pale = '#edf4f6'
  const color = line.color
  const side = width - 1080
  const top = wide ? 24 : 188
  const bottom = height - 100

  function text(value, x, y, size, space, align = 'left', fill = ink) {
    ctx.textAlign = align
    ctx.textBaseline = 'middle'
    ctx.fillStyle = fill
    ctx.font = `600 ${size}px system-ui, sans-serif`
    // Keep the full label. Reduce the type before fitting exceptionally long names.
    const natural = ctx.measureText(value).width
    if (natural > space) ctx.font = `600 ${Math.max(26, Math.floor(size * space / natural))}px system-ui, sans-serif`
    ctx.fillText(value, x, y, space)
  }
  function circle(x, y, radius, fill) {
    ctx.beginPath()
    ctx.arc(x, y, radius, 0, 2 * Math.PI)
    ctx.fillStyle = fill
    ctx.fill()
  }

  ctx.fillStyle = '#fff'
  ctx.fillRect(0, 0, width, height)
  ctx.fillStyle = pale
  if (wide) {
    ctx.fillRect(0, 0, side, bottom)
    ctx.strokeStyle = color
    ctx.lineWidth = 32
    ctx.lineJoin = 'round'
    ctx.beginPath()
    ctx.moveTo(175, 430)
    ctx.lineTo(175, 664)
    ctx.moveTo(64, 553)
    ctx.lineTo(175, 664)
    ctx.lineTo(286, 553)
    ctx.stroke()
  } else {
    ctx.fillRect(60, top - 2, width - 120, 4)
  }
  ctx.fillRect(60, bottom, width - 120, 4)

  const name = label(line.name)
  circle(110, 94, 50, color)
  text(label(line.short) || name, 110, 94, 52, 80, 'center', badgeInk(color))
  text(name, wide ? 60 : 190, wide ? 229 : 94, 56, wide ? 400 : 540)
  const direction = `${reverse ? '反向' : '正向'} · ${stops.length} 站`
  text(direction, wide ? 60 : 1020, wide ? 310 : 94, 38, 270, wide ? 'left' : 'right', muted)

  // Both formats reserve the same width for the ordered station list.
  const step = Math.min(180, (bottom - top) / stops.length)
  const span = step * (stops.length - 1)
  const first = (top + bottom - span) / 2
  const rail = side + 154
  ctx.fillStyle = color
  ctx.fillRect(rail - 10, first, 20, span)
  stops.forEach(({ name, transfer, sequence }, i) => {
    const y = first + i * step
    const end = i === 0 || i === stops.length - 1
    const radius = end ? 25 : transfer ? 21 : 16
    circle(rail, y, radius, ink)
    circle(rail, y, radius - 6, '#fff')
    if (end || transfer) circle(rail, y, radius - 12, color)
    text(sequence, side + 76, end ? y - 16 : y, 30, 74, 'center', muted)
    if (end) text(i === 0 ? '起点' : '终点', side + 76, y + 19, 26, 74, 'center')
    const x = rail + 54
    const right = width - 60
    ctx.font = '600 30px system-ui, sans-serif'
    const tag = transfer ? Math.min(342, Math.ceil(ctx.measureText(transfer).width) + 40) : 0
    text(name, x, y, end ? 50 : 43, right - x - tag - 24)
    if (transfer) {
      ctx.fillStyle = pale
      ctx.beginPath()
      ctx.roundRect(right - tag, y - 28, tag, 56, 16)
      ctx.fill()
      text(transfer, right - tag / 2, y, 30, tag - 40, 'center')
    }
  })
  text(`来源 · ${source}`, 60, height - 50, 28, width - 120, 'left', muted)
  canvas.setAttribute('aria-label', [name, direction, ...stops.map(s =>
    `${s.sequence} ${s.name} ${s.transfer}`), source].join('，'))
}

async function download(canvas) {
  const blob = await new Promise(resolve => canvas.toBlob(resolve, 'image/png'))
  if (!blob) throw Error('PNG encoding failed')
  const link = document.createElement('a')
  link.download = 'metro-section.png'
  link.href = URL.createObjectURL(blob)
  try {
    link.click()
  } finally {
    setTimeout(() => URL.revokeObjectURL(link.href), 30_000)
  }
}

/** Mount a local PNG preview for a validated Network. Ordinals refer to path occurrences. */
export function mountShareCard(root, network) {
  const routes = routesFor(network)
  const source = credit(network.attribution)
  root.innerHTML = `
    <fieldset>
      <legend>选择区段</legend>
      <label>线路与路径<select name="path"></select></label>
      <label>起点<select name="from"></select></label>
      <label>终点<select name="to"></select></label>
      <div role="group" aria-label="图片比例">
        <label><input type="radio" name="format" value="square" checked>方形</label>
        <label><input type="radio" name="format" value="landscape">横版</label>
      </div>
      <p role="status"></p>
      <button type="button" data-download>下载 PNG</button>
    </fieldset>
    <figure><canvas role="img"></canvas></figure>`
  const field = root.querySelector('fieldset')
  const [path, from, to] = field.querySelectorAll('select')
  const wide = field.querySelector('[value=landscape]')
  const save = field.querySelector('button')
  const status = field.querySelector('[role=status]')
  const canvas = root.querySelector('canvas')
  for (const { line, index, stops } of routes) {
    path.add(new Option(`${line.name} · 路径 ${index + 1}（${stops[0].name} 至 ${stops.at(-1).name}）`))
  }

  function selectRoute() {
    const { stops } = routes[path.selectedIndex]
    for (const select of [from, to]) {
      select.replaceChildren(...stops.map((stop, i) => new Option(`${ordinal(i)} · ${stop.name}`, String(i))))
    }
    to.selectedIndex = Math.min(stops.length, limit) - 1
  }

  function update() {
    const start = from.selectedIndex
    const finish = to.selectedIndex
    const count = Math.abs(finish - start) + 1
    let error = ''
    if (!routes.length) error = '没有可用的路径。'
    else if (count < 2) error = '请选择不同的起止序号。'
    else if (count > limit) error = `已选 ${count} 站，最多 ${limit} 站，请缩短区段。`
    save.disabled = canvas.hidden = Boolean(error)
    if (error) {
      status.textContent = error
      return
    }

    const { line, stops } = routes[path.selectedIndex]
    const step = start < finish ? 1 : -1
    const section = Array.from({ length: count }, (_, i) => {
      const index = start + step * i
      const stop = stops[index]
      return { sequence: ordinal(index), name: stop.name, transfer: transfers(stop, line) }
    })
    drawCard(canvas, line, section, step < 0, source, wide.checked)
    status.textContent = `已选 ${count} 站 · ${canvas.width} × ${canvas.height} 像素`
  }

  field.addEventListener('change', event => {
    if (event.target === path) selectRoute()
    update()
  })
  save.addEventListener('click', async () => {
    field.disabled = save.disabled = true
    status.textContent = '正在生成 PNG…'
    try {
      await download(canvas)
      status.textContent = 'PNG 已生成。'
    } catch {
      status.textContent = '生成失败，请重试。'
    } finally {
      field.disabled = save.disabled = false
    }
  })
  if (routes.length) selectRoute()
  else field.disabled = true
  update()
}
