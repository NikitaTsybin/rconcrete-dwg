import tempfile
import unittest
from pathlib import Path

import rconcretedwg as cad


class DocumentTests(unittest.TestCase):
    def test_roundtrip(self):
        w = cad.Writer()
        symbol = w.begin_block("Знак", [1, 0])
        w.add_line([1, 0], [3, 0])
        line = w.last_id
        w.end_block()
        instance = w.add_insert(symbol, [2, 4], rotation=0.5, scale=[2, 3, 1])
        point = w.add_point([1, 2, 3])
        for app in ("ALPHA", "BETA"):
            w.register_app(app)
            w.set_xdata(point, app, [(1000, "один"), (1000, "два"), (1005, instance)])
        d = w.ensure_dictionary(["CAT", "REV"])
        ext = w.ensure_dictionary([], owner=instance)
        w.put_xrecord(d, "id", [(330, line), (310, b"abc")])
        w.put_xrecord(ext, "id", [(90, -22)])
        for src in ("dwg", "dxf"):
            data, ids = w.write_with_map(src)
            self.assertIsNone(cad.read_bytes(data).metadata)
            doc = cad.read_bytes(data, metadata=True)
            self.assertEqual(len(doc.entities("POINT")), 1)
            for dst in ("dwg", "dxf"):
                self.assertEqual(doc.preflight(dst), [])
                raw, mapping = doc.write_with_map(dst)
                meta = cad.read_bytes(raw, metadata=True).metadata
                labels = meta["xdata"][mapping[ids[point]]]
                self.assertEqual([x[0] for x in labels], ["ALPHA", "BETA"])
                self.assertEqual(labels[1][1][-1], (1005, mapping[ids[instance]]))
                for directory, expected in ((d, [(330, mapping[ids[line]]), (310, b"abc")]),
                                            (ext, [(90, -22)])):
                    record = dict(meta["dictionaries"][mapping[ids[directory]]]["entries"])["id"]
                    self.assertEqual(meta["records"][record]["tags"], expected)

    def test_bad_reference_never_creates_destination(self):
        w = cad.Writer()
        p = w.add_point([0, 0])
        w.register_app("LAB")
        w.set_xdata(p, "LAB", [(1005, 987654)])
        with tempfile.TemporaryDirectory() as directory:
            for fmt in ("dwg", "dxf"):
                path = Path(directory) / ("bad." + fmt)
                with self.assertRaises(cad.DwgError):
                    w.write(path)
                self.assertFalse(path.exists())

    def test_handles_and_cyrillic_names(self):
        w = cad.Writer()
        p = w.add_point([1, 2, 3])
        self.assertEqual(w.register_app("Метка"), w.register_app("МЕТКА"))
        w.set_xdata(p, "метка", [(1005, p)])
        root = w.ensure_dictionary(["Набор"])
        self.assertEqual(w.ensure_dictionary(["НАБОР"]), root)
        tags = [(320, p), (329, 0xCAFE), (330, p), (1, "BEEF")]
        rec = w.put_xrecord(root, "Ключ", tags)
        with self.assertRaises(cad.DwgError):
            w.put_xrecord(root, "КЛЮЧ", [(90, 1)])
        for fmt in ("dwg", "dxf"):
            data, ids = w.write_with_map(fmt)
            doc = cad.read_bytes(data, metadata=True)
            self.assertNotEqual(p, ids[p])
            self.assertEqual(doc.metadata["records"][ids[rec]]["tags"],
                             [(320, p), (329, 0xCAFE), (330, ids[p]), (1, "BEEF")])
            self.assertEqual(doc.metadata["xdata"][ids[p]], [("Метка", [(1005, ids[p])])])

    def test_r2000_uses_header_page_for_names(self):
        # The same TV bytes are interpreted in two code pages. The XDATA
        # and XRECORD payloads keep their own page even if the header changes.
        for source, expected, supported in [("Cafй", "Café", False), ("Ђ", "€", True)]:
            w = cad.Writer()
            p = w.add_point([1, 2])
            w.register_app(source)
            w.set_xdata(p, source, [(1000, "Текст")])
            sub = w.ensure_dictionary(["SET", source])
            w.put_xrecord(sub, source, [(1, "Строка")])
            raw, ids = w.write_with_map("dwg")
            buf = bytearray(raw)
            self.assertEqual(buf[19:21], b"\x1d\0")
            self.assertEqual(int.from_bytes(buf[21:25], "little"), 6)
            buf[19] = 30
            crc = 0
            for b in buf[:79]:
                crc ^= b
                for _ in range(8):
                    crc = (crc >> 1) ^ (0xA001 if crc & 1 else 0)
            buf[79:81] = (crc ^ 0x8461).to_bytes(2, "little")

            def verify(doc, handle, name):
                m = doc.metadata
                self.assertEqual(m["xdata"][handle], [(name, [(1000, "Текст")])])
                owner = m["root"]
                for key in ("SET", name, name):
                    owner = dict(m["dictionaries"][owner]["entries"])[key]
                self.assertEqual(m["records"][owner]["tags"], [(1, "Строка")])

            verify(cad.read_bytes(raw, metadata=True), ids[p], source)
            doc = cad.read_bytes(bytes(buf), metadata=True)
            verify(doc, ids[p], expected)
            for fmt in ("dwg", "dxf"):
                if supported:
                    self.assertEqual(doc.preflight(fmt), [])
                    out, mapping = doc.write_with_map(fmt)
                    verify(cad.read_bytes(out, metadata=True), mapping[ids[p]], expected)
                else:
                    self.assertIn("Windows-1251", " ".join(doc.preflight(fmt)))
                    with self.assertRaisesRegex(cad.DwgError, "Windows-1251"):
                        doc.write_with_map(fmt)

    def test_unsafe_export_has_diagnostic(self):
        prefix = (b"0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n"
                  b"0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\nBEEF\n10\n1\n20\n2\n"
                  b"0\nENDSEC\n0\nSECTION\n2\nOBJECTS\n0\nDICTIONARY\n5\n10\n330\n0\n")
        for extra, token in [(b"1001\nLAB\n1000\nvalue\n", "XDATA"),
                             (b"0\nXRECORD\n5\n11\n330\n10\n100\nAcDbXrecord\n280\n1\n", "XRECORD")]:
            doc = cad.read_bytes(prefix + extra + b"0\nENDSEC\n0\nEOF\n", metadata=True)
            for fmt in ("dwg", "dxf"):
                self.assertIn(token, " ".join(doc.preflight(fmt)))
                with self.assertRaises(cad.DwgError):
                    doc.write_with_map(fmt)

    def test_lineweight(self):
        source = (b"0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n"
                  b"0\nSECTION\n2\nENTITIES\n0\nLINE\n10\n0\n20\n0\n11\n5\n21\n1\n"
                  b"370\n50\n48\n2.5\n0\nENDSEC\n0\nEOF\n")
        d = cad.read_bytes(source, metadata=True)
        for fmt in ("dwg", "dxf"):
            raw, _ = d.write_with_map(fmt)
            line = cad.read_bytes(raw).entities("LINE")[0]
            self.assertEqual((line["lineweight"], line["linetype_scale"]), (11, 2.5))
