"""Exercise the theme mixer and its preview in the standalone gallery."""

from functools import partial
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory
from threading import Thread
from types import SimpleNamespace

from ui import Handler, chromium, run


WEB = Path(__file__).resolve().parents[1]


def browser():
    if path := os.environ.get("CHROMIUM"):
        return path
    if cache := os.environ.get("PLAYWRIGHT_BROWSERS_PATH"):
        for name in ("chrome-headless-shell", "headless_shell", "Chromium", "chrome"):
            for exe in Path(cache).glob(f"chromium*/**/{name}"):
                if exe.is_file() and os.access(exe, os.X_OK):
                    return str(exe)
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if path := shutil.which(name):
            return path
    raise RuntimeError("No installed Chromium found")


SCRIPT = r"""
const one = selector => document.querySelector(selector)
const all = selector => [...document.querySelectorAll(selector)]
function equal(actual, expected, description) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(description + ': expected ' + JSON.stringify(expected) + ', got ' + JSON.stringify(actual))
  }
}
const picker = field => one('#mixer input[type=color][name="' + field + '"]')
function edit(input, color, finish = true) {
  input.value = color
  input.dispatchEvent(new Event('input', { bubbles: true }))
  if (finish) input.dispatchEvent(new Event('change', { bubbles: true }))
}
const paint = (field, color) => edit(picker(field), color)
const undo = one('[data-undo]')
const reset = one('[data-reset]')
const download = one('#mixer a[download]')
const status = one('#mixer [role=status]')
async function exported() {
  equal(download.download.endsWith('.json'), true, 'JSON filename')
  const response = await fetch(download.href)
  equal(response.headers.get('content-type').startsWith('application/json'), true, 'JSON download')
  return response.json()
}
async function upload(source, valid) {
  const input = one('#mixer input[type=file]')
  const transfer = new DataTransfer()
  transfer.items.add(new File([source], 'theme.json', { type: 'application/json' }))
  input.files = transfer.files
  input.dispatchEvent(new Event('change', { bubbles: true }))
  await waitFor('file result', () => status.textContent && !input.disabled)
  equal(status.hasAttribute('data-error'), !valid, 'import feedback')
  equal(input.value, '', 'same file can be selected again')
}
function rgb(color) {
  return 'rgb(' + color.slice(1).match(/../g).map(pair => parseInt(pair, 16)).join(', ') + ')'
}
async function check(theme) {
  equal(await exported(), theme, 'downloaded theme')
  equal(picker('paper').value, theme.paper, 'paper control')
  equal(picker('text').value, theme.text, 'text control')
  equal(getComputedStyle(one('#preview')).backgroundColor, rgb(theme.paper), 'preview paper')
  equal(getComputedStyle(one('#legend')).color, rgb(theme.text), 'legend text')
  equal(getComputedStyle(one('#map text')).fill, rgb(theme.text), 'station label')
  equal(getComputedStyle(one('#map circle')).fill, rgb(theme.paper), 'station interior')
  for (const [id, color] of Object.entries(theme.lines)) {
    equal(picker('line:' + id).value, color, id + ' control')
    const selector = '[data-line="' + id + '"]'
    const swatch = one('#legend ' + selector)
    equal(getComputedStyle(swatch).backgroundColor, rgb(color), id + ' key')
    const tracks = all('#preview svg ' + selector)
    equal(tracks.length > 0 && tracks.every(track =>
      getComputedStyle(track).stroke === rgb(color) && track.getTotalLength() > 0), true, id + ' track')
  }
}
async function press(button, expected) {
  const before = download.href
  click(button)
  await waitFor(button.textContent, () => download.href !== before)
  await check(expected)
}

if (!picker('paper')) throw Error('The gallery did not mount the theme mixer')
const { contrastRatio } = await import('/src/widgets/theme-mixer.js')
// Black has luminance 0, white 1. (1 + 0.05) / (0 + 0.05) = 21.
equal(contrastRatio('#000000', '#ffffff'), 21, 'black on white')
equal(contrastRatio('#ffffff', '#000000'), 21, 'white on black')
equal(contrastRatio('#abcdef', '#abcdef'), 1, 'equal colors')
equal(contrastRatio('#777777', '#ffffff').toFixed(2), '4.48', 'linearized gray')
const initial = {
  paper: '#ffffff', text: '#172d3e',
  lines: { A1: '#1263cc', A2: '#e34c34', B: '#008669', C: '#9b51c2' },
}
await check(initial)
equal([undo.disabled, reset.disabled], [true, true], 'initial actions')
equal(all('#legend li').filter(item => item.textContent.includes('海湾线')).length, 2, 'namesakes')
const first = { ...initial, lines: { ...initial.lines, A1: '#fe8912' } }
edit(picker('line:A1'), '#ababab', false)
equal(getComputedStyle(one('#map [data-line="A1"]')).stroke, rgb('#ababab'), 'live picker preview')
paint('line:A1', first.lines.A1)
await check(first)
await press(undo, initial)
equal(undo.disabled, true, 'one undo per drag')
const hex = picker('line:A1').closest('.color-row').querySelector('input[type=text]')
edit(hex, '#FE8912', false)
await check(first)
edit(hex, '#FE8912FF')
equal(status.hasAttribute('data-error'), true, 'invalid hex feedback')
equal(hex.value, initial.lines.A1, 'discard the entire invalid edit')
await check(initial)
equal(undo.disabled, true, 'invalid input leaves history intact')
edit(hex, '#FE8912')
await check(first)
const second = { ...first, lines: { ...first.lines, A2: '#4b388f' } }
paint('line:A2', second.lines.A2)
await check(second)
paint('text', '#000000')
equal(one('#mixer output').value, '21.00:1', 'displayed contrast')
paint('paper', '#ff0000')
equal(one('#mixer output').value, '5.25:1', 'black on red, (0.2126 + 0.05) / 0.05')
const edited = { ...second, paper: '#ff0000', text: '#000000' }
await check(edited)
const saved = await (await fetch(download.href)).text()
await press(reset, initial)
await press(undo, edited)
await press(reset, initial)
await upload(saved, true)
await check(edited)
equal(one('#mixer output').value, '5.25:1', 'contrast after import')
await upload(saved, true)
await press(undo, initial)

paint('line:A1', first.lines.A1)
const previousContrast = one('#mixer output').value
for (const source of [
  '{',
  'null',
  JSON.stringify({ ...edited, paper: '#abcd' }),
  JSON.stringify({ ...edited, text: ['#ffffff'] }),
  JSON.stringify({ ...edited, lines: { ...edited.lines, C: '#GG0000' } }),
  JSON.stringify({ ...edited, lines: { ...edited.lines, unknown: '#ffffff' } }),
  JSON.stringify({ ...edited, lines: { ...edited.lines, constructor: '#ffffff' } }),
  JSON.stringify({ ...edited, lines: { A1: '#ffffff' } }),
]) {
  await upload(source, false)
  await check(first)
  equal(one('#mixer output').value, previousContrast, 'rejected file leaves contrast intact')
}
await press(undo, initial)
return 'Theme mixer passed'
"""


def main():
    args = SimpleNamespace(width=1280, height=900, print=False, timeout=30)
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=WEB)) as server:
        url = f"http://127.0.0.1:{server.server_port}/gallery/theme-mixer.html"
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            with TemporaryDirectory(dir=WEB.parent) as profile, chromium(browser(), profile) as pipe:
                print(run(pipe, url, SCRIPT, args))
        finally:
            server.shutdown()
            worker.join()


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError) as error:
        raise SystemExit(f"Theme mixer failed: {error}") from None
