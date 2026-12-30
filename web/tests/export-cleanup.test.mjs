import { test } from 'node:test'
import assert from 'node:assert/strict'
import { download } from '../src/export.ts'

const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><circle cx="2" cy="2" r="1"/></svg>'

function testDownload(name, run) {
  test(name, async () => {
    const restore = []
    function stub(target, key, value) {
      const original = Object.getOwnPropertyDescriptor(target, key)
      Object.defineProperty(target, key, { configurable: true, value })
      restore.push(() => {
        if (original) Object.defineProperty(target, key, original)
        else delete target[key]
      })
    }
    try {
      await run(options => installBrowser(stub, options))
    } finally {
      for (const undo of restore.reverse()) undo()
    }
  })
}

function installBrowser(stub, { width = 8, decode, noContext, emptyBlob } = {}) {
  const urls = new Map()
  const events = []
  const images = []
  const canvases = []
  const timers = []

  stub(URL, 'createObjectURL', blob => {
    const url = `blob:test-${urls.size}`
    urls.set(url, blob)
    events.push(['create', url])
    return url
  })
  stub(URL, 'revokeObjectURL', url => { events.push(['revoke', url]) })

  stub(globalThis, 'Image', class {
    naturalWidth = width
    naturalHeight = 4
    constructor() { images.push(this) }
    async decode() {
      events.push(['decode', this.src])
      await decode?.(this)
    }
  })
  stub(globalThis, 'document', {
    createElement(tag) {
      if (tag === 'a') return {
        click() { events.push(['click', this.href, this.download]) },
      }
      assert.equal(tag, 'canvas')
      const canvas = {
        getContext(type) {
          events.push(['context', type])
          if (noContext) return null
          return {
            drawImage(image, ...rect) { events.push(['draw', image.src, ...rect]) },
          }
        },
        toBlob(callback, type) {
          queueMicrotask(() => {
            events.push(['encode', type])
            this.blob = emptyBlob ? null : new Blob(['png'], { type })
            callback(this.blob)
          })
        },
      }
      canvases.push(canvas)
      return canvas
    },
  })
  stub(globalThis, 'window', {
    setTimeout(callback, delay) {
      events.push(['timer', delay])
      return timers.push(callback)
    },
  })
  return { urls, events, images, canvases, timers }
}

testDownload('SVG downloads the original drawing and keeps its URL until the timer fires', async browser => {
  const { urls, events, images, canvases, timers } = browser()

  await download(svg, 'Map', 'svg', 1)

  assert.equal(images.length, 0)
  assert.equal(canvases.length, 0)
  const [url] = urls.keys()
  assert.equal(urls.get(url).type, 'image/svg+xml;charset=utf-8')
  assert.equal(await urls.get(url).text(), svg)
  assert.deepEqual(events.splice(0), [
    ['create', url],
    ['click', url, 'Map.svg'],
    ['timer', 30_000],
  ])
  timers[0]()
  assert.deepEqual(events, [['revoke', url]])
})

testDownload('PNG releases the source after encoding and the download only after the timer', async browser => {
  const { urls, events, canvases, timers } = browser()

  await download(svg, 'Map', 'png', 2)

  const [source, file] = urls.keys()
  assert.equal(await urls.get(source).text(), svg)
  assert.equal(canvases.length, 1)
  assert.equal(canvases[0].width, 16)
  assert.equal(canvases[0].height, 8)
  assert.equal(urls.get(file), canvases[0].blob)
  assert.deepEqual(events.splice(0), [
    ['create', source],
    ['decode', source],
    ['context', '2d'],
    ['draw', source, 0, 0, 16, 8],
    ['encode', 'image/png'],
    ['revoke', source],
    ['create', file],
    ['click', file, 'Map.png'],
    ['timer', 30_000],
  ])
  timers[0]()
  assert.deepEqual(events, [['revoke', file]])
})

const decodeError = new Error('Cannot decode SVG')
for (const [reason, options, error] of [
  ['decoding fails', { decode: () => Promise.reject(decodeError) }, err => err === decodeError],
  ['the scaled width exceeds the limit', { width: 8193 }, RangeError],
  ['the 2D context is unavailable', { noContext: true }, { name: 'Error' }],
  ['the encoder returns null', { emptyBlob: true }, { name: 'Error' }],
]) {
  testDownload(`PNG rejects and releases only the source without clicking when ${reason}`, async browser => {
    const { urls, events, canvases, timers } = browser(options)

    await assert.rejects(download(svg, 'Map', 'png', 2), error)

    const [source] = urls.keys()
    const expected = [['create', source], ['decode', source]]
    const needsCanvas = options.noContext || options.emptyBlob
    assert.equal(canvases.length, needsCanvas ? 1 : 0)
    if (needsCanvas) expected.push(['context', '2d'])
    if (options.emptyBlob) expected.push(['draw', source, 0, 0, 16, 8], ['encode', 'image/png'])
    expected.push(['revoke', source])
    assert.deepEqual(events, expected)
    assert.equal(timers.length, 0)
  })
}

testDownload('overlapping PNG downloads keep their own URLs when timers fire in reverse order', async browser => {
  const gate = Promise.withResolvers()
  const { urls, events, images, timers } = browser({
    decode: image => image === images[0] ? gate.promise : undefined,
  })
  const revoked = () => events.filter(([action]) => action === 'revoke').map(([, url]) => url)

  const first = download(svg, 'First', 'png', 1)
  await download(svg, 'Second', 'png', 2)
  const [firstSource, secondSource, secondFile] = urls.keys()
  assert.equal(urls.size, 3)
  assert.deepEqual(revoked(), [secondSource])
  assert.equal(timers.length, 1)

  gate.resolve()
  await first
  assert.equal(urls.size, 4)
  const firstFile = [...urls.keys()].at(-1)
  assert.deepEqual(events.filter(([action]) => action === 'click'), [
    ['click', secondFile, 'Second.png'],
    ['click', firstFile, 'First.png'],
  ])
  assert.deepEqual(revoked(), [secondSource, firstSource])
  assert.equal(timers.length, 2)

  timers[1]()
  assert.deepEqual(revoked(), [secondSource, firstSource, firstFile])
  timers[0]()
  assert.deepEqual(revoked(), [secondSource, firstSource, firstFile, secondFile])
})
