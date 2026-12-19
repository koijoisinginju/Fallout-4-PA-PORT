"""Join locally read armor records and actual source appearances by exact typed key."""

SLOTS = ("helmet","torso","arm_left","arm_right","leg_left","leg_right")
PAINT_OMOD = {
    "t51_vimred":"DLCCoast.esm:043C70",
    "t51_vimgreen":"DLCCoast.esm:043C71",
    "t51_nukacola":"DLCNukaWorld.esm:01152A",
    "x01_quantum":"DLCNukaWorld.esm:0417E8",
    "t51_abraxo":"DLCworkshop02.esm:000B79",
    "t51_sugarbombs":"DLCworkshop02.esm:000B7A",
    "x01_enclave":"Fallout4.esm:24A402",
}
AUTHORED_PARTIAL = {"t60_tesla": (1,2,3), "decapitalist": (0,)}


def need(ok, error):
    if not ok:
        raise ValueError(error)


def compile_slots(roster, assets):
    """No grants or output geometry. A part occupies only its proven exact slot."""
    need(roster["format"]=="f4paport-source-catalog/1"
         and assets["format"]=="f4paport-archive-census/1"
         and tuple(roster["slots"])==SLOTS, "Incompatible armor source roster or archive schema")
    parts, sets, unavailable = {}, {}, {}
    installed={p.casefold() for p in roster['plugins']}
    for r in roster["parts"]:
        if not r["eligible_source"]:
            continue
        k, s, family = r["key"], r["slot"], r["set_id"]
        if family=='x01_enclave' and 'ccotmfo4001-remnants.esl' not in installed:
            unavailable[k]=dict(set_id=family,slot=s,reason='original Enclave paint requires ccOTMFO4001-Remnants.esl')
            continue
        need(type(s) is int and 0<=s<6 and r["slot_name"]==SLOTS[s], "Unknown side or slot")
        need(k not in parts and k==r["source"]+":"+r["local_id"], "Ambiguous or changed stable ID: "+k)
        need(k==roster["sets"][family][SLOTS[s]]
             and r["kind"] in ("family","variant","partial"), "Wrong family or source role: "+k)
        dest=sets.setdefault(family,[None]*6)
        need(dest[s] is None, "Duplicate side/slot: "+k)
        dest[s]=k
        model=r["model"]
        models=assets["members"].get(model,[])
        need(model in assets["primary"] and len(models)==1, "Absent/ambiguous original mesh: "+model)
        source=models[0]
        need(source.get("shapes") and all(v["bones"] and v["vertices"]>0 and v["triangles"]>0
                                          for v in source["shapes"]), "No skinned appearance: "+k)
        om=r["omod"]; template=r["templates"][0]
        need(template["default_flag"] and om in template["mods"] and model in roster["omods"][om]["models"],
             "Not the actual default appearance template: "+k)
        variant=None
        if r["kind"]=="variant":
            paint=PAINT_OMOD[family]
            need(paint in template["mods"], "No matching paint origin: "+k)
            desc=roster["omods"][paint]
            need(desc["material_swaps"] and all(x["key"] in roster["material_swaps"]
                 for x in desc["material_swaps"]), "Incomplete authorized material swap: "+k)
            variant=dict(omod=paint,origin=desc["source"],swaps=desc["material_swaps"])
        parts[k]=dict(slot=s,set_id=family,plugin=r["source"],local_id=r["local_id"],arma=r["arma"],
                      model_omod=om,default_obts=template["sha256"],model=model,
                      model_sha256=source["sha256"],variant=variant)
    need("t45" in sets and all(sets["t45"]), "No complete authenticated T45 base family")
    for family, slots in sets.items():
        expected=AUTHORED_PARTIAL.get(family,tuple(range(6)))
        if family=="overboss":
            # All six records are authored; runtime exposure is a separate FX decision.
            expected=tuple(range(6))
        need(tuple(i for i,x in enumerate(slots) if x)==expected,
             "Partial/changed source family: "+family)
    return dict(format="f4paport-source-slots/1", equipment_grant=False,
                slots=list(SLOTS), sets=sets, parts=parts, unavailable=unavailable)
