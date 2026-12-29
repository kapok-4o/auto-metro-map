# auto-metro-map

Turns a transit network into a metro map. Give it lines, stations and
coordinates. It bends the lines to 45 degrees, straightens the trunk routes,
draws ring lines as rings, spreads the crowded centre and finds room for every
station name.

**[Try it in your browser](https://kapok-4o.github.io/auto-metro-map/)**. Nothing
is uploaded, the map is computed on your own device.

![Vienna](docs/vienna.svg)

These maps came straight out of the program. Nobody moved a line or a name by hand.

![London](docs/london.svg)

![Chengdu](docs/chengdu.svg)

## Use it

In the browser you can switch cities, open your own network, blend between the
true positions and the map, add a line of your own, change language and text size,
and save the result as SVG or PNG.

On the command line:

```
cargo run --release --example draw -- examples/vienna.json map.svg
```

Add `--aspect 0.72` for a portrait sheet. The JSON quality report includes
`label_fill`, the fraction of the page covered by station name boxes.

As a Rust library:

```rust
let network = serde_json::from_str(&json)?;
let map = auto_metro_map::lay_out(&network, &Options::default())?;
let svg = auto_metro_map::svg::render(&map, &Theme::light());
```

A network is a small JSON file:

```json
{
  "name": "Example",
  "stations": [
    {"id": "a", "name": "Harbour", "lon": 16.36, "lat": 48.20},
    {"id": "b", "name": "Market", "lon": 16.38, "lat": 48.21}
  ],
  "lines": [{"id": "1", "short": "1", "color": "#d7263d", "paths": [["a", "b"]]}]
}
```

`crates/gtfs` reads the GTFS timetables that many operators publish and turns
them into such a network.

## How it works

The program works the way a person draws such a map: big shapes first, details
last. [docs/design.md](docs/design.md) lists the stages and the rules a good map
has to follow. Every change is measured against those rules on real networks.

## Licence

The code is under the MIT licence. The networks in `examples` are derived from
© OpenStreetMap contributors and available under the
[ODbL](https://www.openstreetmap.org/copyright), corrected against the operators'
own data. London contains data powered by TfL Open Data, which contains OS data
© Crown copyright and database rights. Vienna was checked with open data from the
City of Vienna, data.wien.gv.at, CC BY 4.0.

## 自动生成地铁线路图

把一座城市的轨道线网变成一张地铁线路图。给它线路、车站和坐标，它会把线拉成横、竖、
45 度，把环线画成规整的环，把挤在一起的市中心撑开，再给每座站的名字找到位置。

[在浏览器里打开就能用](https://kapok-4o.github.io/auto-metro-map/)，图在你自己的设备上算，
不上传任何东西。可以换城市、换语言、打开自己的线网、加一条线看看怎么走，画好的图能存成
SVG 或 PNG。

上面三张图都是程序直接画出来的，没有人手调过。
