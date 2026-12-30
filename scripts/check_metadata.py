"""Generate or inspect a neutral drawing. Run check on the DXF and CAD-saved DWG."""
import argparse
from pathlib import Path


def generate(path):
    import ezdxf

    if path.exists():
        raise FileExistsError(path)
    doc = ezdxf.new("R2000")
    doc.appids.add("DEMO_ALPHA")
    doc.appids.add("DEMO_BETA")
    point = doc.modelspace().add_point((1, 2, 3))
    line = doc.modelspace().add_line((1, 2, 3), (3, 5, 6))
    point.set_xdata("DEMO_ALPHA", [
        (1000, "abc"), (1000, "def"), (1002, "{"), (1070, -2),
        (1071, 65536), (1005, line.dxf.handle), (1010, (1, 2, 3)),
        (1040, 1.25), (1004, b"abc"), (1002, "}"),
    ])
    point.set_xdata("DEMO_BETA", [(1000, "Other")])
    root = doc.rootdict.add_new_dict("DESIGN").add_new_dict("PARTS")
    for d in (root, point.new_extension_dict()):
        d.add_xrecord("info").extend([
            (1, "Text"), (1, "More"), (70, 22), (90, 65536),
            (40, 1.5), (10, (4, 5, 6)), (310, b"abc"), (330, line.dxf.handle),
        ])
    doc.saveas(path)


def check(path):
    import rconcretedwg as cad

    doc = cad.read(path, metadata=True)
    data = doc.metadata
    point, = doc.entities("POINT")
    line, = doc.entities("LINE")
    assert list(point["position"]) == [1, 2, 3]
    x = dict(data["xdata"][point["handle"]])
    assert x["DEMO_BETA"] == [(1000, "Other")]
    tags = x["DEMO_ALPHA"]
    assert tags[:6] == [(1000, "abc"), (1000, "def"), (1002, "{"),
                        (1070, -2), (1071, 65536), (1005, line["handle"])]
    assert tags[6][0] == 1010 and list(tags[6][1]) == [1, 2, 3]
    assert tags[7:] == [(1040, 1.25), (1004, b"abc"), (1002, "}")]

    def entry(owner, key):
        return dict(data["dictionaries"][owner]["entries"])[key]

    root = entry(entry(data["root"], "DESIGN"), "PARTS")
    ext = data["extensions"][point["handle"]]
    for owner in (root, ext):
        tags = data["records"][entry(owner, "info")]["tags"]
        assert tags[:5] == [(1, "Text"), (1, "More"), (70, 22), (90, 65536), (40, 1.5)]
        assert tags[5][0] == 10 and list(tags[5][1]) == [4, 5, 6]
        assert tags[6:] == [(310, b"abc"), (330, line["handle"])]
    print(path, doc.version, "OK")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("generate", "check"))
    parser.add_argument("paths", nargs="+", type=Path)
    args = parser.parse_args()
    for file in args.paths:
        (generate if args.action == "generate" else check)(file)
