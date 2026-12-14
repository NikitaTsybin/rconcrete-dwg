import tempfile
import unittest
from pathlib import Path

import rconcretedwg as rdwg


class WriterTests(unittest.TestCase):
    def test_roundtrip(self):
        w = rdwg.Writer()
        w.add_polyline([(0, 0), (10, 0), (10, 20)], layer="Стены",
                       closed=True, color=3, elevation=-50, bulges=[0, -1, 0])
        raw = w.to_bytes()
        self.assertEqual(raw[:6], b"AC1015")
        doc = rdwg.read_bytes(raw)
        self.assertEqual(doc.millimeters_per_unit, 1)
        self.assertEqual(next(l["color_index"] for l in doc.layers.values()
                              if l["name"] == "Стены"), 3)
        contour, = doc.polyline_contours(layer="Стены", closed_only=True)
        self.assertEqual(list(contour["vertices"][0]), [0, 0, -50])
        self.assertEqual([s["kind"] for s in contour["segments"]], ["LINE", "ARC", "LINE"])
        self.assertAlmostEqual(contour["segments"][1]["radius"], 10)
        self.assertLess(contour["segments"][1]["sweep"], 0)

    def test_no_overwrite(self):
        w = rdwg.Writer()
        w.add_polyline([(0, 0), (2, 3)])
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "проверка.dwg"
            w.write(path)
            original = path.read_bytes()
            self.assertEqual(original, w.to_bytes())
            w.add_polyline([(2, 3), (4, 8)])
            with self.assertRaises(FileExistsError):
                w.write(path)
            self.assertEqual(path.read_bytes(), original)
            self.assertEqual(len(rdwg.read(path).polyline_contours()), 1)

    def test_rejects_invalid_geometry(self):
        w = rdwg.Writer()
        for points, opts in [
            ([(0, 0)], {}), ([(0, 0), (0, 0)], {}),
            ([(0, 0), (float("nan"), 1)], {}),
            ([(0, 0), (1, 1)], {"bulges": [1, 1]}),
            ([(0, 0), (1, 1)], {"layer": "a/b"}),
        ]:
            with self.assertRaises(rdwg.DwgError):
                w.add_polyline(points, **opts)
        with self.assertRaises(rdwg.DwgError):
            w.to_bytes()

    def test_bad_exchange_does_not_create_file(self):
        with tempfile.TemporaryDirectory() as d:
            source = Path(d) / "input.dxf"
            dest = source.with_suffix(".dwg")
            source.write_bytes(b"0\nEOF\n")
            with self.assertRaises(rdwg.DwgError):
                rdwg.write_from_dxf(source, dest)
            self.assertFalse(dest.exists())
