"""Exercise the standalone share card and decode its download in Chromium."""

import functools
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import tempfile
import threading
from types import SimpleNamespace
import unittest

from ui import Handler, chromium, run


WEB = Path(__file__).resolve().parents[1]


def browser():
    if os.environ.get("CHROMIUM"):
        return os.environ["CHROMIUM"]
    cache = os.environ.get("PLAYWRIGHT_BROWSERS_PATH")
    if cache:
        for name in ("chrome-headless-shell", "headless_shell", "chrome", "Chromium"):
            for exe in sorted(Path(cache).glob(f"chromium*/**/{name}"), reverse=True):
                if exe.is_file() and os.access(exe, os.X_OK):
                    return str(exe)
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if exe := shutil.which(name):
            return exe
    raise RuntimeError("No installed Chromium found")


SCRIPT = r"""
function equal(label, actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(label + ': got ' + JSON.stringify(actual) + ', expected ' + JSON.stringify(expected))
  }
}
const one = selector => document.querySelector(selector)
const path = one('select[name=path]')
const from = one('select[name=from]')
const to = one('select[name=to]')
const preview = one('canvas')
const save = one('button[data-download]')
const status = one('[role=status]')
if (!path || !from || !to || !preview || !save || !status) throw Error('Share card did not mount')
function choose(select, index) {
  select.selectedIndex = index
  select.dispatchEvent(new Event('change', { bubbles: true }))
}
equal('paths including the branch', path.length, 4)
equal('distinct occurrences', [from.options[1].text, from.options[4].text], ['02 · 云桥', '05 · 云桥'])

// Record the actual canvas operations, independent of the accessible description.
const labels = []
const draw = CanvasRenderingContext2D.prototype.fillText
CanvasRenderingContext2D.prototype.fillText = function (text, x, y, maxWidth) {
  const width = Math.min(this.measureText(text).width, maxWidth ?? Infinity)
  const left = x - width * ({ center: .5, right: 1 }[this.textAlign] ?? 0)
  if (left < 0 || left + width > this.canvas.width || y <= 0 || y >= this.canvas.height) {
    throw Error('Label outside the card: ' + text)
  }
  labels.push(text)
  return draw.apply(this, arguments)
}
const downloads = []
HTMLAnchorElement.prototype.click = function () {
  if (!this.href.startsWith('blob:' + location.origin + '/')) throw Error('Expected a local blob')
  downloads.push({ name: this.download, data: fetch(this.href).then(r => r.blob()) })
}
async function download(width, height, color) {
  const before = downloads.length
  click(save)
  await waitFor('PNG download', () => downloads.length > before && !save.disabled)
  equal('one download', downloads.length, before + 1)
  const { name, data } = downloads[before]
  equal('fixed filename', name, 'metro-section.png')
  const blob = await data
  equal('MIME type', blob.type, 'image/png')
  const bytes = new DataView(await blob.arrayBuffer())
  const chunks = []
  for (let i = 8; i < bytes.byteLength; i += bytes.getUint32(i) + 12) {
    chunks.push(String.fromCharCode(...[4, 5, 6, 7].map(j => bytes.getUint8(i + j))))
  }
  equal('no text or timestamps', chunks.filter(c => ['tEXt', 'iTXt', 'zTXt', 'tIME', 'eXIf'].includes(c)), [])
  const bitmap = await createImageBitmap(blob)
  equal('decoded dimensions', [bitmap.width, bitmap.height], [width, height])
  const ctx = new OffscreenCanvas(width, height).getContext('2d')
  ctx.drawImage(bitmap, 0, 0)
  bitmap.close()
  const pixel = (x, y) => [...ctx.getImageData(x, y, 1, 1).data]
  equal('opaque background', pixel(width - 2, height - 2), [255, 255, 255, 255])
  // Sample the solid part of the badge away from the antialiased line number.
  equal('line color in badge', pixel(74, 94), color)
  const actual = ctx.getImageData(0, 0, width, height).data
  const expected = preview.getContext('2d').getImageData(0, 0, width, height).data
  equal('PNG matches the preview pixel for pixel', actual.every((v, i) => v === expected[i]), true)
}

choose(from, 5)
labels.length = 0
choose(to, 1)
equal('reverse section enabled', save.disabled, false)
equal('square preview', [preview.width, preview.height], [1080, 1080])
const source = '来源 · 青湾轨道交通（虚构）'
const expo = '青湾国际会展中心与滨海文化艺术广场'
const reverse = [
  '1', '海湾线', '反向 · 5 站',
  '06', '起点', '轮渡码头',
  '05', '云桥', '换乘 2',
  '04', expo, '步行换乘 3',
  '03', '美术馆', '换乘 2',
  '02', '终点', '云桥', source,
]
equal('reverse order, transfers by ID and no other stations', labels, reverse)

const encode = HTMLCanvasElement.prototype.toBlob
HTMLCanvasElement.prototype.toBlob = function (callback) { setTimeout(() => callback(null), 0) }
click(save)
await waitFor('visible retry message', () => status.checkVisibility() && status.textContent.includes('重试'))
equal('no broken download', downloads.length, 0)
equal('retry enabled', save.disabled, false)
HTMLCanvasElement.prototype.toBlob = encode
await download(1080, 1080, [0, 121, 107, 255])
equal('retry cleared error', status.textContent.includes('重试'), false)
equal('export uses the preview', labels, reverse)

choose(from, 0)
choose(to, 8)
equal('too long', [save.disabled, preview.hidden, status.checkVisibility()], [true, true, true])
equal('explain the limit', status.textContent, '已选 9 站，最多 8 站，请缩短区段。')
choose(to, 7)
equal('limit inclusive', [save.disabled, preview.hidden, status.textContent.includes('缩短')], [false, false, false])
choose(to, 0)
equal('same index', [save.disabled, preview.hidden], [true, true])

choose(path, 1)
equal('branch resets endpoints', [from.length, to.length, from.selectedIndex, to.selectedIndex], [3, 3, 0, 2])
labels.length = 0
click(one('input[value=landscape]'))
await waitFor('landscape preview', () => preview.width === 1600)
equal('branch only', labels, [
  '1', '海湾线', '正向 · 3 站', '01', '起点', '美术馆', '换乘 2',
  '02', expo, '步行换乘 3', '03', '终点', '沙湾', source,
])

labels.length = 0
choose(path, 2)
equal('closed path keeps both occurrences', labels, [
  '2', '松山线', '正向 · 5 站',
  '01', '起点', '松山', '02', '西门', '换乘 3', '03', '美术馆', '换乘 1',
  '04', '云桥', '换乘 1', '05', '终点', '松山', source,
])
await download(1600, 900, [196, 76, 46, 255])

// Exercise the widget with extra input metadata and a mixed attribution.
const { mountShareCard } = await import('/src/widgets/share-card.js')
labels.length = 0
mountShareCard(one('#share-card'), {
  name: 'draft.json', filename: 'private.json', timestamp: '2030-01-02T11:30:00Z',
  attribution: '乘客协会 trip.json 2030-01-02 11:30 https://example.invalid/map',
  stations: [{ id: 'a', name: '甲' }, { id: 'b', name: '乙' }, { id: 'c', name: '丙' }],
  lines: [{ name: '蓝线', short: 'B', color: '#112288', paths: [['a', 'b'], ['c', 'a']] }],
})
equal('only selected names and plain source', labels, [
  'B', '蓝线', '正向 · 2 站', '01', '起点', '甲', '02', '终点', '乙', '来源 · 乘客协会',
])
return 'passed'
"""


class ShareCardTest(unittest.TestCase):
    def test_gallery(self):
        args = SimpleNamespace(width=1280, height=900, print=False, timeout=40)
        handler = functools.partial(Handler, directory=WEB)
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}/gallery/share-card.html"
                with tempfile.TemporaryDirectory(dir=WEB.parent) as profile, chromium(browser(), profile) as pipe:
                    self.assertEqual(run(pipe, url, SCRIPT, args), "passed")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
