import json
from pathlib import Path
import subprocess
import sys
import unittest

from tikz_map import render


def commands(result, command):
    return [line for line in result.splitlines() if line.startswith(command)]


class TikzMapTests(unittest.TestCase):
    def setUp(self):
        self.drawing = {
            "name": "线网",
            "lines": [
                {"id": "red", "name": "红线", "short": "R", "mode": "metro", "color": "#da1234"},
                {"id": "blue", "name": "蓝线", "short": "B", "mode": "metro", "color": "#1245ef"},
            ],
            "tracks": [],
            "stations": [],
            "labels": [],
            "attribution": "",
        }

    def test_shared_track_uses_travel_order_not_line_indices(self):
        self.drawing["tracks"] = [
            {"points": [[1, 2], [4, 2]], "lines": [1, 0]},
            {"points": [[4, 2], [1, 2]], "lines": [0, 1]},
        ]
        result = render(self.drawing)
        self.assertIn(r"\definecolor{ammLine0}{HTML}{DA1234}", result)
        self.assertIn(r"\definecolor{ammLine1}{HTML}{1245EF}", result)
        # Reversing both the points and the line order keeps blue on top.
        self.assertEqual(commands(result, r"\draw"), [
            r"\draw[ammLine1] (1,-1.92) -- (4,-1.92);",
            r"\draw[ammLine0] (1,-2.08) -- (4,-2.08);",
            r"\draw[ammLine0] (4,-2.08) -- (1,-2.08);",
            r"\draw[ammLine1] (4,-1.92) -- (1,-1.92);",
        ])

    def test_vertical_then_diagonal_offsets_use_each_segments_unit_normal(self):
        self.drawing["tracks"] = [
            {"points": [[0, 0], [0, 2], [0, 2], [3, 6]], "lines": [1, 0]},
        ]
        # Facing down the page, the left lane is to the right of the page.
        # On the 3-4-5 diagonal its offset has components 0.064 and 0.048.
        self.assertEqual(commands(render(self.drawing), r"\draw"), [
            r"\draw[ammLine1] (0.08,0) -- (0.08,-2);",
            r"\draw[ammLine0] (-0.08,0) -- (-0.08,-2);",
            r"\draw[ammLine1] (0.064,-1.952) -- (3.064,-5.952);",
            r"\draw[ammLine0] (-0.064,-2.048) -- (2.936,-6.048);",
        ])

    def test_center_line_then_stations_then_labels(self):
        self.drawing["tracks"] = [
            {"points": [[-1, 0], [2, 0], [2, 3], [4, 5]], "lines": [0]},
        ]
        self.drawing["stations"] = [
            {"id": "大站_#1", "at": [-1, 0], "lines": [0]},
            {"id": "末站", "at": [4, 5], "lines": [0]},
        ]
        self.drawing["labels"] = [
            {"station": "大站_#1", "at": [-1, -0.5], "angle": 0, "anchor": "end", "text": ["西"]},
            {"station": "末站", "at": [4, 6], "angle": -45, "anchor": "middle", "text": ["东"]},
        ]
        result = render(self.drawing)
        self.assertEqual(commands(result, r"\draw"), [
            r"\draw[ammLine0] (-1,0) -- (2,0);",
            r"\draw[ammLine0] (2,0) -- (2,-3);",
            r"\draw[ammLine0] (2,-3) -- (4,-5);",
        ])
        self.assertLess(result.rindex(r"\draw"), result.index(r"\filldraw"))
        self.assertIn("(-1,0) circle", result)
        self.assertIn("(4,-5) circle", result)
        self.assertLess(result.rindex(r"\filldraw"), result.index(r"\node"))
        self.assertNotIn("大站", result)
        self.assertNotIn("末站", result)
        west, east = commands(result, r"\node")
        self.assertIn(r"anchor=base east,rotate=0", west)
        self.assertIn(r"at (-1,0.5) {西};", west)
        self.assertIn(r"anchor=base,rotate=45", east)
        self.assertIn(r"at (4,-6) {东};", east)

    def test_rotated_rows_follow_the_scaled_first_baseline(self):
        self.drawing["labels"] = [
            {"station": "a", "at": [2, 3], "angle": 30, "anchor": "start", "font_scale": 1.2,
             "text": ["城南", "客运站"]},
        ]
        first, second = commands(render(self.drawing), r"\node")
        for row in (first, second):
            self.assertIn("anchor=base west,rotate=-30", row)
            self.assertIn(r"\fontsize{10.8pt}{12.42pt}", row)
        self.assertIn("at (2,-3) {城南};", first)
        self.assertIn("at (1.793,-3.358535) {客运站};", second)

    def test_bilingual_second_row_is_smaller_without_shifting_its_baseline(self):
        self.drawing["labels"] = [
            {"station": "a", "at": [0, 0], "angle": 0, "anchor": "middle",
             "text": ["南站", "South"], "bilingual": True},
        ]
        first, second = commands(render(self.drawing), r"\node")
        self.assertIn(r"\fontsize{9pt}", first)
        self.assertIn(r"\fontsize{6.03pt}", second)
        self.assertIn("at (0,-0.345) {South};", second)

    def test_tex_metacharacters_and_visible_attribution(self):
        self.drawing["labels"] = [
            {"station": "a", "at": [1, 1], "angle": 0, "anchor": "start",
             "text": [r"站\{}%&#_$^~"]},
        ]
        self.drawing["attribution"] = "来源 & 50%\n" + r"\input{abc_#}"
        label, credit = commands(render(self.drawing), r"\node")
        self.assertIn(r"{站\textbackslash{}\{\}\%\&\#\_\$\textasciicircum{}\textasciitilde{}};", label)
        self.assertIn("current bounding box.south west", credit)
        self.assertIn(r"{来源 \& 50\% \textbackslash{}input\{abc\_\#\}};", credit)

    def test_label_text_must_be_rows_not_individual_characters(self):
        for rows in ("东站", [None]):
            with self.subTest(rows=rows):
                self.drawing["labels"] = [
                    {"station": "a", "at": [0, 0], "angle": 0, "anchor": "end", "text": rows},
                ]
                with self.assertRaisesRegex(ValueError, "label text"):
                    render(self.drawing)

    def test_json_to_scoped_fragment(self):
        self.drawing["attribution"] = "资料来源"
        self.drawing["tracks"] = [{"points": [[1, 2], [3, 4]], "lines": [1]}]
        result = subprocess.run(
            [sys.executable, "-B", str(Path(__file__).with_name("tikz_map.py")), "-"],
            input=json.dumps(self.drawing, ensure_ascii=False), encoding="utf-8", capture_output=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        fragment = result.stdout
        self.assertEqual(fragment, render(self.drawing))
        self.assertIn("资料来源", fragment)
        self.assertIn("1 grid cell = 30pt", fragment)
        self.assertIn(r"\usepackage{tikz}", fragment)
        self.assertIn("XeLaTeX", fragment)
        self.assertIn("CJK", fragment)
        self.assertNotIn(r"\documentclass", fragment)
        self.assertNotIn("yscale", fragment)
        self.assertLess(fragment.index(r"\begingroup"), fragment.index(r"\definecolor"))
        self.assertIn(r"\begin{tikzpicture}[x=30pt,y=30pt", fragment)
        self.assertIn("line width=4.8pt,line cap=round", fragment)
        self.assertTrue(fragment.endswith("\\end{tikzpicture}\n\\endgroup\n"))

    def test_untrusted_values_cannot_become_tikz_options(self):
        self.drawing["tracks"] = [{"points": [[0, 0], [0, 1]], "lines": [-1]}]
        with self.assertRaises(ValueError):
            render(self.drawing)
        self.drawing["tracks"][0]["lines"] = [0]
        self.drawing["lines"][0]["color"] = r"#123456}\input{bad}"
        with self.assertRaises(ValueError):
            render(self.drawing)


if __name__ == "__main__":
    unittest.main()
