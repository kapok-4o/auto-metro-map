// Run in the built page with tests/ui.py.
const find = selector => document.querySelector(selector)
const stops = () => document.querySelectorAll('.waypoint').length
const check = (ok, message) => { if (!ok) throw Error(message) }
const button = label => find(`.bar button[aria-label="${label}"]`)
const frame = () => new Promise(requestAnimationFrame)
const idle = () => waitFor('editable map', () => find('.add:enabled'))
const ready = () => waitFor('preview', () => find('.editing .primary:enabled'))
const language = () => find('#options .actions select')
const paper = () => find('#options label select')
const line = id => find(`.image [data-line="${id}"]`)

function choose(select, value) {
  select.value = value
  select.dispatchEvent(new Event('change', { bubbles: true }))
}

async function start() {
  find('.add').click()
  await waitFor('draft', () => find('.editing'))
}

async function place(id) {
  const count = stops()
  click(find(`.image #stations [data-station="${id}"]`))
  await waitFor('new waypoint ' + id, () => stops() === count + 1)
}

function shortcut(key, extra = {}, target = document.body) {
  const event = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ctrlKey: true, key, ...extra })
  target.dispatchEvent(event)
  return event.defaultPrevented
}

function interceptNext(handle) {
  const post = Worker.prototype.postMessage
  Worker.prototype.postMessage = function (request) {
    Worker.prototype.postMessage = post
    handle(this, request, data => post.call(this, data))
  }
}

// Compare the bytes passed to the download link, before the viewport decorates the SVG.
async function svg() {
  await frame()
  await idle()
  find('[aria-controls="save"]').click()
  await waitFor('export menu', () => !find('#save').hidden)
  const original = HTMLAnchorElement.prototype.click
  let bytes
  HTMLAnchorElement.prototype.click = function () {
    bytes = fetch(this.href).then(response => response.bytes())
  }
  try {
    find('#save .actions button').click()
    await waitFor('SVG export', () => bytes && find('#save').hidden)
    return await bytes
  } finally {
    HTMLAnchorElement.prototype.click = original
  }
}

async function same(expected, message) {
  const actual = await svg()
  check(actual.length === expected.length && actual.every((b, i) => b === expected[i]), message)
}

await waitFor('initial map', () => !find('#startup-map') && find('.add:enabled'))
choose(find('.city select'), 'tiny')
await waitFor('Tiny', () => find('.add:enabled') && find('.image #labels [data-station="b"]')?.textContent === 'Market')
choose(language(), 'en')
const original = await svg()
await start()
await place('a')
button('Undo').click()
await waitFor('last waypoint undone', () => !stops())
const redo = button('Redo')
check(redo && !redo.disabled, 'Undoing the first stop must enable Redo')
redo.click()
await waitFor('first stop restored', () => stops() === 1)
await place('b')
await ready()
check(shortcut('z'), 'Ctrl+Z must undo a draft stop')
await waitFor('one stop left', () => stops() === 1)
check(shortcut('Z', { ctrlKey: false, metaKey: true, shiftKey: true }), 'Cmd+Shift+Z must redo a draft stop')
await ready()
find('.editing .primary').click()
const first = await svg()
check(line('N1'), 'Missing confirmed line')

for (let i = 0; i < 3; i++) {
  button('Undo').click()
  await same(original, 'Undo changed the original SVG')
  check(shortcut('y'), 'Ctrl+Y must redo a confirmed line')
  await same(first, 'Redo changed the confirmed SVG')
}
await start()
await place('c')
await place('d')
await ready()
find('.editing .primary').click()
const second = await svg()
check(line('N2'), 'Missing second line')
check(shortcut('z', { ctrlKey: false, metaKey: true }), 'Cmd+Z must undo a confirmed line')
await same(first, 'Undo removed the wrong line')

const editable = document.createElement('div')
editable.contentEditable = 'true'
const textarea = document.createElement('textarea')
document.body.append(editable, textarea)
for (const target of [find('input[type=range]'), find('.city select'), textarea, editable]) {
  check(!shortcut('z', {}, target) && !shortcut('y', {}, target), 'Intercepted native editing')
}
editable.remove()
textarea.remove()
await same(first, 'Editing a field changed the drawing')

for (const [locale, back, forward] of [
  ['zh', '撤销', '重做'], ['ja', '元に戻す', 'やり直す'], ['de', 'Rückgängig', 'Wiederholen'],
  ['fr', 'Annuler', 'Rétablir'], ['es', 'Deshacer', 'Rehacer'], ['en', 'Undo', 'Redo'],
]) {
  choose(language(), locale)
  await waitFor(locale, () => document.documentElement.lang === locale)
  for (const label of [back, forward]) {
    check(button(label)?.offsetWidth && !button(label).disabled, 'Missing confirmed action ' + label)
  }
  await start()
  for (const label of [back, forward]) {
    check(button(label)?.offsetWidth && button(label).disabled, 'Wrong empty draft action ' + label)
  }
  find('.viewport').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
  await idle()
}

