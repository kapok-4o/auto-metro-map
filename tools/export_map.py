"""Draw a network as PNG or single-page PDF and keep the original SVG beside it.

    python3 tools/export_map.py examples/tiny.json map.png --scale 2 --aspect 0.72
    python3 tools/export_map.py examples/tiny.json map.pdf --paper A4 --landscape --bleed-mm 3
    python3 tools/export_map.py examples/tiny.json map.pdf --width-mm 160 --height-mm 240

Put draw options after the two paths. The layout report goes to stdout.
PDF defaults to A4 portrait with no bleed. Custom sizes keep their given order
unless an orientation is specified. The sheet including bleed can be up to
200 inches per side (PDF 1.4). Set CHROMIUM to select a local browser.
"""

import argparse
import base64
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parents[1]
MM_PER_INCH = 25.4
POINTS_PER_MM = 72 / MM_PER_INCH
SVG_NS = "http://www.w3.org/2000/svg"

# Match web/src/export.ts, including Chromium's intrinsic size for fractional SVG lengths.
PAGE = """<!doctype html><meta charset="utf-8"><body>Loading<script>
const image = new Image()
image.onload = () => {
  const scale = 'SCALE'
  const limit = 16384, area = 80000000
  const w = image.naturalWidth, h = image.naturalHeight
  const fit = Math.min(1, limit / w, limit / h, Math.sqrt(area / w / h))
  const width = scale === 'fit' ? Math.max(1, Math.floor(w * fit)) : w * Number(scale)
  const height = scale === 'fit' ? Math.max(1, Math.floor(h * fit)) : h * Number(scale)
  if (!w || !h || width > limit || height > limit || width * height > area) {
    document.body.textContent = 'Unsupported PNG dimensions'
    return
  }
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  canvas.getContext('2d').drawImage(image, 0, 0, width, height)
  document.body.textContent = canvas.toDataURL('image/png')
}
image.src = 'data:image/svg+xml;base64,SVG_DATA'
</script>"""


def chromium():
    browser = os.environ.get("CHROMIUM")
    names = [browser] if browser else ["chromium", "chrome-headless-shell", "google-chrome", "chromium-browser"]
    for name in names:
        executable = shutil.which(name)
        if executable:
            return executable
    cache = os.environ.get("PLAYWRIGHT_BROWSERS_PATH")
    if cache and not browser:
        for name in ("chrome-headless-shell", "headless_shell"):
            for path in sorted(Path(cache).glob(f"chromium_headless_shell-*/chrome-*/{name}"), reverse=True):
                if shutil.which(path):
                    return str(path)
    raise ValueError("Set CHROMIUM to a local Chromium or Chrome executable")


def run_browser(browser, page, timeout, *flags):
    return subprocess.run(
        [browser, "--headless", "--single-process", "--in-process-gpu", "--disable-background-networking",
         "--disable-component-update", "--no-first-run", "--virtual-time-budget=20000",
         f"--user-data-dir={page.parent / 'profile'}", *flags, page.as_uri()],
        capture_output=True, check=True, timeout=timeout,
    )


