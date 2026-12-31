# Line numbers on the example maps

Run this from the repository root to measure the routes in the [three drawings](style-audit.md).

```sh
cargo run --locked --release --example wayfinding -- examples/vienna.json examples/london.json examples/chengdu.json
```

For each service, follow the painted line from the point farthest from a
route number to its nearest sign. Distances are in printed line widths.
The table shows the median of these distances across services and the
largest distance on each map, rounded to two decimal places. Before
counts terminal signs alone. After includes the [midline numbers](design.md#midline-numbers).
An unsigned component has no finite distance (∞ in the table, `null` in JSON).

| Map | Services | Median before | Median after | Max before | Max after | Numbers added |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Vienna](vienna.svg) | 5 | 139.92 | 70.04 | 154.62 | 77.33 | 5 |
| [London](london.svg) | 13 | 224.33 | 73.21 | 360.94 | 150.21 | 31 |
| [Chengdu](chengdu.svg) | 17 | 157.11 | 66.74 | ∞ | 87.85 | 25 |

Every service in Vienna and Chengdu is within 90 line widths of a number.
In London, the Circle, Elizabeth, Hammersmith & City and Northern lines
still exceed that target. Each already has the maximum of three added
numbers. The painter keeps the existing station names and routes in place.
