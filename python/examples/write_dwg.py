"""Create a new DWG and read it back. Run with an optional output path."""
import sys
from pathlib import Path

import rconcretedwg as rdwg


def make_plan():
    drawing = rdwg.Writer()
    drawing.add_polyline(
        [(0, 0), (6000, 0), (6000, 4000), (0, 4000)],
        closed=True, layer="Плита", color=3, elevation=3000,
    )
    # Two semicircles form a circular opening, radius 500 mm.
    drawing.add_polyline(
        [(2500, 2000), (3500, 2000)],
        closed=True, bulges=[1, 1], layer="Отверстия", color=1, elevation=3000,
    )
    # An open path with a straight segment and a clockwise arc.
    drawing.add_polyline(
        [(0, 500), (2000, 500), (4000, 500)],
        bulges=[0, -0.25], layer="Оси", color=5,
    )
    return drawing


if __name__ == "__main__":
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("План.dwg")
    if path.exists():
        sys.exit(f"File already exists: {path}")
    make_plan().write(path)
    doc = rdwg.read(path)
    print(path, doc.version, doc.millimeters_per_unit)
    for item in doc.polyline_contours():
        print(item["layer"], item["closed"], [s["kind"] for s in item["segments"]])
