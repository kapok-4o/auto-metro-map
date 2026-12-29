"""Load the published page with Chromium while its engine response is held."""

import functools
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading


PROBE = """<script>
(async () => {
  const preview = document.getElementById('startup-map')
  await preview.decode()
  if (!preview.isConnected || preview.naturalWidth === 0 || preview.getBoundingClientRect().width === 0 ||
      document.querySelector('.image svg')) {
    throw Error('The static map was unavailable before the engine response')
  }
  await new Promise(requestAnimationFrame)
  const live = new Promise((resolve, reject) => {
    const watch = new MutationObserver(() => {
      if (preview.isConnected) return
      watch.disconnect()
      const drawing = document.querySelector('.image svg')
      if (drawing?.querySelector('#labels text') && drawing.getBoundingClientRect().width > 0 &&
          getComputedStyle(drawing).visibility === 'visible') resolve()
      else reject(Error('The preview disappeared before the station names were painted'))
    })
    watch.observe(document.body, { childList: true, subtree: true })
  })
  if (!(await fetch('/ready')).ok) throw Error('The worker did not request the engine')
  await live
})().then(() => 'passed', String).then(body => fetch('/startup-result', { method: 'POST', body }))
</script>"""


def main():
    browser = os.environ.get("CHROMIUM") or shutil.which("chromium") or shutil.which("google-chrome")
    if not browser:
        raise SystemExit("Set CHROMIUM to a Chromium or Chrome executable")
    dist = Path(__file__).resolve().parent.parent / "dist"
    engine = threading.Event()
    release = threading.Event()
    done = threading.Event()
    outcome = []

    class Handler(SimpleHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if self.path == "/ready":
                if not engine.wait(15):
                    return self.send_error(408)
                release.set()
                self.send_response(204)
                self.end_headers()
            elif self.path == "/":
                page = (dist / "index.html").read_text().replace("</body>", PROBE + "</body>")
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.end_headers()
                self.wfile.write(page.encode())
            else:
                if self.path.endswith(".wasm"):
                    engine.set()
                    if not release.wait(25):
                        return self.send_error(408)
                super().do_GET()

        def do_POST(self):
            if self.path != "/startup-result":
                return self.send_error(404)
            outcome.append(self.rfile.read(int(self.headers["Content-Length"])).decode())
            self.send_response(204)
            self.end_headers()
            done.set()

    with ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=dist)) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            with tempfile.TemporaryDirectory(prefix="metro-startup-") as profile:
                run = subprocess.Popen(
                    [browser, "--headless", "--single-process", "--in-process-gpu", "--no-first-run",
                     "--disable-background-networking", "--disable-component-update", f"--user-data-dir={profile}",
                     f"http://127.0.0.1:{server.server_port}/"],
                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                )
                try:
                    done.wait(40)
                finally:
                    if run.poll() is None:
                        run.terminate()
                    run.wait(timeout=5)
        finally:
            release.set()
            server.shutdown()
        if outcome != ["passed"]:
            raise RuntimeError(outcome[0] if outcome else "The preview did not hand off to the live map")
        print("The static Vienna image stayed visible until the live SVG was mounted.")


if __name__ == "__main__":
    main()
