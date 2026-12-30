// Run in the built page with tests/ui.py.
const find = selector => document.querySelector(selector)
const check = (ok, message) => { if (!ok) throw Error(message) }
const frame = () => new Promise(requestAnimationFrame)
const viewport = () => find('.viewport')
const search = () => find('input[role="combobox"]')
const active = () => document.getElementById(search().getAttribute('aria-activedescendant'))
const stops = () => document.querySelectorAll('.waypoint').length
const svg = () => find('.image svg').outerHTML
const transform = () => find('.scene').style.transform

async function press(key, modifiers = {}) {
  const event = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, key, ...modifiers })
  document.activeElement.dispatchEvent(event)
  await frame()
  return event.defaultPrevented
}

async function query(text) {
  check(document.activeElement === viewport(), 'Expected keyboard focus on the map')
  await press('/')
  check(document.activeElement === search(), 'The map shortcut must focus station search')
  check(search().getAttribute('aria-label')?.trim(), 'Station search needs an accessible name')
  document.execCommand('insertText', false, text)
  await frame()
  check(search().value === text && search().getAttribute('aria-expanded') === 'true', 'Search did not open')
}

function choose(select, value) {
  select.focus()
  select.value = value
  select.dispatchEvent(new Event('change', { bubbles: true }))
}

async function switchCity(city) {
  const old = viewport()
  choose(find('.city select'), city)
  await waitFor(city, () => viewport() !== old && find('.add:enabled'))
  check(!search().value && !active() && !find('.station') && !stops(), 'City switch kept a selection')
  check(search().getAttribute('aria-expanded') === 'false', 'City switch kept the results open')
  viewport().focus()
}

await waitFor('Vienna', () => viewport() && find('.add:enabled'))
viewport().focus()
const vienna = svg()
await query('卡尔广场')
check(active()?.textContent.includes('Karlsplatz'), 'Translated name did not find the original station')
await press('Enter')
check(find('.station h2')?.textContent === 'Karlsplatz', 'Enter did not open the station card')
check([...document.querySelectorAll('.station li')].map(li => li.textContent).sort().join() === 'U1,U2,U4',
  'Wrong transfer lines')
check(svg() === vienna, 'Search changed the original diagram')
await query('s31')
check(active()?.textContent.includes('Karlsplatz'), 'An exact ID should win over partial matches')
await press('Escape')
check(document.activeElement === viewport() && find('.station'), 'Escape leaked through to the card')
await press('Escape')
check(!find('.station'), 'Map Escape should still close the card')

await switchCity('tiny')
const original = svg()
const initial = transform()
await press('ArrowRight')
check(transform() !== initial, 'Cannot pan with the keyboard')
await press('+')
check(transform().includes('scale(1.25)'), 'Cannot zoom with the keyboard')
await press('Home')
check(transform() === initial, 'Home did not reset the view')

await press('Enter', { ctrlKey: true })
check(find('.editing'), 'Cannot start a line from the keyboard')
await query('  NORTH gate ')
check(active()?.textContent.includes('North Gate'), 'Original station name not found')
check(!await press('Enter', { isComposing: true }) && !stops(), 'Composing text selected a station')
await press('Escape', { isComposing: true })
check(document.activeElement === search() && find('.editing'), 'IME Escape closed search or the draft')
await press('Enter')
check(stops() === 1, 'Expected the first waypoint')
await query('not a station')
check(!active(), 'No matches should clear the active option')
await press('Enter')
check(stops() === 1, 'Empty results added a stop')
await press('Escape')
check(document.activeElement === viewport() && stops() === 1, 'Escape cancelled the draft or lost focus')

await query('m')
const first = active()
check(first && first.getAttribute('role') === 'option' && first.textContent.includes('Market'), 'Missing Market')
check(['Line 1', 'Ring', 'Line 3'].every(line => first.textContent.includes(line)), 'Missing line names')
await press('ArrowDown')
check(active() && active() !== first, 'Down did not move the active option')
check(transform() === initial && document.activeElement === search(), 'Down moved the map or lost focus')
await press('ArrowUp')
check(active() === first && transform() === initial, 'Browsing results moved the map or lost the option')
check(!await press('z', { ctrlKey: true }) && stops() === 1, 'Search intercepted native text undo')
await press('Enter')
await waitFor('two-stop preview', () => stops() === 2 && find('.editing .primary:enabled'))
await press('z', { ctrlKey: true })
check(stops() === 1 && find('.editing .primary:disabled'), 'Undo did not remove just the second stop')
await query('b')
await press('Enter')
await waitFor('restored preview', () => stops() === 2 && find('.editing .primary:enabled'))
await press('Enter', { ctrlKey: true })
await waitFor('confirmed line', () => find('.add:enabled') && find('.image [data-line="N1"]'))
await query('Market')
await press('Enter')
check(find('.station h2')?.textContent === 'Market' && find('.station ul').textContent.includes('N1'),
  'Confirmed line did not serve the selected station')
