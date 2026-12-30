"""Convert local KML 2.2 station folders to network JSON on stdout.

  python3 tools/kml_in.py city.kml > city.json

Use one Folder per line and one nested Folder per path. Their names are
the line ID (also its display name) and the path ID within that line.
List stations in travel order. Repeat the first Placemark to close a loop.
Use ExtendedData/Data named station_id (or id if station_id is absent).
Reuse the same station ID, name and position at interchanges.
Coordinates are longitude,latitude[,altitude]. Altitude is ignored.

Reference a document Style by #id on the line Folder. LineStyle colors
use aabbggrr (alpha is discarded). Lines without a color use #808080.

<kml xmlns="http://www.opengis.net/kml/2.2">
  <Document>
    <name>City Metro</name>
    <Style id="red"><LineStyle><color>ff2030cc</color></LineStyle></Style>
    <Folder>
      <name>R</name>
      <styleUrl>#red</styleUrl>
      <Folder>
        <name>main</name>
        <Placemark>
          <name>West</name>
          <ExtendedData><Data name="station_id"><value>W</value></Data></ExtendedData>
          <Point><coordinates>12,48</coordinates></Point>
        </Placemark>
        <Placemark>
          <name>East</name>
          <ExtendedData><Data name="station_id"><value>E</value></Data></ExtendedData>
          <Point><coordinates>12.01,48,5</coordinates></Point>
        </Placemark>
      </Folder>
    </Folder>
  </Document>
</kml>
"""

import argparse
import json
import math
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path


KML = "http://www.opengis.net/kml/2.2"
NS = {"": KML}
DEFAULT_COLOR = "#808080"


class LocalTreeBuilder(ET.TreeBuilder):
    def doctype(self, name, pubid, system):
        raise ValueError("DOCTYPE and external entities are not supported")


def required(value, at):
    if not value.replace("\ufeff", "").strip():
        raise ValueError(f"{at}: expected nonblank text")
    return value.strip()


def read_styles(document):
    for url in document.iterfind(".//styleUrl", NS):
        if not re.fullmatch(r"#[^#/\s]+", (url.text or "").strip()):
            raise ValueError("styleUrl: only local #id references are allowed")
    if document.find(".//NetworkLink", NS) is not None or document.find(".//href", NS) is not None:
        raise ValueError("external links are not supported")

    styles = {}
    for style in document.iterfind(".//Style", NS):
        key = style.get("id")
        at = f"Style {key!r}" if key else "inline Style"
        colors = style.findall("LineStyle/color", NS)
        rgb = None
        if colors:
            value = (colors[0].text or "").strip()
            if len(colors) != 1 or not re.fullmatch(r"[0-9a-fA-F]{8}", value):
                raise ValueError(f"{at}: expected one aabbggrr LineStyle color")
            rgb = ("#" + value[6:8] + value[4:6] + value[2:4]).lower()
        if key:
            ref = "#" + key
            if ref in styles:
                raise ValueError(f"duplicate Style id {key!r}")
            styles[ref] = rgb
    return styles


def line_color(folder, styles, at):
    color = None
    for url in folder.iterfind(".//styleUrl", NS):
        ref = url.text.strip()
        if ref not in styles:
            raise ValueError(f"{at}: unknown styleUrl {ref!r}")
        rgb = styles[ref]
        if rgb is not None:
            if color and color != rgb:
                raise ValueError(f"{at}: conflicting LineStyle colors")
            color = rgb
    return color or DEFAULT_COLOR


def position(placemark, at):
    points = placemark.findall("Point", NS)
    if len(points) != 1:
        raise ValueError(f"{at}: expected one Point")
    coords = points[0].findall("coordinates", NS)
    if len(coords) != 1:
        raise ValueError(f"{at}: expected one coordinates element")
    raw = (coords[0].text or "").strip()
    try:
        values = [float(part) for part in raw.split(",", 3)]
    except ValueError:
        values = []
    if (len(values) not in (2, 3) or "_" in raw or not raw.isascii()
            or not all(math.isfinite(n) for n in values)
            or abs(values[0]) > 180 or abs(values[1]) > 90):
        raise ValueError(f"{at}: invalid coordinates, expected longitude,latitude[,altitude] in bounds")
    return values[0], values[1]


