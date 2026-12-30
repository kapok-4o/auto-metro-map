import unittest
from collections import defaultdict
from copy import deepcopy
from html.parser import HTMLParser
from xml.etree.ElementTree import TreeBuilder

from rider_page import render_page


SLASH = "A/B"
PERCENT = "A%2FB"
HASH = "A#B"
SPACE = "A B"
COMBINING = "Ae\u0301B"
COMPOSED = "A\u00e9B"

# Keep the expected URL spellings independent of the page's encoder.
TOKENS = {
    SLASH: "A%2FB",
    PERCENT: "A%252FB",
    HASH: "A%23B",
    SPACE: "A%20B",
    COMBINING: "Ae%CC%81B",
    COMPOSED: "A%C3%A9B",
}


def network():
    paths = {
        SLASH: [[SLASH, HASH, SPACE], [SLASH, HASH, COMBINING]],
        PERCENT: [[PERCENT, SLASH, PERCENT]],
        HASH: [[HASH, COMPOSED]],
        SPACE: [[SPACE, SLASH]],
        COMBINING: [[COMBINING, COMPOSED]],
        COMPOSED: [[COMPOSED, COMBINING]],
    }
    return {
        "name": "Fragment Junction",
        "stations": [
            {"id": key, "name": f"Station {i}", "lon": i, "lat": 0}
            for i, key in enumerate(paths)
        ],
        "lines": [
            {"id": key, "name": f"Line {i}", "color": "#247abc", "paths": branches}
            for i, (key, branches) in enumerate(paths.items())
        ],
        "links": [[PERCENT, SLASH], [COMBINING, COMPOSED]],
    }


class RiderPage(HTMLParser):
    def __init__(self, html):
        super().__init__()
        self.targets = defaultdict(list)
        self.tree = TreeBuilder()
        self.feed(html)
        self.close()
        self.root = self.tree.close()

    def handle_starttag(self, tag, attrs):
        element = self.tree.start(tag, dict(attrs))
        if "id" in element.attrib:
            self.targets[element.get("id")].append(element)
        if tag == "meta":
            self.tree.end(tag)

    def handle_endtag(self, tag):
        self.tree.end(tag)

    def handle_data(self, data):
        self.tree.data(data)

    def target(self, link):
        # Fragment lookup uses the literal HTML id, including any percent signs.
        target, = self.targets[link.attrib["href"][1:]]
        return target


class RiderFragmentTests(unittest.TestCase):
    def test_shared_station_and_line_ids(self):
        self.check_page(network())

    def test_reordered_station_table(self):
        data = network()
        data["stations"].reverse()
        self.check_page(data)

    def check_page(self, data):
        page = RiderPage(render_page(deepcopy(data)))
        for fragment, elements in page.targets.items():
            self.assertTrue(fragment)
            self.assertEqual(len(elements), 1, fragment)
        for link in page.root.iter("a"):
            href = link.get("href", "")
            self.assertTrue(href.startswith("#"), href)
            self.assertIn(href[1:], page.targets, href)

        stations = {station["id"]: station for station in data["stations"]}
        sections = page.root.findall(".//section[@data-kind='station']")
        self.assertCountEqual([s.get("data-station-id") for s in sections], stations.keys())
        cards = {s.get("data-station-id"): s for s in sections}
        visits = self.check_lines(page, data["lines"], cards)

        neighbors = defaultdict(list)
        for first, second in data["links"]:
            neighbors[first].append(second)
            neighbors[second].append(first)
        for station_id, card in cards.items():
            with self.subTest(station=station_id):
                self.assertEqual(card.get("id"), f"station-{TOKENS[station_id]}")
                self.assertEqual(card.findtext("h3"), stations[station_id]["name"])
                self.assertEqual(card.findtext("p[@class='station-id']"), f"Station ID: {station_id}")
                self.check_visits(page, card, visits[station_id])
                self.check_walks(page, card, neighbors[station_id], cards)

    def check_lines(self, page, lines, cards):
        directory = page.root.find(".//nav")
        self.assertEqual(directory.get("id"), "line-directory")
        entries = directory.findall(".//li")
        sections = page.root.findall(".//section[@data-kind='line']")
        visits = defaultdict(list)
        for line, entry, section in zip(lines, entries, sections, strict=True):
            line_id = line["id"]
            token = TOKENS[line_id]
            self.assertEqual(entry.findtext("a"), line["name"])
            self.assertEqual(entry.findtext("span[@class='line-id']"), f"({line_id})")
            self.assertIs(page.target(entry.find("a")), section)
            self.assertEqual(section.get("id"), f"line-{token}")
            self.assertEqual(section.get("data-line-id"), line_id)
            self.assertEqual(section.findtext("h2/span[@class='line-id']"), f"({line_id})")
            self.assertIs(page.target(section.find("p/a")), directory)

            branches = section.findall("section[@data-kind='path']")
            for p, (path, branch) in enumerate(zip(line["paths"], branches, strict=True)):
                self.assertEqual(branch.get("id"), f"path-{token}-{p}")
                self.assertEqual(branch.get("data-line-id"), line_id)
                self.assertEqual(branch.get("data-path-index"), str(p))
                rows = branch.findall(".//tbody/tr")
                for i, (station_id, row) in enumerate(zip(path, rows, strict=True)):
                    self.assertEqual(row.get("id"), f"stop-{token}-{p}-{i}")
                    self.assertEqual(row.findtext("th"), str(i + 1))
                    link = row.find("td/a")
                    self.assertEqual(link.get("data-station-id"), station_id)
                    self.assertIs(page.target(link), cards[station_id], link.get("href"))
                    self.assertEqual(link.text.rstrip(), cards[station_id].findtext("h3"))
                    visits[station_id].append((line["name"], section, p, i, row))
        return visits

    def check_visits(self, page, card, visits):
        entries = card.findall("ul[@class='occurrences']/li")
        for entry, (name, section, p, i, row) in zip(entries, visits, strict=True):
            line, stop = entry.findall("a")
            self.assertEqual(line.text, name)
            self.assertIs(page.target(line), section)
            self.assertEqual(stop.get("data-transfer"), "same-station")
            self.assertEqual(stop.text, f"path {p + 1}, stop {i + 1}")
            self.assertIs(page.target(stop), row, stop.get("href"))

    def check_walks(self, page, card, neighbors, cards):
        walks = card.find("ul[@class='walking-transfers']")
        links = walks.findall(".//a")
        labels = walks.findall(".//span[@class='station-id']")
        self.assertEqual([label.text for label in labels], [f"({key})" for key in neighbors])
        for link, neighbor in zip(links, neighbors, strict=True):
            self.assertEqual(link.get("data-transfer"), "walking")
            self.assertEqual(link.get("data-station-id"), neighbor)
            self.assertIs(page.target(link), cards[neighbor])
            self.assertEqual(link.text, cards[neighbor].findtext("h3"))


if __name__ == "__main__":
    unittest.main()
