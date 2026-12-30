// Run in the built page with tests/ui.py. Keep the example drawings independent
// of which labels and badges the current layout engine can fit.
const find = selector => document.querySelector(selector)
const check = (ok, message) => { if (!ok) throw Error(message) }
const report = () => find('details#omissions')
const paper = () => find('#options label select')
const city = () => find('.city select')

function choose(select, value) {
  select.value = value
  select.dispatchEvent(new Event('change', { bubbles: true }))
}

// Supply just the next reply, through the same handler as a real render.
async function reply(select, value, data) {
  const post = Worker.prototype.postMessage
  let sent = false
  Worker.prototype.postMessage = function ({ id }) {
    Worker.prototype.postMessage = post
    sent = true
    this.dispatchEvent(new MessageEvent('message', { data: { id, ...structuredClone(data) } }))
  }
  try {
    choose(select, value)
    await waitFor(value + ' reply', () => sent && find('.add:enabled'))
  } finally {
    Worker.prototype.postMessage = post
  }
}

const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 60"><text x="4" y="20">Río</text></svg>'
const stations = [
  { id: 'st-12', name: 'River', names: { es: 'Río' } },
  { id: 'st-44', name: 'Port', names: { es: 'Puerto' } },
  { id: 'st-97', name: 'Gate' },
]
const map = {
  stations: [...stations, stations[1]].map(({ id }, i) => ({ id, lines: [0], at: [i, 0] })),
  station_groups: [[1, 3]], tracks: [],
  lines: [{ id: 'route-81', short: 'R7', name: 'Express', color: '#123456' }],
  labels: [{ station: 'st-12', text: ['Río'] }],
  label_coverage: { labelled: 1, stations: 3 },
  paper_omissions: { termini: [['st-44', 'route-81']], walks: [['st-12', 'st-97']] },
}
const result = { network: { stations }, map, svg, geoSvg: svg, language: 'es', languages: ['es'], spread: 0.6 }

await waitFor('initial map', () => !find('#startup-map') && find('.add:enabled'))
await reply(city(), 'tiny', { result })
check(report(), 'Missing report for unlabelled stations, terminal badges and walks')
const summary = report().querySelector('summary')
check(summary?.offsetWidth, 'Omissions cannot be opened from the map')
click(summary)
await waitFor('expanded report', () => report().open)
const [names, termini, walks] = report().querySelectorAll('ul')
check(names.children.length === 2 && names.textContent.includes('Puerto') &&
  names.textContent.includes('st-44') && names.textContent.includes('st-97') &&
  !names.textContent.includes('st-12'), 'Wrong missing stations or duplicate split marker')
check(['st-44', 'route-81', 'R7'].every(id => termini.textContent.includes(id)), 'Wrong station or line for badge')
check(['Río', 'st-12', 'st-97'].every(id => walks.textContent.includes(id)), 'Wrong walking transfer endpoints')
check(!report().textContent.includes('Gate'), 'Missing translation should fall back to the ID')
check(report().closest('[aria-live="polite"]'), 'Missing live announcement')

const settings = find('[aria-controls="options"]')
settings.click()
await waitFor('settings', () => !find('#options').hidden)
check(find('#options').getBoundingClientRect().top >= 0, 'Expanded list pushed settings off screen')
const translations = Array.from({ length: 4 }, () => new Set())
for (const locale of ['zh', 'ja', 'de', 'fr', 'es', 'en']) {
  choose(find('#options .actions select'), locale)
  await waitFor(locale, () => document.documentElement.lang === locale)
  check(/1\s*\/\s*3/.test(summary.textContent), 'Wrong station coverage in ' + locale)
  translations[0].add(summary.textContent)
  for (const [i, list] of [names, termini, walks].entries()) {
    const heading = document.getElementById(list.getAttribute('aria-labelledby'))
    check(heading?.innerText.trim(), 'Unnamed list in ' + locale)
    translations[i + 1].add(heading.innerText)
  }
}
check(translations.every(texts => texts.size === 6), 'Missing interface translation')
settings.click()
await waitFor('map', () => find('#options').hidden)
click(summary)
await waitFor('collapsed report', () => !report().open)
check(!names.checkVisibility(), 'Collapsed list is still visible')
click(summary)
await waitFor('reopened report', () => report().open)

const previous = report().innerText
await reply(paper(), 'square', { problem: { code: 'no_layout', field: '' } })
check(find('[role="alert"]') && paper().value === 'city', 'Expected a rejected paper change')
check(report()?.innerText === previous, 'Failed paper change lost the previous omissions')

// Compare the actual download with the worker payload, including UTF-8 bytes.
find('[aria-controls="save"]').click()
await waitFor('export menu', () => !find('#save').hidden)
const download = HTMLAnchorElement.prototype.click
let bytes
try {
  HTMLAnchorElement.prototype.click = function () { bytes = fetch(this.href).then(r => r.bytes()) }
  find('#save .actions button').click()
  await waitFor('export', () => bytes && find('#save').hidden)
  const actual = await bytes
  const expected = new TextEncoder().encode(svg)
  check(actual.length === expected.length && expected.every((v, i) => actual[i] === v), 'SVG bytes changed')
} finally {
  HTMLAnchorElement.prototype.click = download
}

const complete = { ...map, labels: stations.map(s => ({ station: s.id, text: [s.name] })) }
delete complete.label_coverage
delete complete.paper_omissions
await reply(city(), 'vienna', { result: { ...result, map: complete } })
check(!report(), 'New city retained stale omissions')
await reply(paper(), 'poster', { result: { ...result, map: {
  ...complete, paper_omissions: { termini: [['st-97', 'unknown-line']], walks: [] },
} } })
check(report()?.querySelectorAll('ul').length === 1 && report().textContent.includes('unknown-line'),
  'Expected just one badge list, using the unknown line ID')
await reply(paper(), 'phone', { result: { ...result, map: {
  ...complete, label_coverage: { labelled: 3, stations: 3 }, paper_omissions: { termini: [], walks: [] },
} } })
check(!report(), 'Empty arrays and complete coverage should not produce a report')
await reply(paper(), 'landscape', { result: { ...result, language: '', map: { ...complete, labels: [] } } })
check(report()?.querySelectorAll('li').length === 3 && report().textContent.includes('Port') &&
  /0\s*\/\s*3/.test(report().querySelector('summary').textContent), 'Wrong names or coverage without optional fields')
await reply(paper(), 'city', { result: { ...result, map: {
  ...complete, paper_omissions: { termini: [], walks: [['st-12', 'st-44']] },
} } })
check(report()?.querySelectorAll('li').length === 1 &&
  ['st-12', 'st-44'].every(id => report().querySelector('li').textContent.includes(id)), 'Missing standalone walking transfer')
return 'Omission IDs, coverage, six locales, folding, failed paper change, SVG bytes and clearing passed.'
