"""Check the renderer's station rows as XML and as text laid out by Chromium."""

import html
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from urllib.parse import quote
from xml.etree import ElementTree as ET


def render_cases():
    result = subprocess.run(
        ["cargo", "test", "--locked", "-p", "auto-metro-map", "--test", "rtl", "--", "--exact", "mixed_rows", "--nocapture"],
        cwd=Path(__file__).resolve().parents[2], stdout=subprocess.PIPE, text=True, check=True,
    )
    return json.loads(result.stdout.split("RTL_INPUT=", 1)[1].splitlines()[0])


def check_xml(cases):
    plain = ET.fromstring(cases["plain"])
    for key in ("svg", "far"):
        root = ET.fromstring(cases[key])
        if key == "far":
            assert root.attrib.pop("data-origin") == "400000 -900000"
        labels = root.findall("{*}g[@id='labels']/{*}text")
        assert len(labels) == len(cases["labels"])
        for text, label, widths in zip(labels, cases["labels"], cases["widths"]):
            rows = list(text) or [text]
            assert [row.text for row in rows] == label["text"]
            for row, width in zip(rows, widths):
                assert abs(float(row.get("textLength")) - width) < 0.006
                assert row.get("lengthAdjust") == "spacingAndGlyphs"
            if label["station"] in cases["rtl"]:
                anchor = label["anchor"]
                assert text.get("text-anchor") == {"start": "end", "end": "start", "middle": "middle"}[anchor]
                # Undo only the permitted changes, then compare every layer.
                text.set("text-anchor", anchor)
                for node in [text, *text]:
                    assert node.attrib.pop("direction") == "rtl"
                    assert node.attrib.pop("unicode-bidi") == "isolate"
        assert ET.tostring(root) == ET.tostring(plain)


CHECK = r"""
function check(svg, cases) {
    const doc = new DOMParser().parseFromString(svg, 'image/svg+xml')
    const root = document.importNode(doc.documentElement, true)
    document.body.replaceChildren(root)
    const labels = root.querySelectorAll('#labels > text')
    if (labels.length !== cases.labels.length) throw Error('missing labels')
    labels.forEach((text, i) => {
        const label = cases.labels[i]
        const rtl = cases.rtl.includes(label.station)
        const [x, y] = label.at.map(v => v * 40)
        const baseline = root.getCTM().translate(x, y).rotate(label.angle)
        // Project actual character endpoints back onto the intended baseline.
        const matrix = baseline.inverse().multiply(text.getCTM())
        const rows = text.children.length ? Array.from(text.children) : [text]
        rows.forEach((row, j) => {
            const source = label.text[j]
            const require = (ok, what) => { if (!ok) throw Error(source + ': ' + what) }
            const style = getComputedStyle(row)
            require(style.direction === (rtl ? 'rtl' : 'ltr'), 'direction')
            if (rtl) require(style.unicodeBidi === 'isolate', 'isolation')
            require(row.getNumberOfChars() === source.length, 'character count')
            const points = Array.from(source, (_, k) => [
                row.getStartPositionOfChar(k).matrixTransform(matrix),
                row.getEndPositionOfChar(k).matrixTransform(matrix),
            ])
            const xs = points.flat().map(p => p.x)
            const width = cases.widths[i][j]
            const left = -width * {start: 0, middle: 0.5, end: 1}[label.anchor]
            const dy = j * 1.15 * 12 * (label.font_scale || 1)
            require(Math.abs(Math.min(...xs) - left) < 0.25, 'left edge')
            require(Math.abs(Math.max(...xs) - left - width) < 0.25, 'right edge')
            require(points.flat().every(p => Math.abs(p.y - dy) < 0.25), 'row baseline')
            const center = k => (points[k][0].x + points[k][1].x) / 2
            const digits = source.search(/\d\d/)
            require(center(digits) < center(digits + 1), 'reversed digits')
            const word = source.search(/[א-תء-ي]/)
            if (word >= 0) {
                require(center(word) > center(word + 1), 'word order')
                require((center(word) > center(digits)) === (word < digits), 'mixed order')
            } else {
                require(center(0) < center(1), 'Latin order')
            }
        })
    })
}
try {
    check(cases.svg, cases)
    check(cases.far, cases)
    document.body.textContent = 'passed'
} catch (error) {
    document.body.textContent = String(error)
}
"""


def browser():
    if os.environ.get("CHROMIUM"):
        return os.environ["CHROMIUM"]
    cache = os.environ.get("PLAYWRIGHT_BROWSERS_PATH")
    if cache:
        for exe in Path(cache).glob("chromium_headless_shell-*/*/*"):
            if exe.name in ("headless_shell", "chrome-headless-shell") and os.access(exe, os.X_OK):
                return exe
    for name in ("chromium", "chrome-headless-shell", "google-chrome"):
        if shutil.which(name):
            return name
    raise SystemExit("Set CHROMIUM to an installed Chromium executable")


def check_browser(cases):
    payload = json.dumps(cases).replace("<", r"\u003c")
    page = "<!doctype html><meta charset=utf-8><body><script>const cases = " + payload + "\n" + CHECK + "</script>"
    with tempfile.TemporaryDirectory(prefix="metro-rtl-") as profile:
        result = subprocess.run(
            [browser(), "--headless", "--disable-background-networking", "--disable-component-update", "--no-first-run",
             f"--user-data-dir={profile}", "--dump-dom", "data:text/html;charset=utf-8," + quote(page)],
            capture_output=True, text=True, timeout=30,
        )
    if result.returncode:
        raise SystemExit(f"Chromium exited with status {result.returncode}: {result.stderr[:400]}")
    outcome = result.stdout.partition("<body>")[2].partition("</body>")[0]
    if outcome != "passed":
        raise SystemExit("Chromium check failed: " + html.unescape(outcome[:200]))


if __name__ == "__main__":
    inputs = render_cases()
    check_xml(inputs)
    print("RTL XML checks passed", flush=True)
    check_browser(inputs)
    print("RTL Chromium coordinates passed")
