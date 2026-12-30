"""Run against the installed 0.4 wheel, without AutoCAD or private fixtures."""
import math
from importlib.metadata import version
from pathlib import Path
import tempfile
import unittest

import rconcretedwg as cad


class CadWriter(unittest.TestCase):
    def test_dxf_visibility_and_layouts(self):
        def line(identifier, tags):
            return f"0\nLINE\n5\n{identifier}\n{tags}10\n1\n20\n2\n11\n3\n21\n4\n"

        data = (
            "0\nSECTION\n2\nENTITIES\n"
            + line("A", "67\n0\n410\nSheet A\n")
            + line("B", "67\n1\n410\nModel\n")
            + line("C", "410\nМодель\n62\n-5\n")
            + line("D", "410\n МОДЕЛЬ \n")
            + "0\nENDSEC\n0\nEOF\n"
        ).encode("utf-8-sig")
        drawing = cad.read_bytes(data)
        entities = {e["handle"]: e for e in drawing.entities("LINE")}
        self.assertEqual(len(entities), 4)
        self.assertEqual(entities[0xC]["color_index"], 5)
        self.assertTrue(entities[0xC]["invisible"])
        self.assertEqual({e["source_handle"] for e in drawing.modelspace()}, {0xA, 0xD})

    def test_bytes_and_path(self):
        self.assertEqual(cad.__version__, version("rconcretedwg"))
        w = cad.Writer()
        w.add_line([1, 2], [3, 4, 5])
        w.add_circle((2, 5), 1.5)
        w.add_arc((0, 0), 2, 0, math.pi)
        w.add_text_style("Текст", "isocpeur.ttf", width_factor=0.85)
        w.add_mtext((3, 4), 2.5, "Пример", style="текст", exact=True, spacing=1.2)
        with tempfile.TemporaryDirectory() as folder:
            for fmt in ("DWG", "DXF"):
                data = w.to_bytes(format=fmt)
                self.assertEqual(data.startswith(b"AC1015"), fmt=="DWG")
                path = Path(folder) / ("план." + fmt)
                w.write(path)
                self.assertEqual(path.read_bytes(), data)
                with self.assertRaises(FileExistsError):
                    w.write(path)
                for d in (cad.read(path), cad.read_bytes(data)):
                    self.assertEqual(list(d.entities("LINE")[0]["end"]), [3.,4.,5.])
                    self.assertEqual(d.entities("CIRCLE")[0]["radius"], 1.5)
                    self.assertEqual(len(d.entities("ARC")), 1)
                    self.assertEqual(d.entities("MTEXT")[0]["text"], "Пример")
                    self.assertAlmostEqual(d.entities("MTEXT")[0]["line_spacing_factor"], 1.2)
                    self.assertGreater(d.entities("MTEXT")[0]["style_handle"], 0)

    def test_dimensions_and_hatches(self):
        w = cad.Writer()
        w.add_text_style("A", "isocpeur.ttf", family="ISOCPEUR", flags=52258)
        w.add_dim_style("Размеры", "A", variables={140: 3.5, 271: 0, 173: True},
                        arrows=[None, None, "_Oblique", "_Open30"])
        w.add_linear_dimension((0,0), (12,4), (12,-5), style="Размеры")
        w.add_aligned_dimension((0,0), (3,4), (1,5), text_position=(3,6))
        w.add_radius_dimension((0,0), (6,0))
        w.add_angular_dimension((0,0), (8,0), (0,8), (3,4))
        outline = [(0,0), (10,0), (10,10), (0,10)]
        w.add_hatch(outline, holes=[[(2,2),(2,3),(3,3),(3,2)]])
        w.add_hatch(outline, pattern="Grid", lines=[(0.0, (0,0), (0,2), [])])
        data = w.to_bytes()
        doc = cad.inspect_annotations(data, check_hatches=True)
        dims = {v["kind"]:v for v in doc["dimensions"].values()}
        for key, value in [("linear",12),("aligned",5),("radius",6),("angular3",math.pi/2)]:
            self.assertAlmostEqual(dims[key]["measurement"], value)
        style = doc["dimstyles"][dims["linear"]["style_handle"]]
        self.assertEqual(style["name"], "Размеры")
        self.assertEqual(style["variables"][140], 3.5)
        self.assertEqual(len(cad.read_bytes(data).entities("HATCH")), 2)
        self.assertEqual(doc["diagnostics"]["hatch_issues"], {})
        dx = w.to_bytes(format="dxf").decode("cp1251").splitlines()
        self.assertEqual(dx.count("DIMENSION"), 4)
        self.assertEqual(dx.count("HATCH"), 2)
        self.assertIn("Размеры", dx)

    def test_failed_calls_leave_the_drawing_intact(self):
        w = cad.Writer()
        w.add_polyline([(0,0), (1,1)])
        old = w.to_bytes()
        for bad in (lambda: w.add_circle((0,), 5),
                    lambda: w.add_dim_style("Bad",variables={999:1}),
                    lambda: w.add_hatch([(0,0),(0,1),(1,0)],pattern="Grid"),
                    lambda: w.add_mtext((0,0), 1, "X", style="NoSuchStyle"),
                    lambda: w.to_bytes(format="pdf")):
            with self.assertRaises(cad.DwgError):
                bad()
        self.assertEqual(w.to_bytes(), old)
