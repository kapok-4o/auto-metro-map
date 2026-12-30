"""Run python3 -B tools/test_geo_fit.py from the repository root."""

import csv
import json
import math
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


PLAN = """id,name,x,y
A,Origin,0,0
B,East,4,0
C,North,0,4
01,"广场, 西",1,2
E,Edge,2,2
X,Outside,3,3
"""
CONTROLS = """id,lon,lat
C,11.974,48.032
A,12,48
B,12.012,48.016
"""
SQUARE = """id,name,x,y
A,SW,-1,-1
B,SE,1,-1
C,NE,1,1
D,NW,-1,1
M,Middle,0,0
H,Held out,0.5,-0.5
"""
NOISY = """id,lon,lat
A,9.99,59.99
B,10.01,59.99
C,10.01,60.01
D,9.99,60.01
M,10.0005,60.001
"""


class GeoFitTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(dir=".")
        self.addCleanup(folder.cleanup)
        self.plan = Path(folder.name) / "plan.csv"
        self.controls = Path(folder.name) / "controls.csv"
        self.output = Path(folder.name) / "stations.csv"

    def fit(self, plan=PLAN, controls=CONTROLS, limit=0, extra=()):
        self.plan.write_bytes(plan.encode("utf-8-sig"))
        self.controls.write_bytes(controls.encode("utf-8"))
        result = subprocess.run(
            [sys.executable, "-B", "tools/geo_fit.py", self.plan, self.controls,
             "--max-error-m", str(limit), *extra], capture_output=True, encoding="utf-8")
        self.assertEqual(self.plan.read_bytes(), plan.encode("utf-8-sig"))
        self.assertEqual(self.controls.read_bytes(), controls.encode("utf-8"))
        return result

    def rejected(self, reason, **kwargs):
        result = self.fit(**kwargs)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn(reason, result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        self.assertFalse(self.output.exists())
        return result.stderr

    def test_rotated_scaled_sheared_and_translated_plan_imports(self):
        # Shear x by y/2, scale by (.005, .010), rotate (cos=.6, sin=.8)
        # and translate by (12, 48). Hold out 01, E and X from the fit.
        result = self.fit()
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stderr)
        self.assertTrue(report["estimated"])
        self.assertEqual(report["extrapolated"], ["X"])  # In the box, outside the triangle.
        self.assertEqual(set(report["control_residuals_m"]), {"A", "B", "C"})
        self.assertAlmostEqual(report["max_error_m"], 0)

        self.output.write_text(result.stdout, encoding="utf-8")
        details = self.output.with_name("details.csv")
        details.write_text("line,name,color,path,seq,station\n" + "".join(
            f"L,Loop,#ABC123,p,{i},{key}\n" for i, key in enumerate(["A", "B", "C", "01", "E", "X"])
        ), encoding="utf-8")
        imported = subprocess.run(
            [sys.executable, "-B", "tools/csv_import.py", self.output, details, "--name", "Metro"],
            capture_output=True, encoding="utf-8")
        self.assertEqual(imported.returncode, 0, imported.stderr)
        stations = {s["id"]: s for s in json.loads(imported.stdout)["stations"]}
        self.assertEqual(stations["01"]["name"], "广场, 西")
        for key, lon, lat in [("01", 11.990, 48.020), ("E", 11.993, 48.024), ("X", 11.9895, 48.036)]:
            self.assertAlmostEqual(stations[key]["lon"], lon, places=11)
            self.assertAlmostEqual(stations[key]["lat"], lat, places=11)

    def test_noisy_centre_and_independent_holdout_error(self):
        result = self.fit(SQUARE, NOISY, 92, ["-o", self.output])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "")
        report = json.loads(result.stderr)
        with self.output.open(encoding="utf-8", newline="") as table:
            rows = {row["id"]: row for row in csv.DictReader(table)}
        # The centre adds no slope. Its noise shifts both intercepts by 1/5
        # of (.0005, .001) degrees, or (5.566, 22.1148) metres at 60 N.
        self.assertEqual(report["extrapolated"], [])
        residuals = report["control_residuals_m"]
        self.assertEqual(set(residuals), set("ABCDM"))
        for key in "ABCD":
            self.assertAlmostEqual(residuals[key], 22.80448936, places=6)
        self.assertAlmostEqual(residuals["M"], 91.21795745, places=6)
        self.assertEqual(report["max_error_m"], residuals["M"])
        self.assertAlmostEqual(float(rows["M"]["lon"]), 10.0001)
        self.assertAlmostEqual(float(rows["M"]["lat"]), 60.0002)
        east = (float(rows["H"]["lon"]) - 10.005) * 55660
        north = (float(rows["H"]["lat"]) - 59.995) * 110574
        self.assertAlmostEqual(east, 5.566)
        self.assertAlmostEqual(north, 22.1148)
        self.assertAlmostEqual(math.hypot(east, north), 22.80448936, places=6)

    def test_error_limit_is_inclusive_and_checked_before_writing(self):
        for extra in ([], ["--output", self.output]):
            error = self.rejected("--max-error-m", plan=SQUARE, controls=NOISY, limit=91, extra=extra)
            report = json.loads(error.splitlines()[0])
            self.assertAlmostEqual(report["max_error_m"], 91.21795745, places=6)
        # A latitude-only offset leaves 4/5 * .0001 * 110574 = 8.84592 m.
        north = NOISY.replace("10.0005,60.001", "10,60.0001")
        result = self.fit(SQUARE, north, 8.84592)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stderr)["max_error_m"], 8.84592)
        self.rejected("exceeds", plan=SQUARE, controls=north, limit=8.84591999)

    def test_large_drawing_origin_and_reflected_axis(self):
        # Decimal offsets smaller than a float step at this origin.
        plan = """id,name,x,y
A,West,1000000000000000,9
B,East,1000000000000000.04,9
C,South,1000000000000000,9.04
H,Halfway,1000000000000000.02,9.02
"""
        controls = "id,lon,lat\nB,180,85\nC,178,83\nA,178,85\n"
        result = self.fit(plan, controls)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stderr)["extrapolated"], [])
        rows = list(csv.DictReader(result.stdout.splitlines()))
        self.assertEqual([row["id"] for row in rows], list("ABCH"))
        self.assertEqual((float(rows[-1]["lon"]), float(rows[-1]["lat"])), (179, 84))

    def test_rejects_degenerate_and_nearly_collinear_controls(self):
        self.rejected("at least three", controls=CONTROLS.rsplit("B,", 1)[0])
        for x, y in [("0", "0"), ("8", "0"), ("8", "1e-10")]:
            with self.subTest(x=x, y=y):
                self.rejected("collinear", plan=PLAN.replace("North,0,4", f"North,{x},{y}"))
        diagonal = PLAN.replace("East,4,0", "East,4,4").replace("North,0,4", "North,8,8.000000001")
        self.rejected("collinear", plan=diagonal)
        self.rejected("degenerate", controls="id,lon,lat\nA,0,0\nB,0.1,0.2\nC,0.2,0.4\n")

    def test_control_and_prediction_bounds(self):
        for lon, lat, reason in [
            ("181", "48", "bounds"), ("12", "86", "local projection"),
            ("9", "48", "local projection"), ("12", "51", "local projection"),
        ]:
            with self.subTest(lon=lon, lat=lat):
                self.rejected(reason, controls=CONTROLS.replace("12,48", f"{lon},{lat}"))
        self.rejected("antimeridian", controls="id,lon,lat\nA,179,0\nB,-179,0\nC,179,1\n")
        for coord, reason in [("700,0", "local projection"), ("0,99999", "bounds")]:
            with self.subTest(coord=coord):
                self.rejected(reason, plan=PLAN + f"Z,Far,{coord}\n", extra=["-o", self.output])

    def test_bad_input_and_limits(self):
        for row, reason in [
            ("A,Again,0,0", "duplicate"), (",No ID,0,0", "empty id"), ("Z,Short,1", "columns"),
            ("Z,Bad,NaN,0", "x"), ("Z,Bad,0,-inf", "y"), ("Z,Bad,1_0,4", "x"),
        ]:
            with self.subTest(row=row):
                error = self.rejected(reason, plan=PLAN + row + "\n")
                self.assertIn("plan.csv:8", error)
        self.rejected("header", plan=PLAN.replace("x,y", "lon,lat"))
        self.rejected("header", controls=CONTROLS.replace("lon,lat", "lat,lon"))
        self.rejected("duplicate", controls=CONTROLS + "A,12,48\n")
        self.rejected("unknown", controls=CONTROLS + "Z,12,48\n")
        self.rejected("lon", controls=CONTROLS.replace("11.974", "NaN"))
        for limit in ("nan", "inf", "-1"):
            with self.subTest(limit=limit):
                self.rejected("--max-error-m", limit=limit)

    def test_never_overwrites_an_input(self):
        for path in (self.plan, self.controls):
            with self.subTest(path=path):
                self.rejected("exists", extra=["-o", path])


if __name__ == "__main__":
    unittest.main()
