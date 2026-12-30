"""Browser checks for the transfer matrix widget."""

import functools
import importlib.util
import json
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import sys
import tempfile
import threading
import unittest


WEB = Path(__file__).resolve().parents[1]
UI_PATH = WEB / "tests" / "ui.py"
UI_SPEC = importlib.util.spec_from_file_location("ui", UI_PATH)
ui = importlib.util.module_from_spec(UI_SPEC)
sys.modules["ui"] = ui
UI_SPEC.loader.exec_module(ui)


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


SCRIPT = r"""
const { buildTransferGrid } = await import('/src/widgets/transfer-grid.js?test')
const grid = buildTransferGrid(window.transferDemoNetwork)
const fail = message => { throw Error(message) }
const pair = grid.cells[0][1]
if (pair.sharedCount !== 1 || pair.walkCount !== 1) fail('shared and walking counts are wrong')
if (pair.sharedStations[0].name !== 'Central') fail('shared station is wrong')
if (pair.walkingPairs.length !== 1 || pair.walkingPairs[0].from !== 'Red End') {
  fail('walking pair was not deduplicated')
}
if (grid.cells[0][2].sharedCount !== 1 || grid.cells[1][2].sharedCount !== 1) {
  fail('three-line shared station was not counted for every pair')
}
if (grid.cells[0][3].sharedCount !== 0 || grid.cells[0][3].walkCount !== 0) {
  fail('unconnected lines were linked by station names')
}
if (JSON.stringify(grid.cells[0][1]) !== JSON.stringify(grid.cells[1][0])) fail('matrix is not symmetric')
if (grid.cells[0][0] !== null) fail('diagonal was not excluded')
const first = document.querySelector('[data-transfer-cell="0-1"]')
first.focus()
first.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }))
if (document.activeElement?.dataset.transferCell !== '0-2') fail('ArrowRight did not move focus')
click(first)
await waitFor('transfer detail', () => {
  const candidate = document.querySelector('[data-transfer-detail]')
  return candidate && !candidate.hidden && candidate.textContent
})
const detail = document.querySelector('[data-transfer-detail]')
if (!detail.textContent.includes('Central') || !detail.textContent.includes('Red') ||
    !detail.textContent.includes('Blue')) fail('detail does not show station and line names')
if ((detail.textContent.match(/Central/g) ?? []).length !== 1) fail('detail duplicated a station')
detail.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
await waitFor('cell focus after Escape', () => document.activeElement === first)
return JSON.stringify({ shared: pair.sharedCount, walking: pair.walkCount, focus: first.dataset.transferCell })
"""


def browser_executable():
    configured = os.environ.get("CHROMIUM")
    if configured:
        return configured
    root = os.environ.get("PLAYWRIGHT_BROWSERS_PATH")
    if not root:
        return None
    for name in ("chrome", "Chromium", "headless_shell", "chrome-headless-shell", "google-chrome"):
        for candidate in Path(root).rglob(name):
            if candidate.is_file() and os.access(candidate, os.X_OK):
                return str(candidate)
    return None


def run_gallery():
    browser = browser_executable() or ui.shutil.which("chromium") or ui.shutil.which("chrome-headless-shell") or ui.shutil.which("google-chrome")
    if not browser:
        raise RuntimeError("Set CHROMIUM to the existing browser executable")
    with ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(QuietHandler, directory=WEB)) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            with tempfile.TemporaryDirectory(prefix="metro-transfer-ui-") as profile, ui.chromium(
                browser,
                profile,
            ) as pipe:
                return ui.run(pipe, f"http://127.0.0.1:{server.server_port}/gallery/transfer-grid.html", SCRIPT,
                              type("Args", (), {"timeout": 40, "width": 1280, "height": 800, "print": False})())
        finally:
            server.shutdown()
            thread.join()


class TransferGridTest(unittest.TestCase):
    def test_matrix_data_and_keyboard_ui(self):
        result = json.loads(run_gallery())
        self.assertEqual(result, {"shared": 1, "walking": 1, "focus": "0-1"})


if __name__ == "__main__":
    unittest.main()