// Hold a real worker result until its draft has already changed.
await start()
await place('e')
let late
interceptNext((worker, request, send) => {
  const receive = worker.onmessage
  worker.onmessage = event => { late = () => receive.call(worker, event) }
  send(request)
})
await place('f')
await waitFor('held preview', () => late)
check(shortcut('z'), 'Cannot undo while preview is pending')
await waitFor('pending stop removed', () => stops() === 1)
late()
await frame()
check(!line('N2') && find('.editing .primary').disabled, 'Late preview replaced the map')
const area = find('.viewport').getBoundingClientRect()
sendClick(JSON.stringify({ x: area.left + area.width * 0.15, y: area.top + area.height * 0.4 }))
await ready()
check(find('.image #stations [data-station="N2-1"]'), 'Expected a new station on blank paper')
const blank = find('.waypoint:last-child').style.cssText
check(button('Redo').disabled, 'New waypoint kept the abandoned draft branch')
button('Undo').click()
await waitFor('blank stop removed', () => stops() === 1)
button('Redo').click()
await ready()
check(find('.waypoint:last-child').style.cssText === blank, 'Redo moved the free waypoint')
button('Undo').click()
await waitFor('draft redo', () => !button('Redo').disabled)
find('.editing > button:not(.primary)').click()
await same(first, 'Cancel changed the confirmed diagram')
button('Redo').click()
await same(second, 'Cancel lost the confirmed redo')
button('Undo').click()
await same(first, 'Wrong history after cancel')

choose(paper(), 'square')
const square = await svg()
check(paper().value === 'square' && line('N1') && !find('.error'), 'Paper change failed')
check(square.length !== first.length || square.some((b, i) => b !== first[i]), 'Paper had no effect')
button('Undo').click()
const emptySquare = await svg()
check(!line('N1') && paper().value === 'square', 'Undo restored old paper')
button('Redo').click()
await same(square, 'Redo restored old paper')

// Break only the outgoing copy. A retry must still have the original placement.
function failReplay() {
  interceptNext((worker, request, send) => {
    const broken = structuredClone(request)
    broken.lines.at(-1).placement.level = -1
    send(broken)
  })
}
failReplay()
button('Redo').click()
await waitFor('failed replay', () => find('.error')?.textContent.includes('N2'))
check(!button('Undo').disabled && !button('Redo').disabled, 'Failed redo moved the history cursor')
await same(square, 'Failed redo changed the map')
button('Redo').click()
const bothSquare = await svg()
check(line('N2') && paper().value === 'square' && !find('.error'), 'Redo retry failed')
failReplay()
choose(paper(), 'landscape')
await waitFor('rejected paper', () => find('.error') && paper().value === 'square')
await same(bothSquare, 'Failed paper change replaced the diagram')
for (let i = 0; i < 2; i++) {
  for (const expected of [square, emptySquare]) {
    button('Undo').click()
    await same(expected, 'Undo changed the square SVG')
  }
  for (const expected of [square, bothSquare]) {
    check(shortcut('z', { shiftKey: true }), 'Ctrl+Shift+Z must redo')
    await same(expected, 'Redo changed the square SVG')
  }
}

button('Undo').click()
await same(square, 'Missing first line')
const dataTransfer = new DataTransfer()
dataTransfer.items.add(new File(['{'], 'invalid.json'))
find('.app').dispatchEvent(new DragEvent('drop', { bubbles: true, dataTransfer }))
await waitFor('invalid file', () => find('.error'))
await same(square, 'Invalid file changed the diagram')
check(!button('Redo').disabled, 'Invalid file erased redo')
button('Undo').click()
await same(emptySquare, 'Invalid file erased undo')
await start()
await place('e')
await place('f')
await ready()
find('.editing .primary').click()
await idle()
check(button('Redo').disabled, 'New line kept the abandoned branch')
button('Undo').click()
await same(emptySquare, 'Undo of new branch failed')
choose(find('.city select'), 'vienna')
await waitFor('Vienna loaded', () => find('.add:enabled') && !find('.image #labels [data-station="b"]'))
check(button('Redo').disabled && button('Undo').disabled, 'City switch kept the previous history')
return 'Draft and confirmed undo/redo, SVG bytes, paper replay, late replies, branches, city changes and six locales passed.'
