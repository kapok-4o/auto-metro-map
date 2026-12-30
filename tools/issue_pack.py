"""将 draw --check --json 的预检结果打包到本地，无需提供原网，也不上传。

用法示例
  python3 -B tools/issue_pack.py check.json issue.zip --settings settings.json
  draw --check --json network.json | python3 -B tools/issue_pack.py - issue.zip

不需要原网的预检小样
  echo '{"ok":false,"errors":[{"kind":"semantic","code":"unknown","path":"lines[0].paths[1][2]"}]}' | python3 -B tools/issue_pack.py - sample.zip

settings.json 小样（各项均可省略，不接受语言代码或完整绘图报告）
  {"style":"transit","dark":true,"bilingual":false,"text_size":0.3,"spread":0.6,"target_aspect_ratio":0.72}
  style 只选 classic 或 transit，spread 为 0 到 1，字号和目标宽高比须为正数。

打包成功返回 0，即使预检有错。输入无效或无法新建 ZIP 时返回非零。
转交前请检查包内的 diagnostics.json 和 README.txt，避免发送原始预检结果。
"""

import argparse
from collections import Counter
import json
import math
from pathlib import Path
import re
import sys
from zipfile import ZipFile, ZipInfo


# draw/check.rs can report a type error at any of these positions.
# validate.rs restricts each semantic code to a subset of them.
IDS = {"stations[].id", "lines[].id"}
REFERENCES = {"lines[].paths[][]", "links[][]"}
WATER_COORDINATES = {"water[].points[][]", "water[].rings[][][]"}
SEMANTIC_PATHS = {
    "string": IDS | REFERENCES | {
        "name", "names", "attribution", "stations[].name", "stations[].names",
        "lines[].name", "lines[].short", "water[].name", "water[].names",
    },
    "duplicate": IDS,
    "coordinate": {"stations[].lon", "stations[].lat"} | WATER_COORDINATES,
    "color": {"lines[].color"},
    "unknown": REFERENCES,
    "water": {"water[].width_m", "water[].points", "water[].rings", "water[].rings[]"},
    "empty": {"lines"},
    "orphan": {"stations[].id"},
}
TYPE_PATHS = {
    "$", "stations", "stations[]", "lines[]", "lines[].mode", "lines[].paths",
    "lines[].paths[]", "links", "links[]", "water", "water[]", "water[].kind",
    "water[].points[]", "water[].rings[][]",
}.union(*SEMANTIC_PATHS.values())
INDEX = re.compile(r"\[(0|[1-9][0-9]{0,19})\]")
MAX_ERRORS = 64
MAX_USIZE = 2**64 - 1

ADVICE = {
    "syntax": "检查附近的引号和括号是否成对，以及逗号是否多写或漏写。",
    "type": "检查必填字段、值的类型、数组长度和枚举选项。",
    "string": "检查空白 ID 和 XML 不允许的控制字符。",
    "duplicate": "同类 ID 必须唯一，修改重复项并同步更新引用。",
    "coordinate": "经度应在 -180 到 180 之间，纬度应在 -90 到 90 之间。",
    "color": "颜色应为 # 后接六位十六进制数字。",
    "unknown": "核对引用的车站 ID 是否出现在 stations 中，注意大小写。",
    "water": "河宽须为正，河流至少要有两个点，水域至少要有一个环且每环至少三个点。",
    "empty": "至少一条线路要有两个相邻、不同且已定义的车站。",
    "orphan": "检查车站是否出现在行车路径中，步行换乘不算行车服务。",
}


