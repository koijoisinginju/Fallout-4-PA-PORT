"""Generate neutral worn hand color from installed FO4/FNV, without a scene.

Only native hand UV coverage is recolored. Normal, alpha, texture registration
and off-chart texels remain unchanged. The caller owns manifest/installation.
"""
from hashlib import sha256
from importlib import import_module
from io import BytesIO
from math import isfinite
from pathlib import Path
from tempfile import TemporaryDirectory
import subprocess

from PIL import Image, ImageChops, ImageDraw, ImageFilter

from armor_materials import read_dx10_top
from prepare_inputs import read_gnrl
from verify_donors import load_decoder

FO4_FRAME = "meshes/actors/powerarmor/characterassets/frame.nif"
FO4_DIFFUSE = "textures/actors/character/basehumanmale/basemalehands_d.dds"
FO4_NORMAL = "textures/actors/character/basehumanmale/basemalehands_n.dds"
FNV_DIFFUSE = "textures/characters/male/handmale.dds"


def _shape_uv(nif, path, name, verts, triangles=None):
    with nif.NifFile(str(path)) as f:
        matches = [s for s in f.shapes if s.name == name]
        if len(matches) != 1:
            raise ValueError(f"Expected one stock hand shape {name}")
        shape = matches[0]
        uv = tuple(map(tuple, shape.uvs))
        faces = tuple(map(tuple, shape.tris))
        if (len(shape.verts) != verts or len(uv) != verts or not faces
                or (triangles is not None and len(faces) != triangles)
                or any(len(t) != 3 or min(t) < 0 or max(t) >= verts for t in faces)
                or any(len(p) != 2 or not all(isfinite(x) and abs(x) <= 4 for x in p)
                       for p in uv)):
            raise ValueError(f"Unsupported stock hand chart {name}")
        return uv, faces


def _chart(uv, faces, size):
    result = Image.new("L", size)
    pen = ImageDraw.Draw(result)
    w, h = size
    for face in faces:
        pen.polygon([(u*w-.5, v*h-.5) for u,v in (uv[i] for i in face)], fill=255)
    return result


def _linear(v):
    x = v / 255.
    return x / 12.92 if x <= .04045 else ((x + .055) / 1.055) ** 2.4


def _srgb(x):
    x = min(1., max(0., x))
    return round(255. * (12.92*x if x <= .0031308 else 1.055*x**(1./2.4)-.055))


def _median(channel, mask, convert):
    counts = channel.histogram(mask=mask)
    n = sum(counts)
    if not n:
        raise ValueError("Hand UV chart is empty")
    lo, hi = (n-1)//2, n//2
    ranks = []
    seen = 0
    for value, count in enumerate(counts):
        seen += count
        while len(ranks) < 2 and seen > (lo, hi)[len(ranks)]:
            ranks.append(convert(value))
        if len(ranks) == 2:
            return sum(ranks)/2
    raise ValueError("Invalid hand color histogram")


def calibrate_neutral_hand_color(target, stock, stock_chart, target_chart):
    """Original neutral-FNV UV-island linear-median recipe, with a 2px pad."""
    target, stock = target.convert("RGBA"), stock.convert("RGBA")
    if stock.size != stock_chart.size or target.size != target_chart.size:
        raise ValueError("UV chart and hand texture sizes differ")
    src_n = stock_chart.histogram()[255]
    if not src_n or (target.getchannel("A").histogram(mask=target_chart)[255]
                     != target_chart.histogram()[255]
                     or stock.getchannel("A").histogram(mask=stock_chart)[255] != src_n):
        raise ValueError("Hand UV coverage is empty or not opaque")
    current, reference = stock.split()[:3], target.split()[:3]
    floors = [_median(c, stock_chart, _linear) for c in current]
    if min(floors) <= 0:
        raise ValueError("Stock hand UV median is black")
    gains = [_median(c, target_chart, _linear)/a for c,a in zip(reference,floors)]
    if not all(1.7 < g < 3.4 for g in gains):
        raise ValueError("Unsupported neutral hand source colors")
    clipped = Image.new("L", stock.size)
    changed = []
    for c,g in zip(current,gains):
        clipped = ImageChops.lighter(clipped,c.point([255*(_linear(i)*g >= 1.) for i in range(256)]))
        changed.append(c.point([_srgb(_linear(i)*g) for i in range(256)]))
    clipped_uv = clipped.histogram(mask=stock_chart)[255]
    if clipped_uv > src_n*.001:
        raise ValueError("Neutral calibration would clip stock hand detail")
    alpha = stock.getchannel("A")
    pad = stock_chart.filter(ImageFilter.MaxFilter(5))
    paste = ImageChops.multiply(pad,alpha.point([0]+[255]*255))
    calibrated = Image.composite(Image.merge("RGBA",(*changed,alpha)),stock,paste)
    before = [_median(c, stock_chart, float) for c in current]
    after = [_median(c, stock_chart, float) for c in calibrated.split()[:3]]
    donor = [_median(c, target_chart, float) for c in reference]
    if any(abs(a-b) >= 1.5 for a,b in zip(after,donor)):
        raise ValueError("Calibrated hand color misses the neutral FNV reference")
    return calibrated, dict(
        linear_rgb_gain=gains,
        covered_stock_texels=src_n,
        covered_reference_texels=target_chart.histogram()[255],
        clipping_inside_uv_islands=clipped_uv,
        untouched_pixels_outside_uv_and_2px_padding=paste.histogram()[0],
        stock_median_srgb=before,
        calibrated_median_srgb=after,
        fnv_median_srgb=donor,
    )


