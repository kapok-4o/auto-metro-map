# auto-metro-map

[简体中文入门指南](README.zh-CN.md)

[日本語の入門ガイド](README.ja.md)

Turns a transit network into a metro map. Give it lines, stations and
coordinates. It bends the lines to 45 degrees, straightens the trunk routes,
draws ring lines as rings, spreads the crowded centre and finds room for every
station name.

**[Try it in your browser](https://kapok-4o.github.io/auto-metro-map/)**. Nothing
is uploaded, the map is computed on your own device.

![Vienna](docs/vienna.svg)

The three maps use the default schematic style and original station names.
They start from the prepared routes in [examples/routes](examples/routes/),
which run mostly along two axes like a printed diagram. The program placed
every line and label.

![London](docs/london.svg)

![Chengdu](docs/chengdu.svg)

## Use it

In the browser you can switch cities, open your own network, blend between the
true positions and the map, add a line of your own, change language and text size,
and save the result as SVG or PNG. The default schematic style keeps the route layout, leaves
gaps between parallel lines and merges adjacent services of the same colour.
Small circles mark ordinary stops. Large circles mark interchanges, termini
and shared stops. A solid line joins walking transfers beneath the circles.
Both sizes have white centres on light paper and dark centres with light
outlines on dark paper. Long routes carry extra numbers along the line.
Adding a line keeps the existing station names in place.
Select Classic to use the original drawing. For Chinese networks with
translations, the names menu also offers Chinese above English.

Draw Vienna from the repository root.

```sh
cargo run --release --example draw -- examples/vienna.json map.svg --style schematic
```

Use `--dark` for dark paper. Choose `--bilingual en` to add English after
each name or `--language en` for English alone. Use one of these language
options at a time. The browser and CLI default to `--style schematic`.
Use `--style classic` for the original drawing or `--style transit` for
larger interchange names. Rust accepts `Options::classic()` and
`Options::transit()`. Python and Node accept the same style strings.

Choose `--stop-marker tick` to mark ordinary stops with short strokes that
point toward their names, or `--stop-marker dot` for the default circles.
Both keep names centred along straight tracks where space permits. In Rust
set `Options.stop_marker` or `Map.stop_marker` to `StopMarker::Tick` or
`StopMarker::Dot`. Classic and Transit are unchanged.

A saved map without a style still renders as Classic.

Add `--route examples/routes/vienna.json` to draw from a prepared route. To
prepare one for another network, see
[Straightening an exported route](docs/design.md#straightening-an-exported-route).

Add `--aspect 0.72` for a portrait sheet. The JSON quality report includes
`label_fill`, the fraction of the page covered by station name boxes.
Large networks can fold outer branches into a compact 4:3 envelope.
Use `--no-fold-tails` to keep the unfolded geometry or `--fold-aspect 1.5`
to guide the fold toward a different ratio.
Optional `names.local`, `names.en` and `data_date` supply the heading.
Use the network's `name` as the fallback. The key below the map includes the
data attribution. The optional [water layer](docs/design.md#water) is
drawn beneath the routes.

To draw a two-station network, save this as `network.json` in the repository
root and replace `examples/vienna.json` with `network.json` in the command above.
Each line needs a `name`. The optional `short` field sets the text on its badge.

```json
{
  "name": "Example",
  "stations": [
    {"id": "a", "name": "Harbour", "lon": 16.36, "lat": 48.20},
    {"id": "b", "name": "Market", "lon": 16.38, "lat": 48.21}
  ],
  "lines": [{"id": "1", "name": "Line 1", "short": "1", "color": "#d7263d", "paths": [["a", "b"]]}]
}
```

To draw the same `network.json` with the Rust library, save this program as
`crates/auto-metro-map/examples/two_stops.rs` and run `cargo run --example two_stops`
from the repository root. Both versions write `map.svg`.

```rust
use auto_metro_map::{lay_out, svg, Network, Options};
use std::{error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let json = fs::read_to_string("network.json")?;
    let network: Network = serde_json::from_str(&json)?;
    let map = lay_out(&network, &Options::default())?;
    assert_eq!(map.stations.len(), 2);
    assert_eq!(map.tracks.len(), 1);

    let drawing = svg::render(&map, &svg::Theme::light());
    assert!(drawing.contains("Harbour"));
    assert!(drawing.contains("Market"));
    fs::write("map.svg", drawing)?;
    Ok(())
}
```

The schematic style uses the network's `names.local` for the title with
original or bilingual labels. Chengdu, for example, displays 成都.
With `--language`, the title uses the selected translation when available
and falls back to the network's `name`.

`crates/gtfs` reads the GTFS timetables that many operators publish and turns
them into such a network.

A station with more than eight different track approaches is drawn as
linked circles with a single name. Keep one station in the input. The
optional [station_groups field](docs/design.md#stations-with-more-than-eight-approaches)
identifies its markers in the returned map.

## How it works

The program works the way a person draws such a map: big shapes first, details
last. [docs/design.md](docs/design.md) lists the stages and the rules a good map
has to follow. Every change is measured against those rules on real networks.

## Licence

The code is under the MIT licence. The three city networks are derived from
© OpenStreetMap contributors and available under the
[ODbL](https://www.openstreetmap.org/copyright), corrected against the operators'
own data. London contains data powered by TfL Open Data, which contains OS data
© Crown copyright and database rights. Vienna was checked with open data from the
City of Vienna, data.wien.gv.at, CC BY 4.0.

## 自动生成地铁线路图

[中文入门指南](README.zh-CN.md)里有三座城市的绘图命令、可直接复制的两站示例、Rust 用法和常见报错处理。

把一座城市的轨道线网变成一张地铁线路图。给它线路、车站和坐标，它会把线拉成横、竖、
45 度，把环线画成规整的环，把挤在一起的市中心撑开，再给每座站的名字找到位置。

[在浏览器里打开就能用](https://kapok-4o.github.io/auto-metro-map/)，图在你自己的设备上算，
不上传任何东西。可以换城市、换语言、打开自己的线网、加一条线看看怎么走，画好的图能存成
SVG 或 PNG。默认画法保留原来的走线和站位，相邻同色线合股，并行线留缝。
普通站画小圆，换乘站和终点站画大圆，步行换乘用实线连接两个大圆。图头用 `names.local`，没有就用 `name`。
有数据日期时填 `data_date`。命令行用 `--dark` 切到深色，`--style classic` 切回经典版。
网页也能切换画法，中文城市有英文站名时可以选中英双语。

上面三张图都是程序直接画出来的，没有人手调过。