await press('z', { ctrlKey: true })
check(svg() === original, 'Undo did not restore the original SVG byte for byte')
await query('Market')
await press('Enter')
await query('Mill')
await switchCity('vienna')
await query('Market')
check(!active(), 'Search still contains stations from Tiny')
await press('Escape')

const hints = new Set()
const empty = new Set()
for (const [locale, label] of [
  ['zh', '搜索车站'], ['ja', '駅を検索'], ['de', 'Station suchen'],
  ['fr', 'Rechercher une station'], ['es', 'Buscar estación'], ['en', 'Search stations'],
]) {
  choose(find('#options .actions select'), locale)
  await waitFor(locale, () => document.documentElement.lang === locale)
  viewport().focus()
  await query('no such station')
  check(search().getAttribute('aria-label') === label, 'Missing search label for ' + locale)
  hints.add(document.getElementById(search().getAttribute('aria-describedby')).textContent)
  empty.add(find('.station-search [role="status"]').textContent)
  await press('Escape')
}
check(hints.size === 6 && empty.size === 6 && !empty.has(''), 'Missing translated search instructions')

// Give three distinct stops on different lines the same displayed name.
function changeNextMap(change) {
  const post = Worker.prototype.postMessage
  Worker.prototype.postMessage = function (request) {
    Worker.prototype.postMessage = post
    this.addEventListener('message', ({ data }) => change(data.result.map), { capture: true, once: true })
    post.call(this, request)
  }
}
changeNextMap(map => {
  for (const id of ['s199', 's11', 's46']) {
    map.labels.find(label => label.station === id).text = ['Canal St']
  }
})
await switchCity('london')
await press('/')
await press('ArrowUp')
const list = find('[role="listbox"]').getBoundingClientRect()
const last = active().getBoundingClientRect()
check(list.left >= 0 && list.right <= innerWidth && list.bottom <= viewport().getBoundingClientRect().bottom,
  'Results extend outside the map')
check(active() === find('[role="option"]:last-child') && last.bottom <= list.bottom && last.bottom > list.top,
  `Last option at ${last.top}–${last.bottom} outside list at ${list.top}–${list.bottom}`)
await press('Escape')
await query('Canal St')
const options = [...document.querySelectorAll('[role="option"]')]
check(options.length === 3 && options.every(option => option.textContent.includes('Canal St')),
  'Same-name stations were merged')
for (const line of ['Victoria', 'Northern', 'Central']) {
  check(options.some(option => option.textContent.includes(line)), 'Missing line for Canal St: ' + line)
}
await press('ArrowDown')
const selected = active()
await press('Enter')
for (const line of find('.station').querySelectorAll('li')) {
  check(selected.textContent.includes(line.textContent), 'Selected a different Canal St')
}

// Model a split interchange in Tiny's worker reply. Ring serves both markers.
changeNextMap(map => {
  const primary = map.stations.findIndex(s => s.id === 'b')
  const market = map.stations[primary]
  map.station_groups = [[primary, map.stations.length]]
  map.stations.push({ ...market, lines: [1, 2] })
  market.lines = [0, 1]
})
await switchCity('tiny')
const split = svg()
await query('Market')
check(document.querySelectorAll('[role="option"]').length === 1, 'Split markers listed as separate stations')
const services = selector => [...document.querySelectorAll(selector)].map(el => el.textContent).sort().join()
check(services('[role="option"] > span > span') === 'Line 1,Line 3,Ring', 'Search lost or duplicated a service')
await press('Enter')
check(services('.station li') === 'Line 1,Line 3,Ring', 'Station card disagrees with search')
check(find('.credits .wide').textContent === '3 lines · 8 stations', 'Station count includes extra markers')
await press('Enter', { ctrlKey: true })
check(!find('.editing') && find('[role="alert"]')?.textContent.includes('several markers'),
  'Keyboard bypassed the split station edit restriction')
check(svg() === split, 'Inspecting a split station changed the diagram')
return 'Keyboard search, transfers, draft stops, undo, confirmation, city changes, six locales, namesakes and split markers passed.'