def regenerate(fo4_data, fnv_data, tool, addon, scratch):
    """Return in-memory images, masks and metrics; no output is installed."""
    fo4_data, fnv_data, tool, addon = map(lambda p: Path(p).resolve(strict=True),
                                        (fo4_data, fnv_data, tool, addon))
    scratch = Path(scratch).absolute()
    if (not scratch.is_dir() or scratch.resolve() != scratch
            or any(scratch.is_relative_to(p.parent) for p in (fo4_data, fnv_data))
            or any((p/".git").exists() for p in (scratch,*scratch.parents))):
        raise ValueError("Hand donor scratch must be local and outside the game and Git trees")
    if not (fo4_data/"Fallout4.esm").is_file() or not (fnv_data/"FalloutNV.esm").is_file():
        raise ValueError("Select the original Fallout 4 and New Vegas Data directories")

    textures = dict(read_dx10_top(fo4_data/"Fallout4 - Textures2.ba2", (FO4_DIFFUSE,FO4_NORMAL)))
    with Image.open(BytesIO(textures[FO4_DIFFUSE])) as im:
        stock = im.convert("RGBA")
    with Image.open(BytesIO(textures[FO4_NORMAL])) as im:
        normal = im.copy()
    if stock.size != (2048,2048) or normal.size != stock.size:
        raise ValueError("Unsupported FO4 native hand texture sizes")

    load_decoder(addon)
    nif = import_module("_t45_local_decoder.pyn.pynifly")
    nif.NifFile.Load(str(addon/"NiflyDLL.dll"))
    with TemporaryDirectory(prefix="f4pa-hand-tone-",dir=scratch) as td:
        stage = Path(td)
        frame = stage/"frame.nif"
        frame.write_bytes(dict(read_gnrl(fo4_data/"Fallout4 - Meshes.ba2",[FO4_FRAME]))[FO4_FRAME])
        fo4_chart = _chart(*_shape_uv(nif,frame,"BaseMaleHands_reduced:0",2237,1326),stock.size)
        charts = []
        for side in ("left","right"):
            name = side+"hand.nif"
            subprocess.run([tool,"bsa","extract",fnv_data/"Fallout - Meshes.bsa",
                            f"meshes/characters/_male/{name}",stage/name],check=True,capture_output=True)
            charts.append(_shape_uv(nif,stage/name,side.title()+"Hand:0",780))
        donor = stage/"handmale.dds"
        subprocess.run([tool,"bsa","extract",fnv_data/"Fallout - Textures.bsa",FNV_DIFFUSE,donor],
                       check=True,capture_output=True)
        raw = donor.read_bytes()
        with Image.open(BytesIO(raw)) as im:
            target = im.convert("RGBA")
        if target.size != (256,256):
            raise ValueError("Unsupported FNV stock hand texture size")
        fnv_chart = ImageChops.lighter(*(_chart(*shape,target.size) for shape in charts))
    color, metrics = calibrate_neutral_hand_color(target,stock,fo4_chart,fnv_chart)
    metrics["source_dds_sha256"] = sha256(raw).hexdigest()
    return dict(stock=stock,normal=normal,color=color,fo4_chart=fo4_chart,fnv_chart=fnv_chart,
                metrics=metrics)
