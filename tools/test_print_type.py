import io
import json
import subprocess
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent.parent))
from tools import print_type


BILINGUAL = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="-30 -20 144 72" font-size="10">
  <g id="labels" xml:space="preserve">
    <text font-size="12" transform="rotate(-45 10 20)">
      <tspan x="10" y="20" textLength="24" lengthAdjust="spacingAndGlyphs">西湾</tspan>
      <tspan x="10" y="33.8" font-size="8.04">West &amp; Bay</tspan>
    </text>
  </g>
  <g id="legend"><text font-size="2">Key</text></g>
</svg>"""


def sample(content, view_box="0 0 72 72"):
    return (f'<svg viewBox="{view_box}" width="800" height="600" font-size="10">'
            f'<g id="labels">{content}</g></svg>')


class PrintTypeTests(unittest.TestCase):
    def test_only_second_line_is_too_small_on_landscape_paper(self):
        # The printable height is 25.4 mm for 72 units, so each unit is 1 pt.
        result = subprocess.run(
            [sys.executable, "-B", "tools/print_type.py", "-", "--width-mm", "96.2",
             "--height-mm", "45.4", "--margin-mm", "10", "--min-pt", "9", "--json"],
            input=BILINGUAL, text=True, capture_output=True,
        )
        self.assertEqual(result.returncode, 1)
        report = json.loads(result.stdout)
        rows = report["rows"]
        self.assertEqual([(r["text"], r["line"], r["pt"]) for r in rows],
                         [("西湾", 1, 12), ("West & Bay", 2, 8.04)])
        self.assertEqual(report["below_min"], [rows[1]])

    def test_portrait_fits_width_and_accepts_exact_minimum(self):
        # After swapping the sheet axes, 144 units fit into 25.4 mm.
        report = print_type.check(BILINGUAL, 45.4, 96.2, 10, 6)
        self.assertEqual([row["pt"] for row in report["rows"]], [6, 4.02])
        self.assertEqual(report["below_min"], [report["rows"][1]])

    def test_root_group_text_and_tspan_sizes_in_drawing_order(self):
        svg = sample("""
          <text>A</text>
          <g font-size="11" transform="translate(1,2) rotate(90)">
            <text><tspan>North</tspan><tspan>End</tspan></text>
            <text font-size="12"><tspan>B</tspan><tspan font-size="7">B2</tspan></text>
            <text>C</text>
          </g>
          <text>D</text>""", "-0.5, -5, 72, 72")
        report = print_type.check(svg, 25.4, 25.4, 0, 10)
        self.assertEqual(
            [(r["label"], r["line"], r["text"], r["pt"]) for r in report["rows"]],
            [(1, 1, "A", 10), (2, 1, "North", 11), (2, 2, "End", 11),
             (3, 1, "B", 12), (3, 2, "B2", 7), (4, 1, "C", 11), (5, 1, "D", 10)],
        )
        self.assertEqual([r["text"] for r in report["below_min"]], ["B2"])

    def test_ancestor_above_labels_and_unrelated_transforms(self):
        svg = """<svg viewBox="0 0 72 72" font-size="9">
          <g transform="scale(2)"><text font-size="1">River</text></g>
          <g font-size="14"><g id="labels"><text>West</text></g></g>
        </svg>"""
        report = print_type.check(svg, 25.4, 25.4, 0, 14)
        self.assertEqual([r["pt"] for r in report["rows"]], [14])
        self.assertEqual(report["below_min"], [])

    def test_compare_before_rounding_to_two_decimals(self):
        # 72 pt / 180 units gives 0.4 pt per unit. Both display as 8.00 pt.
        svg = sample('<text font-size="19.99">Near</text><text font-size="20">Exact</text>',
                     "0 0 180 72")
        report = print_type.check(svg, 25.4, 25.4, 0, 8)
        self.assertEqual([r["pt"] for r in report["rows"]], [7.996, 8])
        self.assertEqual(report["below_min"], [report["rows"][0]])
        output = io.StringIO()
        with redirect_stdout(output):
            print_type.print_table(report)
        self.assertEqual(output.getvalue().count("8.00"), 2)
        self.assertIn("7.996", output.getvalue())

    def test_file_input_and_clear_exit_status(self):
        output = io.StringIO()
        with patch.object(Path, "read_text", return_value=sample("<text>East</text>")):
            with redirect_stdout(output):
                status = print_type.main(["map.svg", "--width-mm", "25.4", "--height-mm",
                                          "25.4", "--min-pt", "10"])
        self.assertEqual(status, 0)
        self.assertIn("10.00\tEast", output.getvalue())
        self.assertIn("Below 10 pt (0)", output.getvalue())

    def test_bad_paper_margin_or_threshold(self):
        for args in [(0, 20, 0, 8), (20, -1, 0, 8), ("inf", 20, 0, 8),
                     (20, "nan", 0, 8), (20, 20, -1, 8), (20, 20, "inf", 8),
                     (20, 40, 10, 8), (40, 20, 11, 8), (20, 20, 0, 0),
                     (20, 20, 0, "nan"), (20, 20, 0, "1e-400")]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                print_type.check(BILINGUAL, *args)

    def test_bad_view_box_and_font_sizes(self):
        for box in ["", "0 0 1", "0 0 1 2 3", "0 0 -1 2", "0 0 1 0", "NaN 0 2 1", "0 0 2 Inf"]:
            with self.subTest(box=box), self.assertRaisesRegex(ValueError, "viewBox"):
                print_type.check(sample("<text>A</text>", box), 100, 100, 5, 8)
        for size in ["0", "-1", "inf", "nan", "9pt", ""]:
            svg = sample(f'<text><tspan font-size="{size}">A</tspan></text>')
            with self.subTest(size=size), self.assertRaisesRegex(ValueError, "font-size"):
                print_type.check(svg, 100, 100, 5, 8)

    def test_reject_size_changing_transforms_anywhere_on_label_path(self):
        for tag, transform in [("svg", "scale(2)"), ("g", "matrix(1 0 0 2 0 0)"),
                               ("text", "rotate(45) scale(.5)"), ("tspan", "skewY(10)")]:
            svg = sample("<text><tspan>A</tspan></text>")
            svg = svg.replace(f"<{tag}", f'<{tag} transform="{transform}"', 1)
            with self.subTest(tag=tag), self.assertRaisesRegex(ValueError, "transform"):
                print_type.check(svg, 100, 100, 5, 8)

    def test_invalid_input_gives_cli_error_instead_of_a_clean_report(self):
        for svg in ["<svg>", '<svg viewBox="0 0 20 20"/>',
                    sample('<text style="transform: scale(0.5)">A</text>'),
                    '<svg viewBox="0 0 20 20"><g id="labels"><text>A</text></g></svg>']:
            errors, output = io.StringIO(), io.StringIO()
            with self.subTest(svg=svg), patch("sys.stdin", io.StringIO(svg)):
                with redirect_stderr(errors), redirect_stdout(output), self.assertRaises(SystemExit) as exit:
                    print_type.main(["-", "--width-mm", "100", "--height-mm", "100", "--min-pt", "8"])
                self.assertEqual(exit.exception.code, 2)
                self.assertIn("error:", errors.getvalue())
                self.assertEqual(output.getvalue(), "")


if __name__ == "__main__":
    unittest.main()