def station_id(mark, at):
    fields = mark.findall("ExtendedData/Data[@name='station_id']", NS)
    if not fields:
        fields = mark.findall("ExtendedData/Data[@name='id']", NS)
    values = fields[0].findall("value", NS) if len(fields) == 1 else []
    if len(values) != 1:
        raise ValueError(f"{at}: expected one ExtendedData station_id value")
    return required(values[0].text or "", at + " station_id")


def read_path(folder, stations, at):
    if folder.find("Folder", NS) is not None:
        raise ValueError(f"{at}: expected Placemarks, not another Folder")
    path = []
    for index, mark in enumerate(folder.findall("Placemark", NS), 1):
        where = f"{at}, Placemark {index}"
        sid = station_id(mark, where)
        name = required(mark.findtext("name", "", NS), where + " name")
        lon, lat = position(mark, where)
        station = {"id": sid, "name": name, "lon": lon, "lat": lat}
        first, origin = stations.setdefault(sid, (station, where))
        if first != station:
            field = "name" if first["name"] != name else "coordinates"
            raise ValueError(f"{where}: conflicting {field} for station {sid!r}, first at {origin}")
        path.append(sid)
    if len(set(path)) < 2:
        raise ValueError(f"{at}: path needs at least two distinct stations")
    return path


def from_kml(data, name=None):
    root = ET.fromstring(data, parser=ET.XMLParser(target=LocalTreeBuilder()))
    documents = root.findall("Document", NS)
    if root.tag != f"{{{KML}}}kml" or len(documents) != 1:
        raise ValueError("expected KML 2.2 with one Document")
    document = documents[0]
    if name is None:
        name = document.findtext("name", "KML", NS)
    name = required(name, "network name")
    if re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\ud800-\udfff\ufffe\uffff]", name):
        raise ValueError("invalid character in network name")
    styles = read_styles(document)
    stations, lines = {}, {}
    if document.find("Placemark", NS) is not None:
        raise ValueError("Document: put Placemarks inside line and path Folders")
    for i, line in enumerate(document.findall("Folder", NS), 1):
        lid = required(line.findtext("name", "", NS), f"line Folder {i} name")
        at = f"line Folder {lid!r}"
        if lid in lines:
            raise ValueError(f"{at}: duplicate line ID")
        if line.find("Placemark", NS) is not None:
            raise ValueError(f"{at}: put Placemarks inside path Folders")
        color = line_color(line, styles, at)
        paths = {}
        for j, branch in enumerate(line.findall("Folder", NS), 1):
            pid = required(branch.findtext("name", "", NS), f"{at}, path Folder {j} name")
            where = f"{at}, path Folder {pid!r}"
            if pid in paths:
                raise ValueError(f"{where}: duplicate path ID")
            paths[pid] = read_path(branch, stations, where)
        if not paths:
            raise ValueError(f"{at}: expected a path Folder")
        lines[lid] = {"id": lid, "name": lid, "color": color, "paths": list(paths.values())}
    if not lines:
        raise ValueError("Document: expected a line Folder")
    return {"name": name, "stations": [s for s, _ in stations.values()], "lines": list(lines.values())}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("file", help="local KML file, or - for stdin")
    parser.add_argument("--name", help="override the Document name (default: KML if absent)")
    args = parser.parse_args()
    try:
        data = sys.stdin.buffer.read() if args.file == "-" else Path(args.file).read_bytes()
        network = from_kml(data, args.name)
    except (OSError, ValueError, LookupError, ET.ParseError) as error:
        parser.error(str(error))
    print(json.dumps(network, ensure_ascii=False, allow_nan=False, indent=2))


if __name__ == "__main__":
    main()
