import os
from pathlib import Path
import unittest
import rconcretedwg as dwg


class Annotations(unittest.TestCase):
    def test_bad_data(self):
        with self.assertRaises(dwg.DwgError):
            dwg.inspect_annotations(b"AC1032")

    @unittest.skipUnless(os.getenv("DWG_READER_FIXTURES"), "public fixtures")
    def test_public_examples(self):
        directory = Path(os.environ["DWG_READER_FIXTURES"])
        for suffix in ["_2000", "-2007", "-2010", "-2013", "-2018"]:
            data = (directory / f"example{suffix}.dwg").read_bytes()
            r = dwg.inspect_annotations(data)
            self.assertEqual(len(r["dimensions"]), 10)
            self.assertEqual(len(r["attributes"]), 5)
            self.assertEqual(r["dimensions"][0x37E]["kind"], "aligned")
            label = next(x for x in r["labels"] if x["source_handle"] == 0x192)
            self.assertAlmostEqual(label["insertion"][0], 3352.919670555355)
            self.assertEqual(label["insert_path"][-1], 0x190)
            self.assertIsNone(r["diagnostics"]["hatch_issues"])

    @unittest.skipUnless(os.getenv("DWG_BACKGROUND_FIXTURE"), "private KR2.2")
    def test_kr22(self):
        data = Path(os.environ["DWG_BACKGROUND_FIXTURE"]).read_bytes()
        r = dwg.inspect_annotations(data, check_hatches=True)
        self.assertEqual(len(r["dimensions"]), 456)
        self.assertEqual(len(r["classes"]), 17)
        self.assertEqual(len(r["dimstyles"]), 43)
        self.assertEqual(r["header_dimlfac"], 1.)
        self.assertEqual(r["dimstyles"][0x2FA4]["dimlfac"], 304.8)
        self.assertEqual(r["classes"][0x202]["dxf_name"], "ARC_DIMENSION")
        self.assertEqual(r["dimensions"][0x3C74]["kind"], "arc_length")
        self.assertEqual(r["dimensions"][0x34B5]["overrides"][3], "R<>")
        for d in r["dimensions"].values():
            self.assertNotIn(144, d["overrides"])
            self.assertEqual(d["dimlfac"], 304.8)
        self.assertEqual(r["diagnostics"]["types"][0x1F5], ("MATERIAL", "ClassObject"))
        self.assertEqual(len(r["attributes"]), 0)
        self.assertEqual(len(r["labels"]), 456)
        diagnostics = r["diagnostics"]
        self.assertEqual(diagnostics["hatch_issues"], {})
        self.assertEqual(len(diagnostics["records"]), 2024)
        self.assertEqual(diagnostics["types"][0x22], ("VIEWPORT", "View"))
        self.assertEqual(sum(kind == 0x22 for _, kind, _ in diagnostics["records"]), 22)
        self.assertEqual(len(diagnostics["missing_blocks"]), 0)
        self.assertEqual(r["diagnostics"]["placed_count"], 16455)
        self.assertEqual(r["dimensions"][0x2E0B]["user_text"], "д.ш. 50")
        self.assertAlmostEqual(r["dimensions"][0x2FA5]["projected_length"], 2850.)
        self.assertAlmostEqual(r["dimensions"][0x2FA5]["measurement"], 868680., delta=1e-5)
        self.assertEqual(len(dwg.read_bytes(data).modelspace()), 11328)
