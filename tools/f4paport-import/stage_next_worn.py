"""Join regenerated native worn data onto the freshly generated pilot clips."""
import json
from pathlib import Path
import sys, subprocess
from tempfile import TemporaryDirectory
sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parent))
from armor_inner_skin import export
from armor_outer_skin import export as export_outer
from native_wear_tracks import add_native_tracks
from native_wearer_rig import build as build_wearer
from native_wearer_tracks import tracks as pilot_tracks
from stock_pose_audit import at,curves,decode
from paired_v35 import hierarchy
import shutil

fo4,fnv,tool,addon,fixture,package=map(Path,sys.argv[-6:])
skin=export(fo4,addon,fixture)
outer=None if '--frame-only' in sys.argv[sys.argv.index('--')+1:-6] else export_outer(fo4,addon,fixture)
skin["model_basis"]=json.loads((fixture/"frame-coordinate.json").read_text())
path=package/"paired-poses.json"
paired=json.loads(path.read_text(encoding="utf-8"))
add_native_tracks(fo4,addon,skin,paired,outer,
                  local_fitted_wearer="--local-fitted-wearer" in sys.argv[sys.argv.index("--")+1:-6])
target=fixture/"wearer"
target.mkdir()
build_wearer(fo4,fnv,tool,addon,target)
shutil.copyfile(target/"f4paport-worn-native.nif",package/"meshes/t45worn/f4paport-worn-native.nif")
dur,curve=curves(decode(tool,fixture/"NVFT45Enter01.kf"),"NVFT45Enter01")
end=at(curve,dur)["Bip01"][0]
with TemporaryDirectory(dir=fixture) as d:
    skeleton=Path(d)/"stock.nif"
    subprocess.run([tool,"bsa","extract",fnv/"Fallout - Meshes.bsa",
                    "meshes/characters/_male/skeleton.nif",skeleton],check=True)
    parents=hierarchy(decode(tool,skeleton),"Bip01")
    local=pilot_tracks(fo4,addon,parents,paired,(-end.x,-end.y,skin["model_basis"][2][3]))
paired["native_pilot_bones"]=local["bones"]
for name,frames in local["clips"].items():
    paired["clips"][name]["native_pilot"]=frames
for destination,doc in ((path,paired),(package/"inner-worn-skin.json",skin),(package/"outer-worn-skins.json",outer)):
    if doc is None:
        continue
    destination.write_text(json.dumps(doc,separators=(",",":"),allow_nan=False),encoding="utf-8")
print("Native frame tracks and skin staged",len(paired["clips"]),skin["vertex_count"],flush=True)
