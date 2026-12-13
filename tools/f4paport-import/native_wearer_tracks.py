"""Native worn pilot tracks sharing the chosen native armor clip time."""
from mathutils import Matrix, Vector
from native_wear_tracks import _TRAVEL, _world, _serialize
from native_wearer_rig import bind_layout, ROOT
from worn_source import read_worn


def tracks(fo4,addon,stock,paired,offset=(0.,0.,0.)):
    """Return whole-rig local tracks; no outfit fields are accepted."""
    native=read_worn(fo4,addon,True,True)
    rig=native["armor"]
    found=native["clips"]
    rest=_world(rig,rig["rest"])
    def exact(names,matrices):
        return {n:matrices[n.casefold()] for n in names}
    _,driver=bind_layout(stock,exact(rig["bones"],rest))
    root=rig["bones"][0].casefold()
    if paired["clips"].keys()!=found.keys():
        raise ValueError("Worn pilot and armor clip names differ")
    shift=Matrix.Translation(Vector(offset))
    out={}
    for name,clip in found.items():
        frames=clip["frames"]
        if len(frames)!=len(paired["clips"][name]["frames"]):
            raise ValueError(f"Worn pilot and armor sample count differ: {name}")
        drift=(_world(rig,frames[-1])[root].translation-_world(rig,frames[0])[root].translation
               if name.startswith(_TRAVEL) else Vector())
        drift.z=0
        rows=[]
        for i,f in enumerate(frames):
            w=_world(rig,f)
            d=drift*(i/(len(frames)-1))
            for m in w.values(): m.translation-=d
            body=driver(exact(rig["bones"], w))
            for n in body:
                if n!=ROOT: body[n]=shift@body[n]
            local={n:body[p].inverted()@body[n] if p else body[n]
                   for n,(p,_) in stock.items()}
            rows.append([_serialize(local[n]) for n in stock])
        out[name]=rows
    return {"schema":1,"bones":list(stock),"clips":out}