def unique_object(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError
    return obj


def read_json(source):
    data = sys.stdin.buffer.read() if source == "-" else Path(source).read_bytes()
    return json.loads(data.decode("utf-8-sig"), object_pairs_hook=unique_object)


def location(path, allowed):
    if not isinstance(path, str):
        raise ValueError
    # A translation key is opaque, even if it looks like more fields or indices.
    prefix, separator, _ = path.partition("names.")
    if separator:
        path = prefix + "names"
    shape = INDEX.sub("[]", path)
    if "[]" in path or shape not in allowed:
        raise ValueError

    parts = []
    for field in path.split("."):
        parts.append(field.partition("[")[0])
        for index in INDEX.findall(field):
            number = int(index)
            if number > MAX_USIZE:
                raise ValueError
            parts.append(number)
    if shape in WATER_COORDINATES | {"links[][]"} and parts[-1] > 1:
        raise ValueError
    return parts


def diagnostic(item):
    if not isinstance(item, dict):
        raise ValueError
    kind = item.get("kind")
    if kind == "syntax" and item.keys() == {"kind", "line", "column"}:
        line, column = item["line"], item["column"]
        if type(line) is int and type(column) is int and 1 <= line <= MAX_USIZE and 0 <= column <= MAX_USIZE:
            return {"kind": "syntax", "line": line, "column": column}
    if kind == "type" and item.keys() == {"kind", "path", "message"}:
        if isinstance(item["message"], str):
            return {"kind": "type", "location": location(item["path"], TYPE_PATHS)}
    if kind == "semantic" and item.keys() == {"kind", "path", "code"}:
        code = item["code"]
        if isinstance(code, str) and code in SEMANTIC_PATHS:
            return {"kind": "semantic", "code": code, "location": location(item["path"], SEMANTIC_PATHS[code])}
    raise ValueError


def settings(obj):
    if not isinstance(obj, dict):
        raise ValueError
    result = {}
    for key, value in obj.items():
        if key == "style":
            valid = value in ("classic", "transit")
        elif key in ("dark", "bilingual"):
            valid = type(value) is bool
        elif key in ("text_size", "spread", "target_aspect_ratio"):
            valid = type(value) in (float, int) and math.isfinite(value)
            valid = valid and (0 <= value <= 1 if key == "spread" else value > 0)
        else:
            raise ValueError
        if not valid:
            raise ValueError
        result[key] = value
    return result


def summarize(report):
    if not isinstance(report, dict) or report.keys() != {"ok", "errors"}:
        raise ValueError
    items = report["errors"]
    if not isinstance(items, list) or len(items) > MAX_ERRORS:
        raise ValueError
    if type(report["ok"]) is not bool or report["ok"] != (not items):
        raise ValueError
    errors = [diagnostic(item) for item in items]
    counts = Counter(error.get("code", error["kind"]) for error in errors)
    return {"ok": not errors, "errors": errors, "counts": {"total": len(errors), "by_code": counts}}


def guide(summary):
    lines = [
        "线网预检排查说明",
        f"本次预检报告了 {summary['counts']['total']} 个错误。数组下标从 0 开始。",
        "请在本地对照原文件检查。译名只定位到 names，具体键名和错误原文已省略。",
    ]
    if summary["ok"]:
        lines.append("预检通过。预检只检查输入，不能保证排图成功。")
    elif len(summary["errors"]) == MAX_ERRORS:
        lines.append("本次已达到预检报告上限，文件中可能还有未列出的错误。")
    for error in summary["errors"]:
        code = error.get("code", error["kind"])
        if code == "syntax":
            where = f"第 {error['line']} 行第 {error['column']} 列"
        else:
            root, *rest = error["location"]
            where = root + "".join(f"[{part}]" if isinstance(part, int) else f".{part}" for part in rest)
        lines.append(f"{where} ({code}) {ADVICE[code]}")
    if not summary["ok"]:
        lines.append("修正后请在本地重新运行 draw --check --json，确认是否还有其他错误。")
    return "\n".join(lines) + "\n"


def write_pack(output, summary):
    data = json.dumps(summary, indent=2, sort_keys=True, allow_nan=False) + "\n"
    files = [("diagnostics.json", data), ("README.txt", guide(summary))]
    with ZipFile(output, "x") as archive:
        for name, content in files:
            info = ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = 0o100600 << 16
            archive.writestr(info, content.encode("utf-8"))


class Parser(argparse.ArgumentParser):
    def error(self, message):
        # argparse normally echoes unrecognized arguments, including filenames.
        super().error("参数有误，请用 --help 查看用法。")


def main(argv=None):
    cli = Parser(prog="issue_pack.py", description=__doc__, allow_abbrev=False,
                 formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("check", help="预检 JSON 文件，- 表示标准输入")
    cli.add_argument("output", type=Path, help="新建的本地 ZIP 文件，不覆盖已有文件")
    cli.add_argument("--settings", type=Path, help="可选的绘图设置 JSON 文件")
    args = cli.parse_args(argv)
    failure = "无法读取预检结果或格式不符，请提供 draw --check --json 的输出。"
    try:
        summary = summarize(read_json(args.check))
        failure = "无法读取绘图设置或包含不支持的字段或值，请用 --help 查看小样。"
        summary["settings"] = settings(read_json(args.settings)) if args.settings else {}
        failure = "无法新建 ZIP，请检查输出目录并使用未占用的文件名。"
        write_pack(args.output, summary)
    except (OSError, ValueError, OverflowError, RecursionError):
        print(failure, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
