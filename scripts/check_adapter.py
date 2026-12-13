"""Lightweight compile/tests of the actual application DWG adapter.
Extracts the actual serialized DTOs and Curve/Color enums from application
sources, without GUI/rendering dependencies. Does not validate app.rs or UI.
Generated Cargo project stays under target. No model types are hand-mirrored.
"""
from pathlib import Path
import argparse
import subprocess

reader = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("--wasm", action="store_true")
parser.add_argument("--ignored", action="store_true")
parser.add_argument("--fem", type=Path, required=True, help="Path to a checkout of rconcrete-fem")
args = parser.parse_args()
repo = args.fem.resolve()
out = reader / "target/dwg-adapter-check"
(out / "src").mkdir(parents=True, exist_ok=True)
source = (repo / "src/plan_trace/import.rs").read_text(encoding="utf-8")
dto = source[:source.index("impl Drawing {")]
bounds = source.index("    pub fn bounds(", source.index("impl Drawing {"))
dto += "impl Drawing {\n" + source[bounds:source.index("\n}", bounds)+2]
underlay = (repo / "src/plan_trace/underlay.rs").read_text(encoding="utf-8")
underlay = underlay[underlay.index("mod pdf_source {"):underlay.index("fn zero_angle(")]
dto = dto.replace("use glam::{DMat4, DVec3};", "").replace("BTreeMap, HashMap", "BTreeMap")
model = (repo / "src/plan_trace/model.rs").read_text(encoding="utf-8")
curve = model[model.index("pub enum Curve {"):model.index("pub struct ArcDimensions {")]
color = (repo / "src/fem_shared/dxf.rs").read_text(encoding="utf-8")
palette = (repo / "src/fem_shared/aci_palette.rs").as_posix()
color = color[color.index("#[derive("):color.index("\n}", color.index("impl Color {"))+2]
color = f'#[path="{palette}"] mod aci_palette;\n' + color
manifest = '[package]\nname="mini_fem_dwg_adapter_check"\nversion="0.0.0"\nedition="2021"\n[workspace]\n[dependencies]\nserde={version="1",features=["derive"]}\nserde_json="1"\nbase64="0.22"\nearcutr="0.4"\nmini_fem_dwg_reader={package="rconcrete-dwg",path="' + reader.as_posix() + '"}\n[profile.dev]\ndebug=0\n[profile.test]\ndebug=0\n'
(out / "Cargo.toml").write_text(manifest, encoding="utf-8")
module = "#![allow(dead_code)]\nmod plan_trace {\nmod underlay {" + underlay + "}\nmod geometry {pub type Point=[f64;2];}\nmod model {use super::geometry::Point; #[derive(Clone, Debug, PartialEq, serde::Serialize,serde::Deserialize)] " + curve + "}\nmod source_dxf {" + color + "}\nmod import {" + dto + "}\nmod platform { pub fn read(p: &std::path::Path)->std::io::Result<Vec<u8>> {std::fs::read(p)} }\n#[path=" + '"' + (repo / "src/plan_trace/dwg_import.rs").as_posix() + '"' + "]\nmod dwg_import;\n}\n"
(out / "src/lib.rs").write_text(module, encoding="utf-8")
command = ["cargo", "check" if args.wasm else "test", "--manifest-path", str(out / "Cargo.toml"), "--target-dir", str(reader / "target/dwg-own-reader"), "-j2"]
if args.wasm:
    command.extend(["--target", "wasm32-unknown-unknown", "--tests"])
elif args.ignored:
    command.extend(["--", "--ignored", "--nocapture"])
subprocess.run(command, cwd=repo, check=True)
