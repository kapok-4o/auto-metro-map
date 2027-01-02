"""Restore intermediate stations and save a complete route after each improvement."""

import json
from pathlib import Path
from tempfile import NamedTemporaryFile

from .directions import Directions, Layout
from .network import Document, Point, distance


def _stops(a: Point, b: Point, c: Point, count: int) -> tuple[list[Point], int | None]:
    """Space stops along the run and keep them off the bend."""
    first, second = distance(a, b), distance(b, c)
    total = first + second
    spacing = total / count
    bent = abs((b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])) > 1e-7
    points = [a]
    corner = None
    for i in range(1, count):
        offset = i * spacing
        if bent and abs(offset - first) < 0.3 * spacing:
            offset = first + (0.3 if offset >= first else -0.3) * spacing
        if offset <= first:
            start, end, fraction = a, b, offset / first
        else:
            start, end, fraction = b, c, (offset - first) / second
            if bent and corner is None:
                corner = i - 1
        x = start[0] + fraction * (end[0] - start[0])
        y = start[1] + fraction * (end[1] - start[1])
        points.append((x, y))
    points.append(c)
    if bent and corner is None:
        corner = count - 1
    return points, corner


def _export(point: Point) -> list[float]:
    return [round(point[0], 12), round(-point[1], 12)]


def route_data(data: Directions, layout: Layout) -> Document:
    graph = data.graph
    positions = list(graph.points)
    paths: dict[int, list[Point]] = {}
    for segment, bend in zip(data.segments, layout.bends):
        start, end = segment.ends
        stops, corner = _stops(
            layout.points[start], bend, layout.points[end], len(segment.edges)
        )
        for node, point in zip(segment.nodes, stops):
            positions[node] = point
        for i, edge in enumerate(segment.edges):
            path = stops[i : i + 2]
            if i == corner:
                path.insert(1, bend)
            if graph.edges[edge].ends[0] != segment.nodes[i]:
                path.reverse()
            paths[edge] = path

    result = graph.route.copy()
    result["nodes"] = [
        dict(node, at=_export(positions[node["id"]])) for node in graph.route["nodes"]
    ]
    edges = []
    for edge, group in zip(graph.route["edges"], graph.parts):
        path = [paths[group[0]][0]]
        for part in group:
            path.extend(paths[part][1:])
        edges.append(dict(edge, path=[_export(p) for p in path]))
    result["edges"] = edges
    return result


def save(path: Path, route: Document) -> None:
    """Replace in the same directory so interruption leaves the last complete JSON."""
    with NamedTemporaryFile(
        mode="w", encoding="utf-8", dir=path.parent, prefix=f".{path.name}.", delete=False
    ) as stream:
        temporary = Path(stream.name)
        try:
            json.dump(route, stream, ensure_ascii=False, allow_nan=False)
            stream.write("\n")
            stream.close()
            temporary.replace(path)
        finally:
            temporary.unlink(missing_ok=True)
