# 三张示例图的站标、站名和线号牌

用 `python3 tools/check_markers.py docs/*.svg` 检查默认线网图的站标。脚本只数车站层，每个站计一次，半径包括描边。大圆和小圆各只有一种半径和描边。

在仓库根目录运行下列命令即可重画三张图。用默认的 `schematic` 画法、原始站名、浅色背景和 `examples/routes/` 里备好的走法。

```sh
cargo run --release --locked --example draw -- examples/vienna.json docs/vienna.svg --route examples/routes/vienna.json
cargo run --release --locked --example draw -- examples/london.json docs/london.svg --route examples/routes/london.json
cargo run --release --locked --example draw -- examples/chengdu.json docs/chengdu.svg --route examples/routes/chengdu.json
```

站名按站计数，换行只算一次。斜排站名向右上方倾斜 45 度。终点牌和沿途的[线号牌](wayfinding.md)分开计数，都不含图例。

| 线路图 | 站标 | 横排站名 | 斜排站名 | 终点牌 | 沿途线号牌 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [维也纳](vienna.svg) | 99 | 97 | 2 | 10 | 5 |
| [伦敦](london.svg) | 344 | 338 | 6 | 42 | 28 |
| [成都](chengdu.svg) | 364 | 363 | 1 | 33 | 14 |

可在仓库根目录用 Python 复核。脚本按表中顺序输出各列，并检查站名及其子行有没有被强制压缩字宽。

```python
from xml.etree import ElementTree as ET

for city in ("vienna", "london", "chengdu"):
    svg = ET.parse(f"docs/{city}.svg")
    stops = svg.findall(".//*[@data-station]")
    labels = svg.find('.//{*}g[@id="labels"]')
    flat = sum("transform" not in row.attrib for row in labels)
    tilted = sum(row.get("transform", "").startswith("rotate(-45 ") for row in labels)
    assert flat + tilted == len(labels) == len(stops)
    assert not labels.findall(".//*[@textLength]")
    ends = svg.findall('.//{*}g[@id="termini"]/{*}rect[@data-badge]')
    signs = svg.findall('.//{*}g[@id="wayfinding"]/{*}g[@data-route]')
    print(city, len(stops), flat, tilted, len(ends), len(signs))
```
