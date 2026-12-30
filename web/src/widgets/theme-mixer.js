const isColor = value => typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value)

// WCAG relative luminance in linear sRGB.
function luminance(color) {
  if (!isColor(color)) throw new TypeError('请使用 #RRGGBB 格式的颜色。')
  const [r, g, b] = color.slice(1).match(/../g).map(pair => {
    const c = parseInt(pair, 16) / 255
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

export function contrastRatio(text, paper) {
  const a = luminance(text)
  const b = luminance(paper)
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)
}

// A file is a complete palette. Rebuild it in network order before touching history.
function readTheme(value, ids) {
  const record = item => item && typeof item === 'object' && !Array.isArray(item)
  if (!record(value) || Object.keys(value).length !== 3 || !record(value.lines)) {
    throw new Error('主题须包含 paper、text 和 lines。')
  }
  const keys = Object.keys(value.lines)
  if (keys.some(id => !ids.has(id))) throw new Error('主题包含未知线号。')
  if (keys.length !== ids.size) throw new Error('主题缺少线路颜色。')
  function color(code) {
    if (!isColor(code)) throw new Error('主题色值须为 #RRGGBB。')
    return code.toLowerCase()
  }
  return {
    paper: color(value.paper), text: color(value.text),
    lines: Object.fromEntries([...ids].map(id => [id, color(value.lines[id])])),
  }
}

/** Line IDs are stable even when display names or short labels coincide. */
export function mountThemeMixer(root, { lines, paper = '#ffffff', text = '#172d3e' }, preview) {
  const ids = new Set(lines.map(line => line.id))
  if (ids.size !== lines.length) throw new Error('线号不能重复。')
  const initial = readTheme({
    paper, text, lines: Object.fromEntries(lines.map(line => [line.id, line.color])),
  }, ids)
  let theme = initial
  const history = []
  let editing

  root.innerHTML = `
    <header>
      <h2>调色板</h2>
      <button type="button" data-undo>撤销</button>
      <button type="button" data-reset>恢复初值</button>
    </header>
    <fieldset class="line-colors"><legend>线路</legend></fieldset>
    <fieldset class="map-colors"><legend>地图</legend></fieldset>
    <div class="contrast">
      <span aria-hidden="true">Aa</span>
      <div>文字对比度<small></small></div>
      <output aria-label="文字与纸色对比度"></output>
    </div>
    <footer>
      <label>导入 JSON<input type="file" accept=".json,application/json"></label>
      <a download="metro-theme.json">导出 JSON</a>
    </footer>
    <p role="status"></p>`
  const undo = root.querySelector('[data-undo]')
  const reset = root.querySelector('[data-reset]')
  const sample = root.querySelector('.contrast span')
  const ratio = root.querySelector('output')
  const hint = root.querySelector('small')
  const file = root.querySelector('input[type=file]')
  const download = root.querySelector('a')
  const status = root.querySelector('[role=status]')
  const controls = []

  function report(message, error = false) {
    status.toggleAttribute('data-error', error)
    status.textContent = message
  }

  function same(a, b) {
    return a.paper === b.paper && a.text === b.text &&
      lines.every(({ id }) => a.lines[id] === b.lines[id])
  }

  function refresh() {
    for (const { key, line, picker, hex } of controls) {
      const color = line ? theme.lines[key] : theme[key]
      picker.value = color
      if (editing !== hex) hex.value = color
    }
    const contrast = contrastRatio(theme.text, theme.paper)
    ratio.value = contrast.toFixed(2) + ':1'
    sample.style.backgroundColor = theme.paper
    sample.style.color = theme.text
    hint.textContent = contrast >= 4.5 ? '达到正文 AA 标准' : '低于正文 AA 标准 4.5:1'
    undo.disabled = !history.length
    reset.disabled = same(theme, initial)
    download.href = 'data:application/json;charset=utf-8,' + encodeURIComponent(JSON.stringify(theme, null, 2))
    preview({ ...theme, lines: { ...theme.lines } })
  }

  function apply(next, source) {
    report('')
    if (same(theme, next)) return
    // A continuous drag can emit many input events before its final change.
    if (!source || source !== editing) history.push(theme)
    editing = source
    theme = next
    if (same(theme, history.at(-1))) {
      history.pop()
      editing = undefined
    }
    refresh()
  }

  function undoEdit() {
    editing = undefined
    theme = history.pop()
    report('')
    refresh()
  }

  function addColor(key, name, line = false) {
    const row = document.createElement('div')
    row.className = 'color-row'
    row.innerHTML = `
      <label><input type="color"><span></span></label>
      <input type="text" spellcheck="false" autocomplete="off">`
    const [picker, hex] = row.querySelectorAll('input')
    const caption = row.querySelector('span')
    if (line) {
      const id = document.createElement('b')
      id.textContent = key
      caption.append(id, ' ')
    }
    caption.append(name)
    picker.name = line ? 'line:' + key : key
    hex.setAttribute('aria-label', caption.textContent + ' 十六进制色值')
    hex.addEventListener('focus', () => hex.select())
    for (const input of [picker, hex]) {
      function update(event) {
        if (isColor(input.value)) {
          const color = input.value.toLowerCase()
          apply(line
            ? { ...theme, lines: { ...theme.lines, [key]: color } }
            : { ...theme, [key]: color }, input)
        } else if (event.type === 'change') {
          // An invalid entry may have had a valid six-digit prefix.
          if (editing === input) undoEdit()
          report('色值须为 #RRGGBB，已保留原色。', true)
        }
        if (event.type === 'change') {
          editing = undefined
          hex.value = picker.value
        }
      }
      input.addEventListener('input', update)
      input.addEventListener('change', update)
    }
    controls.push({ key, line, picker, hex })
    root.querySelector(line ? '.line-colors' : '.map-colors').append(row)
  }

  for (const { id, name } of lines) addColor(id, name, true)
  addColor('paper', '纸色')
  addColor('text', '字色')
  undo.addEventListener('click', undoEdit)
  reset.addEventListener('click', () => apply(initial))
  file.addEventListener('change', async () => {
    const selected = file.files[0]
    if (!selected) return
    file.value = ''
    file.disabled = true
    report('')
    let next
    try {
      next = readTheme(JSON.parse(await selected.text()), ids)
    } catch (error) {
      report(error instanceof SyntaxError ? '无法解析 JSON 文件。' : error.message, true)
      return
    } finally {
      file.disabled = false
    }
    apply(next)
    report('已导入主题。')
  })
  refresh()
}
