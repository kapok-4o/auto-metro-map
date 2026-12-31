"""Check the Chinese quick start with the local Cargo cache and no network."""

import json
import os
import re
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
GUIDE = "README.zh-CN.md"


def check_links(page, text, other):
    # Inline links (including images) and reference-style destinations.
    links = re.findall(r"\]\(([^)\n]+)\)", text)
    links += re.findall(r"^\[[^\]]+\]:\s*(\S+)", text, re.MULTILINE)
    if other not in links:
        raise ValueError(f"{page} 缺少指向 {other} 的链接")

    # The guide also names files in commands and inline code without linking them.
    if page == GUIDE:
        links += re.findall(r"(?:`|\s)((?:[\w.-]+/)+[\w.-]+\.\w+)(?=`|\s|$)", text)
    for link in sorted(set(links)):
        url = urlsplit(link)
        if url.scheme or url.netloc or not url.path:
            continue
        path = (ROOT / unquote(url.path)).resolve()
        if ROOT not in path.parents or not path.exists():
            raise ValueError(f"{page} 引用的路径无效：{link}")


def check_example(text):
    blocks = re.findall(r"^```json\n(.*?)\n```$", text, re.MULTILINE | re.DOTALL)
    if len(blocks) != 1:
        raise ValueError(f"{GUIDE} 应包含一个完整的两站 JSON 示例")
    network = json.loads(blocks[0])
    names = sorted(station["name"] for station in network["stations"])
    if len(names) != 2 or names[0] == names[1] or not all(re.search(r"[\u4e00-\u9fff]", n) for n in names):
        raise ValueError("示例需要两个不同的中文站名")

    command = ["cargo", "run", "--release", "--example", "draw", "--"]
    options = ["--style", "schematic"]
    example = command + ["network.json", "map.svg"] + options
    if not any(line.split() == example for line in text.splitlines()):
        raise ValueError(f"缺少两站绘图命令：{' '.join(example)}")

    target = ROOT / "target"
    target.mkdir(exist_ok=True)
    draw = target / "release" / "examples" / ("draw.exe" if os.name == "nt" else "draw")
    if draw.is_file():
        command = [draw.relative_to(ROOT)]
    else:
        command[2:2] = ["--offline", "--locked"]
    with tempfile.TemporaryDirectory(prefix="check-zh-", dir=target) as directory:
        source = Path(directory) / "network.json"
        output = Path(directory) / "map.svg"
        source.write_text(blocks[0], encoding="utf-8")
        args = [*command, source.relative_to(ROOT), output.relative_to(ROOT), *options]
        result = subprocess.run(args, cwd=ROOT, check=True, stdout=subprocess.PIPE)
        report = json.loads(result.stdout)
        if report["stations"] != 2 or report["hops"] != 1:
            raise ValueError(f"预期 2 站、1 个区间，实际 {report['stations']} 站、{report['hops']} 个区间")
        svg = ET.parse(output)
        labels = svg.findall(".//{*}g[@id='labels']/{*}text")
        actual = sorted("".join(label.itertext()) for label in labels)
        if actual != names:
            raise ValueError(f"SVG 站名应为 {names}，实际为 {actual}")
        print(f"通过：{report['stations']} 站（{'、'.join(names)}），{report['hops']} 个区间，两页互链和本地引用均有效。")


def main():
    home = (ROOT / "README.md").read_text(encoding="utf-8")
    check_links("README.md", home, GUIDE)
    guide = (ROOT / GUIDE).read_text(encoding="utf-8")
    check_links(GUIDE, guide, "README.md")
    check_example(guide)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, OSError, ET.ParseError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"检查失败：{error}")
