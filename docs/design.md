# Design

A person who draws a metro map by hand settles the big shapes first and the
details last. This library works in the same order. Each stage is one function
in `crates/auto-metro-map/src`, takes the result of the stage before, and can be
used on its own.

| Stage | Module | Decides |
|---|---|---|
| Graph | `graph` | which tracks are shared, where lines cross without a station |
| Shape | `shape` | rings, straight trunk lines, a wider centre |
| Route | `route` | the grid position of every station and the course of every track |
| Space | `space` | how long each track is, so that names fit and stations are evenly spaced |
| Order | `order` | which line runs left of which on shared track |
| Labels | `label` | where every name goes |
| Drawing | `svg` | colours, corners, station markers |

`quality` measures the result. It is how two versions of a stage are compared.

## What a good map looks like

Hard rules. A map that breaks one of them is wrong.

1. Every station and every hop of the network is on the map, once.
2. A line does not touch the marker of a station it does not serve. If it has to
   run past one, the marker sits beside the line.
3. Tracks run horizontally, vertically or at 45 degrees.
4. Tracks cross only where the lines really cross.
5. No name overlaps a track, a marker or another name.
6. The same input always gives the same map.

Soft rules, most important first.

1. Few bends. A line that is roughly straight in the city is straight on the map.
   No loops, no hooks, no turn sharper than 90 degrees.
2. A ring line is one regular shape: an octagon with equal corners, or a rounded
   rectangle when the ring is long. Its stations are evenly spaced.
3. Stations are evenly spaced along a line. The dense centre is opened up, long
   outer branches are shortened.
4. Directions stay true: what is north-east of the centre stays north-east.
5. Every station has a name. Names are horizontal where possible, at 45 degrees on
   horizontal track, and stay on one side along a stretch of line.
6. Lines on shared track keep their order for as long as possible.
7. Two stations joined by a walk outside the gates lie next to each other.
8. Adding a line does not move what is already there.

## Speed

London, 13 lines and 344 stations, takes about a quarter of a second natively
on a laptop and roughly twice that in a browser. Adding a line to a finished map
takes a few milliseconds.

## Data

Networks are plain JSON, see `Network` in `model.rs`. The real networks in
`examples` start from OpenStreetMap. `tools/osm.py` fetches the raw data and
applies the corrections in `tools/fixes`, each of which names its source, so the
result can be rebuilt and checked. `tools/check.py` compares the counts with the
operator's.

## Reading

The problem is well studied. Good starting points:

- H.-Y. Wu, B. Niedermann, S. Takahashi, M. J. Roberts, M. Nöllenburg: A Survey on
  Transit Map Layout – from Design, Machine, and Human Perspectives (2020)
- H. Bast, P. Brosi, S. Storandt: Metro Maps on Octilinear Grid Graphs (2020)
- M. Nöllenburg, A. Wolff: Drawing and Labeling High-Quality Metro Maps by
  Mixed-Integer Programming (2011)
- J. M. Stott, P. Rodgers, J. C. Martínez-Ovando, S. G. Walker: Automatic Metro Map
  Layout Using Multicriteria Optimization (2011)
- Y.-S. Wang, M.-T. Chi: Focus+Context Metro Maps (2011)
