# auto-metro-map 中文入门

[English · 项目首页](README.md) · [在浏览器中画图](https://kapok-4o.github.io/auto-metro-map/)

给出车站坐标和每条线路的停站顺序，auto-metro-map 就能画出地铁线网图。
它把线路排成水平、竖直或 45 度的线段，给市中心和站名留出空间。图上的距离会随排版调整。

## 在浏览器里试一试

打开网页，在「城市」里选一座城市。首页的三张图都用默认画法和原始站名。
长线沿途会补画线号牌，步行换乘尽量走直线。加线时，原有站名留在原位。

| 城市 | 线网数据 | 线网图 | 可以试试 |
| --- | --- | --- | --- |
| 维也纳 | [vienna.json](examples/vienna.json) | [维也纳 SVG](docs/vienna.svg) | 在「地图设置」里切换「站名语言」，找找奥塔克灵（Ottakring） |
| 伦敦 | [london.json](examples/london.json) | [伦敦 SVG](docs/london.svg) | 点车站看停靠线路，比较「真实位置」和「线路图」 |
| 成都 | [chengdu.json](examples/chengdu.json) | [成都 SVG](docs/chengdu.svg) | 选「线网图」画法和「中文 + English」，沿 7 号线看一圈 |

要画自己的线网，点「打开 JSON」或把文件拖到网页上。网页会下载选中的示例，
你打开的文件则在本机浏览器里解析、排版和绘制，不会上传到服务器。

点「加一条线」，按顺序点车站或空白处，预览变成实线后点「确认」。
用「导出」保存整张 SVG 或 PNG，已确认的新线也会画进去。切换城市或刷新网页会清空编辑，
记得先导出。要在本机启动网页，见[网页开发说明](web/README.md)。

## 从命令行画图

安装 Rust 和 Cargo，进入仓库根目录（有 [Cargo.toml](Cargo.toml) 的目录）。
下面的命令分别演示译名、深色背景和双语站名。把最后的语言或深色选项换成 `--route examples/routes/城市名.json`，就能重画首页的图。首次运行可能需要联网下载依赖。

```sh
cargo run --release --example draw -- examples/vienna.json vienna.svg --style schematic --language zh-Hans
cargo run --release --example draw -- examples/london.json london.svg --style schematic --dark
cargo run --release --example draw -- examples/chengdu.json chengdu.svg --style schematic --bilingual en
```

线网图默认用小圆标记普通站，换乘站、终点站和多线并排停靠的站用大圆。步行换乘用细实线连接两个大圆的圆心。浅色纸上用白底深边，深色纸上用纸色底、浅色边。

可在网页设置里选择短线，也可在命令行用 `--stop-marker tick` 切换到短线，用 `--stop-marker dot` 选小圆。两种标记都会尽量让竖线上的站名与车站齐平、横线上的站名对准车站中心。Rust 接口用 `Options.stop_marker`，可选 `StopMarker::Tick` 和 `StopMarker::Dot`。换乘站、终点站和另外两种画法不受影响。

`--` 后面依次是输入 JSON、输出 SVG 和绘图选项。用浏览器打开生成的 SVG 看图。
终端的标准输出是 JSON 质量报告，其中 `stations` 是车站数，`hops` 是相邻车站之间的区间数，
共用区间只计一次。绘图耗时写到标准错误。

| 选项 | 用途 |
| --- | --- |
| `--style schematic` | 网页和命令行默认都用等宽线、小圆和大圆。`--style classic` 切回经典版，`--style transit` 保留原有的换乘站排字方式 |
| `--language zh-Hans` | 选简体中文译名。省略时使用原始站名 |
| `--bilingual en` | 在原名后加英文译名，不能和 `--language` 同用 |
| `--dark` | 使用深色背景，保留线路原色 |
| `--aspect 0.72` | 指定目标宽高比（宽除以高），这里是竖版，实际比例可能有所不同 |
| `--no-fold-tails` | 关闭大线网默认的外围折线排版。用 `--fold-aspect 1.5` 可以调整折叠时的目标宽高比 |
| `--text-size 0.3` | 设置基准字高，单位是网格，默认值为 0.3 |
| `--spread 0.6` | 调节站距，从 0（接近真实距离）到 1（尽量均匀），默认值为 0.6 |

## 画自己的第一条线

用 UTF-8 保存为仓库根目录的 `network.json`，也可拖进网页。

```json
{
  "name": "江城",
  "names": {"local": "江城", "en": "Jiangcheng"},
  "stations": [
    {"id": "a", "name": "江湾", "names": {"en": "Jiangwan"}, "lon": 114.28, "lat": 30.58},
    {"id": "b", "name": "书院", "names": {"en": "Shuyuan"}, "lon": 114.30, "lat": 30.59}
  ],
  "lines": [
    {"id": "1", "name": "一号线", "short": "1", "color": "#d7263d", "paths": [["a", "b"]]}
  ]
}
```

```sh
cargo run --release --example draw -- network.json map.svg --style schematic
```

`map.svg` 里「江湾」和「书院」之间有一个红色区间。
报告里应有 `"stations": 2` 和 `"hops": 1`。在命令末尾加 `--language en` 看英文版，
或加 `--bilingual en` 同时看中英文。

### 怎么填线网数据

顶层要有图名 `name`、车站数组 `stations` 和线路数组 `lines`。站点和线路的 `id` 都用字符串，
不能为空或只含空白。站点编号在车站表内唯一，线路编号在线路表内唯一。

- 每座站填写 `id`、`name`、经度 `lon`（−180 到 180）和纬度 `lat`（−90 到 90）。坐标用度数，写成数字，不加引号。
- 每条线填写 `id`、`name`、`color` 和 `paths`。颜色用 `#` 加六位十六进制数字。可选的 `short` 用作线号，不能代替 `name`。
- `paths` 里的每个数组按行车顺序列出已有的车站编号。支线可以另写一个数组。每座站都要有车停靠，整张网至少要有一条路径连接两个不同的站。

**换乘。** 同站换乘只建一座站，让两条线的路径都经过它的 `id`。如果是两个独立车站间的步行换乘，
在顶层用 `links` 写成编号对。例如伦敦的 `"links": [["s2", "s77"]]` 连接 Bank 和 Monument。
两站都要在各自的线路里出现，步行连接不计入行车区间。

**环线。** 在一条路径的末尾再写一次起点编号，例如 `"paths": [["a", "b", "c", "d", "a"]]`。
车站表中起点只写一次。成都 7 号线的路径就以崔家店（`s119`）开始和结束。

**译名。** 在车站的 `names` 里按语言代码填译名，例如 `"names": {"en": "Jiangwan"}`。
缺少所选译名时保留该站的 `name`。命令行双语模式跳过缺失、空白或与原名相同的译名。
线网图画法还会读顶层的 `names` 来选图名，原始站名和双语模式用 `local`，缺少译名时用顶层 `name`。

完整字段见 [JSON Schema](docs/network.schema.json)。它描述了字段类型和范围，
编号重复、路径或步行连接引用了不存在的站等问题还要对照车站表检查。

## 在 Rust 里调用

沿用上面的 `network.json`。在 [crates/auto-metro-map/examples](crates/auto-metro-map/examples/)
目录里新建 `two_stops.rs`，写入下面的程序。仓库已有这个示例所需的依赖。

```rust
use auto_metro_map::{lay_out, svg, Network, Options};
use std::{error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let json = fs::read_to_string("network.json")?;
    let network: Network = serde_json::from_str(&json)?;
    let map = lay_out(&network, &Options::default())?;
    let drawing = svg::render(&map, &svg::Theme::light());
    fs::write("library.svg", drawing)?;
    Ok(())
}
```

在仓库根目录运行，打开生成的 `library.svg`，应当和两站示例的 `map.svg` 一样。

```sh
cargo run --example two_stops
```

[`lay_out`](crates/auto-metro-map/src/lib.rs) 返回排好版的地图。`lay_out_detailed` 还会给出质量报告，
以及输入车站、线路在图中的对应编号。排版原理见[设计说明](docs/design.md)。

## 常见问题

| 现象 | 怎么查 |
| --- | --- |
| 找不到输入文件或 Cargo 项目 | 回到仓库根目录，确认文件名是 `network.json`，没有多出 `.txt` 后缀 |
| 提示 JSON 格式有误或缺少字段 | 按行号和列号检查英文双引号、括号和逗号。若提示缺少 `name`，检查图名、站名和线路全名 |
| `DuplicateId` 或 `UnknownStation` | 检查同一张表里的重复编号。逐个对照 `paths` 和 `stations`，注意大小写，别把站名写成编号 |
| `Empty` 或提示线路没有连接两站 | 检查 `paths` 的两层方括号，确保至少有一对不同的相邻站，只有 `links` 画不出线路 |
| `NoLayout` 或 `Invalid` | 检查经纬度是否写反、有无未被线路引用的站。先用两站示例试跑，再逐条加线，必要时试试 `--spread 0.5` |
| 图上少了站名 | 对比报告里的 `labelled` 和 `stations`。空间不足时可以减小 `--text-size`，或去掉 `--aspect` 重新排版 |

在仓库根目录运行下面的命令，可以离线复查本页。脚本会提取两站示例，核对 SVG 站名、
区间数和本地文件引用。它优先复用已编译的发布版 `draw`，找不到时才用 Cargo 离线构建，
这时需要本机已有依赖缓存。修改引擎后，请先重跑上面的两站绘图命令更新 `draw`。

```sh
python3 tools/check_zh.py
```

## 数据来源和许可

代码采用 [MIT 许可](LICENSE)。三座城市的线网数据来自
© [OpenStreetMap contributors](https://www.openstreetmap.org/copyright)，
按 [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/) 提供，并参照运营方资料校对。
使用自己的数据时，可在顶层 `attribution` 字段填写来源。

- 维也纳使用 City of Vienna 的开放数据（[data.wien.gv.at](https://data.wien.gv.at/)，[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)）。见[维也纳校对记录](tools/fixes/vienna.json)。
- 伦敦包含 [Powered by TfL Open Data](https://tfl.gov.uk/info-for/open-data-users/) 的数据，含 OS 数据 © Crown copyright and database rights。见 [TfL 使用条款](https://tfl.gov.uk/corporate/terms-and-conditions/transport-data-service)和[伦敦校对记录](tools/fixes/london.json)。
- 成都参照[成都轨道交通运营时刻表](https://www.chengdurail.com/op/station-time)核对停站顺序和线路范围。见[成都校对记录](tools/fixes/chengdu.json)。
