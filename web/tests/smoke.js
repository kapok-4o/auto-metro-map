// Run in the published page with tests/ui.py.
const find = selector => document.querySelector(selector)
await waitFor('live Vienna map', () => !find('#startup-map') && find('.image svg #labels text'))
const city = find('.city select')
if (city.value !== 'vienna') throw Error(`Unexpected initial city: ${city.value}`)
city.value = 'tiny'
city.dispatchEvent(new Event('change', { bubbles: true }))

const diagram = await waitFor('Tiny diagram with Market', () => {
  const svg = find('.image svg')
  if (city.value === 'tiny' && find('.scene canvas')?.hidden &&
      svg?.querySelector('#labels [data-station="b"]')?.textContent === 'Market') return svg
})
click(diagram.querySelector('#stations [data-station="b"]'))
const card = await waitFor('station card', () => find('.station'))
const name = card.querySelector('h2').textContent
const lines = [...card.querySelectorAll('li')].map(item => item.textContent).sort().join(', ')
if (name !== 'Market' || lines !== 'Line 1, Line 3, Ring') {
  throw Error(`Unexpected station: ${name} (${lines})`)
}
click(card.querySelector('button'))
await waitFor('station card to close', () => !find('.station'))

const geography = find('.modes button')
click(geography.offsetWidth ? geography : find('.mobile.switch'))
await waitFor('geographic map after transition', () => {
  const svg = find('.image svg')
  return geography.getAttribute('aria-pressed') === 'true' && find('.scene canvas').hidden &&
    svg?.querySelector('#stations [data-station="b"]') && getComputedStyle(svg).visibility === 'visible' &&
    svg.getAttribute('viewBox') !== diagram.getAttribute('viewBox')
})
return `Tiny: ${name} (${lines}), station card closed, geographic map visible.`
