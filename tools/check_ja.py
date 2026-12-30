#!/usr/bin/env python3
"""Check the Japanese getting-started guide with local files only."""

import json
import re
import shlex
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path
from urllib.parse import unquote, urlsplit


ROOT = Path(__file__).resolve().parents[1]
GUIDE = "README.ja.md"


def links(page: str, text: str) -> list[str]:
    found = re.findall(r"\]\(([^)\n]+)\)", text)
    found += re.findall(r"^\[[^\]]+\]:\s*(\S+)", text, re.MULTILINE)
    for link in sorted(set(found)):
        url = urlsplit(link)
        if url.scheme or url.netloc or not url.path:
            continue
        path = (ROOT / unquote(url.path)).resolve()
        if ROOT not in path.parents or not path.is_file():
            raise ValueError(f"{page} のリンク先がありません: {link}")
    return found


def fenced(text: str, language: str) -> list[str]:
    return re.findall(rf"^```{language}\n(.*?)\n```$", text, re.MULTILINE | re.DOTALL)


def command_lines(text: str) -> list[list[str]]:
    return [shlex.split(line.strip()) for line in text.splitlines() if line.strip().startswith("cargo run ")]


def run_gtfs(command: list[str], directory: Path) -> None:
    result = subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
    network = json.loads(result.stdout)
    if len(network["stations"]) != 3 or len(network["lines"]) != 1:
        raise ValueError("GTFS サンプルは 3 駅、1 路線になるはずです")
    if not network["attribution"]:
        raise ValueError("GTFS サンプルの agency.txt から署名を読み取れていません")
    (directory / "gtfs-network.json").write_text(result.stdout, encoding="utf-8")


def run_network(command: list[str], network: dict, directory: Path) -> None:
    paths = command[command.index("--") + 1 :]
    if len(paths) < 2:
        raise ValueError("描画コマンドに入力 JSON と SVG のパスがありません")
    source = directory / "network.json"
    output = directory / "map.svg"
    source.write_text(json.dumps(network, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    args = command[: command.index("--") + 1] + [str(source), str(output), *paths[2:]]
    result = subprocess.run(args, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
    report = json.loads(result.stdout)
    if report["stations"] != 4:
        raise ValueError(f"日本語サンプルの駅数は 4 のはずです: {report['stations']}")

    expected = ["中央", "中央", "公園", "港"]
    labels = ET.parse(output).findall(".//{*}g[@id='labels']/{*}text")
    actual = sorted("".join(label.itertext()) for label in labels)
    if actual != expected:
        raise ValueError(f"日本語駅名が一致しません: {actual}")
    if not any("サンプル交通局" in text for text in output.read_text(encoding="utf-8").splitlines()):
        raise ValueError("日本語サンプルの署名が SVG にありません")


def check_guide() -> None:
    home = (ROOT / "README.md").read_text(encoding="utf-8")
    guide = (ROOT / GUIDE).read_text(encoding="utf-8")
    home_links = links("README.md", home)
    guide_links = links(GUIDE, guide)
    if GUIDE not in home_links:
        raise ValueError("README.md から README.ja.md へのリンクがありません")
    for target in ("README.md", "web/README.md", "LICENSE"):
        if target not in guide_links:
            raise ValueError(f"{GUIDE} から {target} へのリンクがありません")

    required = ("ブラウザ内で処理", "用紙", "路線を追加", "制限", "translations.txt", "agency.txt")
    missing = [phrase for phrase in required if phrase not in guide]
    if missing:
        raise ValueError(f"{GUIDE} に必要な説明がありません: {', '.join(missing)}")

    json_blocks = fenced(guide, "json")
    if len(json_blocks) != 1:
        raise ValueError(f"{GUIDE} には日本語 JSON 例を 1 つだけ置いてください")
    network = json.loads(json_blocks[0])
    station_names = [station["name"] for station in network["stations"]]
    if len(station_names) != 4 or station_names.count("中央") != 2:
        raise ValueError("日本語 JSON 例には同名の中央駅を 2 つ含めてください")
    if network["stations"][1].get("names", {}).get("ja") is not None:
        raise ValueError("日本語 JSON 例の 2 つ目の中央駅は元の駅名へのフォールバックを示してください")
    if network["lines"][0]["paths"][0][0] != network["lines"][0]["paths"][0][-1]:
        raise ValueError("日本語 JSON 例の環状線を閉じてください")
    if not network.get("attribution"):
        raise ValueError("日本語 JSON 例に署名がありません")
    if not all(re.search(r"[\u3040-\u30ff\u4e00-\u9fff]", name) for name in station_names):
        raise ValueError("日本語 JSON 例の駅名に日本語がありません")

    commands = command_lines(guide)
    gtfs = next((command for command in commands if "read_gtfs" in command), None)
    draw = next((command for command in commands if "--example" in command and "draw" in command), None)
    if gtfs is None or draw is None:
        raise ValueError("GTFS 読み込みと描画の cargo コマンドが見つかりません")
    with tempfile.TemporaryDirectory(prefix="check-ja-", dir=ROOT / "target") as temporary:
        directory = Path(temporary)
        run_gtfs(gtfs, directory)
        run_network(draw, network, directory)
    print("合格: GTFS 3 駅、日本語 4 駅、日本語駅名、環状線、署名、相対リンク、MIT ライセンス入口を確認しました。")


def main() -> None:
    check_guide()


if __name__ == "__main__":
    main()
