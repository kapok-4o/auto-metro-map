"""Check every station-name row in actual Chromium-rasterized SVG images."""

import argparse
import html
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("svg", nargs="+", type=Path)
    args = cli.parse_args()
    browser = os.environ.get("CHROMIUM") or next(
        (exe for name in ("chromium", "chrome-headless-shell", "google-chrome") if (exe := shutil.which(name))), None
    )
    if not browser:
        cli.error("Set CHROMIUM to a Chromium or Chrome executable")
    harness = Path(__file__).with_suffix(".html").read_text()
    rows = failures = 0
    with tempfile.TemporaryDirectory(prefix="metro-raster-") as temp:
        root = Path(temp)
        page = root / "test.html"
        for first in range(0, len(args.svg), 20):
            batch = [(p.name, p.read_text()) for p in args.svg[first:first + 20]]
            payload = json.dumps(batch, ensure_ascii=True).replace("<", "\\u003c")
            page.write_text(harness.replace("async function inspect", f"const CASES = {payload}\nasync function inspect", 1))
            result = subprocess.run(
                [browser, "--headless", "--single-process", "--in-process-gpu", "--disable-background-networking",
                 "--disable-component-update", "--no-first-run", "--virtual-time-budget=20000",
                 f"--user-data-dir={root / 'profile'}", "--dump-dom", page.as_uri()],
                capture_output=True, text=True, check=True, timeout=60,
            )
            content = re.search(r"<body>(.*?)</body>", result.stdout, re.S)
            if not content or not content[1].startswith("["):
                raise RuntimeError(f"Chromium did not finish the raster check: {html.unescape(content[1])[:300] if content else result.stderr[:300]}")
            records = json.loads(html.unescape(content[1]))
            if len(records) != len(batch):
                raise RuntimeError("Chromium omitted an SVG")
            for record in records:
                rows += record["count"]
                failures += len(record["missing"]) or int(record["count"] == 0)
                print(json.dumps(record, ensure_ascii=False), flush=True)
    print(f"{len(args.svg)} SVGs, {rows} name rows, {failures} failures", flush=True)
    return bool(failures)


if __name__ == "__main__":
    raise SystemExit(main())
