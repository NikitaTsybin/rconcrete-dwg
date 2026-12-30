from pathlib import Path
import unittest

import rconcretedwg as cad


class DxfImport(unittest.TestCase):
    def test_file_and_bytes(self):
        path = Path(__file__).resolve().parents[2] / "tests" / "data" / "insert.dxf"
        for d in (cad.read(path, metadata=True), cad.read_bytes(path.read_bytes())):
            self.assertEqual(d.encoding_source, "ValidUtf8")
            self.assertFalse(d.used_fallback)
            self.assertEqual(d.skipped_features, {})
            self.assertEqual(d.diagnostics[0]["kind"], "RecoveredVertexCount")
            a = {v["handle"]: v for v in d.attributes}
            self.assertEqual(len(a), 5)
            self.assertEqual(a[0x21]["text"], "Шифр")
            self.assertEqual(a[0x21]["owner_handle"], 0x20)
            self.assertTrue(a[0x22]["invisible"])
            self.assertEqual(a[0x11]["prompt"], "Номер")
            texts = {v["source_handle"]: v for v in d.modelspace() if v["kind"] == "TEXT"}
            self.assertEqual(set(texts), {0x12, 0x21})
            self.assertEqual(texts[0x21]["color_index"], 4)
            self.assertEqual(texts[0x21]["transform"][0][3], 0)
        with self.assertRaises(cad.DwgError):
            cad.read(path, strict_vertex_count=True)

    def test_encoding_and_loss(self):
        raw = "0\nSECTION\n2\nENTITIES\n0\nSPLINE\n5\nF\n8\nОси\n0\nENDSEC\n0\nEOF\n".encode("cp1251")
        d = cad.read_bytes(raw, fallback_encoding="windows-1251")
        self.assertTrue(d.used_fallback)
        issue = d.diagnostics[0]
        self.assertEqual(issue["layer"], "Оси")
        self.assertEqual(issue["space"], "model")
        self.assertEqual(issue["handle"], 15)
        self.assertEqual(issue["severity"], "DataLoss")
        self.assertEqual(cad.read_bytes(raw, encoding="cp1251").encoding_source, "Forced")
        with self.assertRaises(cad.DwgError):
            cad.read_bytes(raw, encoding="utf-8")
        with self.assertRaises(ValueError):
            cad.read_bytes(raw, encoding="unknown")
