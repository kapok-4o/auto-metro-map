// Load the production worker under a subdirectory, without a browser or a server.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'

test('the bundled networks match the four public examples byte for byte', () => {
  const assets = new URL('../dist/assets/', import.meta.url)
  const networks = readdirSync(assets).filter(file => file.endsWith('.json'))
  const cities = ['chengdu', 'london', 'tiny', 'vienna']
  assert.equal(networks.length, cities.length)
  for (const city of cities) {
    const file = networks.find(file => file.startsWith(city + '-'))
    assert.ok(file, `missing bundled example: ${city}`)
    const original = readFileSync(new URL(`../../examples/${city}.json`, import.meta.url))
    assert.ok(readFileSync(new URL(file, assets)).equals(original), city)
  }
})

test('the published worker loads sibling assets and previews a line without changing the source', async t => {
  const dist = new URL('../dist/', import.meta.url)
  const assets = new URL('assets/', dist)
  const files = readdirSync(assets)
  const asset = name => new URL(files.find(f => f.startsWith(name + '-')), assets)
  const wasm = readFileSync(asset('metro'))
  assert.ok(!wasm.includes('registry/src/'), 'local dependency path in the published module')
  const html = readFileSync(new URL('index.html', dist), 'utf8')
  assert.match(html, /src="\.\/assets\//)
  const thumbnail = /<img id="startup-map" src="([^"]+)"/.exec(html)
  assert.ok(thumbnail)
  assert.deepEqual(readFileSync(new URL(thumbnail[1], dist)), readFileSync(new URL('../../docs/vienna.svg', import.meta.url)))
  const replies = []
  const original = globalThis.fetch
  t.after(() => {
    globalThis.fetch = original
    delete globalThis.self
  })
  globalThis.fetch = async path => {
    const url = new URL(path)
    assert.equal(new URL('.', url).href, assets.href)
    return new Response(readFileSync(url))
  }
  globalThis.self = { postMessage: message => replies.push(message) }
  await import(asset('worker'))
  const source = { city: 'tiny', input: asset('tiny').href, key: 1 }
  const options = { language: '', text_size: 0.3, dark: false, spread: 0.6 }
  async function dispatch(id, extra = {}) {
    await self.onmessage({ data: { source, lines: [], options, id, ...extra } })
    const reply = replies.shift()
    assert.equal(reply.id, id)
    return reply
  }

  const { result } = await dispatch(1)
  assert.ok(result.svg.startsWith('<svg') && result.geoSvg.startsWith('<svg'))
  const { network, map, language, languages, spread } = result
  const base = { network, map, language, languages, spread }
  const draft = { id: 'N1', short: 'N1', name: 'Line N1', color: '#db3e69',
    stops: [{ id: 'a1', name: 'A', at: [-10, -8] }, { id: 'a2', name: 'B', at: [-10, -4] }] }
  const preview = (await dispatch(2, { base, draft })).result
  assert.equal(preview.map.stations.length, map.stations.length + 2)
  assert.deepEqual((await dispatch(3, { lines: [draft] })).result.map, preview.map)
  assert.deepEqual((await dispatch(4)).result.map, map)
  assert.equal((await dispatch(5, { base, draft: { ...draft, stops: [] } })).problem.code, 'route')
  const dark = (await dispatch(6, { base, options: { ...options, dark: true } })).result.svg
  assert.match(result.svg, /^<svg [^>]*><rect [^>]*fill="#f6f4ee"/)
  assert.match(dark, /^<svg [^>]*><rect [^>]*fill="#14181f"/)

  const delayed = dispatchSource(7)
  await self.onmessage({ data: { source, options, lines: [], id: 8 } })
  await delayed
  assert.deepEqual(replies.map(reply => reply.id), [8])

  function dispatchSource(id) {
    return self.onmessage({ data: { source: { ...source, key: 2 }, options, lines: [], id } })
  }
})