def rasterize(browser, svg, scale, timeout):
    work = svg.parent
    page = work / "render.html"
    data = base64.b64encode(svg.read_bytes()).decode("ascii")
    page.write_text(PAGE.replace("SCALE", scale).replace("SVG_DATA", data), encoding="ascii")
    result = run_browser(browser, page, timeout, "--dump-dom")
    if b"<body>Unsupported PNG dimensions</body>" in result.stdout:
        raise ValueError("Unsupported PNG dimensions (maximum 16384 per side and 80000000 pixels). Try --scale fit")
    match = re.search(rb"<body>data:image/png;base64,([^<]+)</body>", result.stdout)
    if not match:
        raise ValueError("Chromium did not finish rendering the SVG")
    png = base64.b64decode(match[1], validate=True)
    if not png.startswith(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") or not png.endswith(b"\0\0\0\0IEND\xaeB`\x82"):
        raise ValueError("Chromium returned an incomplete PNG")
    return png


def print_size(args):
    width, height = args.width_mm, args.height_mm
    if width is None and height is None:
        width, height = 210, 297
    elif width is None or height is None or args.paper:
        raise ValueError("Use --paper A4 or supply both --width-mm and --height-mm")
    if not all(math.isfinite(n) and n > 0 for n in (width, height)):
        raise ValueError("PDF width and height must be positive and finite")
    bleed = args.bleed_mm if args.bleed_mm is not None else 0
    if not math.isfinite(bleed) or bleed < 0:
        raise ValueError("--bleed-mm must be non-negative and finite")
    if max(width, height) + 2 * bleed > 200 * MM_PER_INCH:
        raise ValueError("PDF dimensions including bleed cannot exceed 5080 mm per side")
    if any(n > 0 and round(n * POINTS_PER_MM, 8) == 0 for n in (width, height, bleed)):
        raise ValueError("PDF dimensions are too small to represent in points")
    if args.orientation:
        width, height = sorted((width, height), reverse=args.orientation == "landscape")
    return width, height, bleed


def page_boxes(pdf, sheet, width, height, bleed):
    """Resize the one page in Chromium's classic PDF, preserving its streams."""
    # Skia emits one cross-reference table. Check its offsets before editing
    # the page dictionary so binary streams are never searched or rewritten.
    end = re.search(rb"startxref\s+(\d+)\s+%%EOF\s*\Z", pdf)
    if not pdf.startswith(b"%PDF-") or not end:
        raise ValueError("Chromium returned an incomplete PDF")
    start = int(end[1])
    table, marker, trailer = pdf[start:end.start()].partition(b"trailer")
    lines = table.splitlines(keepends=True)
    if (not marker or len(lines) < 3 or lines[0].strip() != b"xref"
            or lines[1].split() != [b"0", str(len(lines) - 2).encode()]):
        raise ValueError("Unsupported Chromium PDF cross-reference table")
    offsets = [int(entry[:10]) for entry in lines[3:]]
    pages = []
    for number, offset in enumerate(offsets, 1):
        if not pdf.startswith(f"{number} 0 obj".encode(), offset):
            raise ValueError("Invalid Chromium PDF object offset")
        if re.match(rb"\d+ 0 obj\s*<<\s*/Type\s*/Page\b", pdf[offset:offset + 64]):
            pages.append(offset)
    if len(pages) != 1:
        raise ValueError("Expected a single PDF page")
    page = pages[0]
    box = re.compile(rb"/MediaBox\s*\[0 0 ([\d.]+) ([\d.]+)\]").search(pdf, page, pdf.index(b"endobj", page))
    if not box or tuple(map(float, box.groups())) != tuple(side * 72 for side in sheet):
        raise ValueError("Chromium did not honor the PDF sheet size")

    def rect(inset):
        coords = (inset, inset, width + 2 * bleed - inset, height + 2 * bleed - inset)
        return "[" + " ".join(f"{n * POINTS_PER_MM:.8f}" for n in coords) + "]"

    media = rect(0)
    boxes = f"/MediaBox {media}\n/TrimBox {rect(bleed)}\n/BleedBox {media}".encode()
    shift = len(boxes) - len(box[0])
    for i, offset in enumerate(offsets, 3):
        if offset > box.start():
            lines[i] = f"{offset + shift:010d}".encode() + lines[i][10:]
    return (pdf[:box.start()] + boxes + pdf[box.end():start] + b"".join(lines) + marker + trailer
            + f"startxref\n{start + shift}\n%%EOF\n".encode())


def print_pdf(browser, svg, width, height, bleed, timeout):
    # Whole inches avoid Chromium's CSS pixel and printer unit rounding.
    # Align the artwork to the lower left, the PDF origin, then trim the
    # excess above and to the right by setting the exact page boxes.
    sheet = tuple(math.ceil((n + 2 * bleed) / MM_PER_INCH) for n in (width, height))
    sw, sh = sheet
    art = ET.fromstring(svg.read_bytes())
    paper = art.find(f"{{{SVG_NS}}}rect")
    if paper is None or not re.fullmatch(r"#[0-9a-fA-F]{6}", paper.get("fill", "")):
        raise ValueError("Expected a draw SVG with a solid background")
    # The nested SVG's viewBox provides centered, uniform scaling inside trim.
    ET.register_namespace("", SVG_NS)
    art.attrib.update(x=str(bleed), y=str(sh * MM_PER_INCH - height - bleed),
                      width=str(width), height=str(height), preserveAspectRatio="xMidYMid meet")
    page = svg.with_name("print.html")
    page.write_text(f"""<!doctype html><meta charset="utf-8"><title>Metro map</title>
<style>@page {{size: {sw}in {sh}in; margin: 0}} body {{margin: 0}} svg {{display: block}}</style>
<body><svg width="{sw}in" height="{sh}in" viewBox="0 0 {sw * MM_PER_INCH} {sh * MM_PER_INCH}">
<rect width="100%" height="100%" fill="{paper.get('fill')}"/>
{ET.tostring(art, encoding="unicode")}</svg></body>""", encoding="utf-8")
    pdf = svg.with_name("print.pdf")
    run_browser(browser, page, timeout, "--no-pdf-header-footer", f"--print-to-pdf={pdf}")
    return page_boxes(pdf.read_bytes(), sheet, width, height, bleed)


def export(args, options):
    destination = args.output.absolute()
    svg = destination.with_suffix(".svg")
    suffix = destination.suffix.lower()
    if suffix not in (".png", ".pdf") or any(path.is_dir() or path.resolve() == args.network.resolve()
                                             for path in (destination, svg)):
        raise ValueError("Expected a .png or .pdf output and a separate .svg path beside it")
    if suffix == ".pdf":
        if args.scale is not None:
            raise ValueError("--scale is only available for PNG")
        size = print_size(args)
    elif any(v is not None for v in (args.paper, args.orientation, args.width_mm, args.height_mm, args.bleed_mm)):
        raise ValueError("Paper size, orientation and bleed require a .pdf output")
    browser = chromium()
    draw = ([args.draw.resolve()] if args.draw else
            ["cargo", "run", "--quiet", "--locked", "--release", "--example", "draw", "--"])
    # Stage beside the destination so each completed file can be renamed in place.
    with tempfile.TemporaryDirectory(prefix=".metro-", dir=destination.parent) as directory:
        work = Path(directory)
        source = work / "map.svg"
        result = subprocess.run(
            [*draw, args.network.resolve(), source, *options], cwd=ROOT,
            stdout=subprocess.PIPE, check=True, timeout=args.timeout,
        )
        if suffix == ".pdf":
            image = print_pdf(browser, source, *size, args.timeout)
        else:
            image = rasterize(browser, source, args.scale or "1", args.timeout)
        output = work / ("map" + suffix)
        output.write_bytes(image)
        source.replace(svg)
        output.replace(destination)
        sys.stdout.buffer.write(result.stdout)


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
                                  allow_abbrev=False)
    cli.add_argument("network", type=Path)
    cli.add_argument("output", type=Path, help="PNG or PDF path, also writes the same stem with .svg")
    cli.add_argument("--scale", choices=("1", "2", "3", "fit"),
                     help="pixel multiplier, or fit to shrink oversized maps (default: 1)")
    pdf = cli.add_argument_group("PDF printing")
    pdf.add_argument("--paper", choices=("A4",), type=str.upper, help="standard trim size (default: A4)")
    pdf.add_argument("--width-mm", type=float, help="custom trim width in mm")
    pdf.add_argument("--height-mm", type=float, help="custom trim height in mm")
    pdf.add_argument("--bleed-mm", "--bleed", type=float, help="extra mm on each side (default: 0)")
    orientation = pdf.add_mutually_exclusive_group()
    orientation.add_argument("--orientation", choices=("portrait", "landscape"))
    orientation.add_argument("--portrait", dest="orientation", action="store_const", const="portrait")
    orientation.add_argument("--landscape", dest="orientation", action="store_const", const="landscape")
    cli.add_argument("--draw", type=Path, help="use an existing draw binary instead of cargo run")
    cli.add_argument("--timeout", type=float, default=120, help="seconds per process (default: 120)")
    args, options = cli.parse_known_args()
    if not math.isfinite(args.timeout) or args.timeout <= 0:
        cli.error("--timeout must be positive and finite")
    try:
        export(args, options)
    except subprocess.TimeoutExpired as error:
        cli.error(f"{Path(error.cmd[0]).name} timed out")
    except subprocess.CalledProcessError as error:
        cli.error(f"{Path(error.cmd[0]).name} exited with status {error.returncode}")
    except (ValueError, OSError, ET.ParseError) as error:
        cli.error(str(error))


if __name__ == "__main__":
    main()
