"""Run a JS async function body in the built page and print its returned string.

Use await waitFor(description, predicate) for a truthy DOM result. click(element)
queues a real mouse click; wait for its effect before the next action.
"""

import argparse
from contextlib import contextmanager
import functools
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import math
import os
from pathlib import Path
import shutil
import signal
import socket
import tempfile
import threading
import time


HELPERS = """
async function waitFor(description, predicate) {
  const start = performance.now()
  while (true) {
    const result = predicate()
    if (result) return result
    if (performance.now() - start > 15000) throw Error('Timed out waiting for ' + description)
    await new Promise(requestAnimationFrame)
  }
}
function click(element) {
  const { x, y, width, height } = element.getBoundingClientRect()
  if (!width || !height) throw Error('Cannot click a hidden element')
  sendClick(JSON.stringify({ x: x + width / 2, y: y + height / 2 }))
}
"""


class Handler(SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


@contextmanager
def chromium(browser, profile):
    # Chromium reads DevTools commands on fd 3 and writes replies on fd 4.
    # A private socket pair avoids opening a debugging port or needing WebSocket.
    client, child = socket.socketpair()
    args = [browser, "--headless", "--single-process", "--in-process-gpu", "--no-first-run",
            "--disable-background-networking", "--disable-component-update", f"--user-data-dir={profile}",
            "--remote-debugging-pipe", "about:blank"]
    with client, child:
        pid = os.posix_spawnp(browser, args, os.environ, setpgroup=0, file_actions=[
            (os.POSIX_SPAWN_DUP2, child.fileno(), 3),
            (os.POSIX_SPAWN_DUP2, child.fileno(), 4),
            (os.POSIX_SPAWN_OPEN, 2, os.devnull, os.O_WRONLY, 0),
        ])
        child.close()
        try:
            yield client
        finally:
            # Closing the pipe normally shuts Chromium down, even on a JS error.
            client.close()
            for _ in range(40):
                if os.waitpid(pid, os.WNOHANG)[0]:
                    break
                time.sleep(0.05)
            else:
                os.killpg(pid, signal.SIGKILL)
                os.waitpid(pid, 0)


def run(pipe, url, script, args):
    deadline = time.monotonic() + args.timeout
    sequence = 0
    session = None
    pending = bytearray()

    def send(method, **params):
        nonlocal sequence
        sequence += 1
        command = dict(id=sequence, method=method, params=params)
        if session:
            command["sessionId"] = session
        pipe.sendall(json.dumps(command).encode() + b"\0")
        return sequence

    def wait_for(expected):
        while True:
            while 0 not in pending:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError
                pipe.settimeout(remaining)
                chunk = pipe.recv(65536)
                if not chunk:
                    raise RuntimeError("Chromium closed the debugging pipe")
                pending.extend(chunk)
            record, _, rest = pending.partition(b"\0")
            pending[:] = rest
            message = json.loads(record)
            if "error" in message:
                raise RuntimeError(message["error"]["message"])
            if message.get("id") == expected:
                return message["result"]
            if message.get("sessionId") != session:
                continue
            if message.get("method") == expected:
                return
            if message.get("method") == "Runtime.bindingCalled" and message["params"]["name"] == "sendClick":
                # Keep reading the pending Runtime.evaluate reply while the
                # page waits for pointer capture and the resulting DOM change.
                point = json.loads(message["params"]["payload"])
                for event in ("mousePressed", "mouseReleased"):
                    send("Input.dispatchMouseEvent", type=event, button="left", clickCount=1, **point)

    def call(method, **params):
        return wait_for(send(method, **params))

    target = call("Target.createTarget", url="about:blank")
    session = call("Target.attachToTarget", targetId=target["targetId"], flatten=True)["sessionId"]
    call("Page.enable")
    call("Emulation.setDeviceMetricsOverride", width=args.width, height=args.height, deviceScaleFactor=1, mobile=False)
    if args.print:
        call("Emulation.setEmulatedMedia", media="print")
    call("Runtime.enable")
    call("Runtime.addBinding", name="sendClick")
    navigation = call("Page.navigate", url=url)
    if "errorText" in navigation:
        raise RuntimeError(navigation["errorText"])
    wait_for("Page.loadEventFired")
    # Function declarations are hoisted. Keep the script first for line numbers in JS errors.
    expression = "(async () => {" + script + "\n" + HELPERS + "})()"
    reply = call("Runtime.evaluate", expression=expression, awaitPromise=True, returnByValue=True)
    if "exceptionDetails" in reply:
        error = reply["exceptionDetails"]
        exception = error.get("exception", {})
        raise RuntimeError(exception.get("description", exception.get("value", error["text"])))
    if reply["result"]["type"] != "string":
        raise RuntimeError("The UI script must return a string")
    return reply["result"]["value"]


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("script", type=Path)
    cli.add_argument("--width", type=int, default=1280)
    cli.add_argument("--height", type=int, default=800)
    cli.add_argument("--print", action="store_true", help="emulate print media")
    cli.add_argument("--timeout", type=float, default=40, help="overall timeout in seconds")
    args = cli.parse_args()
    if min(args.width, args.height) <= 0 or not math.isfinite(args.timeout) or args.timeout <= 0:
        cli.error("Viewport dimensions and timeout must be positive")
    browser = os.environ.get("CHROMIUM") or next(
        (exe for name in ("chromium", "chrome-headless-shell", "google-chrome") if (exe := shutil.which(name))), None
    )
    if not browser:
        cli.error("Set CHROMIUM to a Chromium or Chrome executable")
    dist = Path(__file__).resolve().parent.parent / "dist"
    if not (dist / "index.html").is_file():
        cli.error("Build the web app first with npm run build")
    try:
        script = args.script.read_text(encoding="utf-8")
        with ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=dist)) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                with tempfile.TemporaryDirectory(prefix="metro-ui-") as profile, chromium(browser, profile) as pipe:
                    result = run(pipe, f"http://127.0.0.1:{server.server_port}/", script, args)
            finally:
                server.shutdown()
                thread.join()
    except TimeoutError:
        cli.exit(1, f"UI test timed out after {args.timeout:g}s\n")
    except (OSError, RuntimeError) as error:
        cli.exit(1, f"UI test failed: {error}\n")
    print(result)


if __name__ == "__main__":
    main()
