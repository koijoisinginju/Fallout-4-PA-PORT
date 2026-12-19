"""Same-invocation original clips and reviewed fitted bank, never install."""
import argparse, json, math, sys
from hashlib import sha256
from pathlib import Path
import numpy as np

def grab(path,role):
    from assemble_frozen_transition_boundaries_qa import matrix_receipt
    doc,data,identity=matrix_receipt(path,role)
    if (doc.get("runtime_sample_contract",{}).get("schema")!="f4paport.source-runtime/1" or
        doc["count"]!=(504 if role=="entry" else 241)):
        raise ValueError("Wrong same-job normalized stock carrier")
    return doc,data.astype(float),identity["sha256"]

def run(a):
    root=a.job.resolve(strict=True)
    code=a.source.resolve(strict=True)
    sys.path[:0]=list(map(str,(code/"final_native",code/"worn",code/"donor",code/"carrier",code/"fit")))
    from emit_owned_native_startup_qa import _capture,_encode,BLOB,FRAMES,canonical
    from verify_owned_native_startup_qa import need,typed,semantic,axis_replay,skin_input,position,matrix,LIMITS
    if root.name!="qa-source-cohort" or a.out.parent!=root/"final-native-work" or a.out.exists():
        raise ValueError("Use the same fresh canonical job")
    native=root/"native64-witness/candidate"
    dp=root/"reviewed-fit-witness"
    proof=json.loads((dp/"reviewed-clock-fitted-skin.qa.json").read_bytes())
    nd=json.loads((native/"F4PAPORT-offline.json").read_bytes())
    ih=json.loads((native/"F4PAPORT-incomplete.json").read_bytes())
    need(proof["installable"] is False and proof["mount_allowed"] is False
         and nd["asset_level"]=="offline-owned-native64-unapproved"
         and ih["installable"] is False and ih["mount_allowed"] is False,
         "Not the freshly generated paired/source fitted components")
    previous=(native/"paired-poses.json.nvqa").read_bytes()
    h=lambda b:sha256(b).hexdigest()
    need(nd["files"]["paired-poses.json"]==h(previous),"Fresh stock clip payload identity changed")
    rows=json.loads(previous); bank=rows["clips"]
    # Only the relative native playhead expands. Retain the independent
    # 14-action reviewed bank and its absolute startup/skin witnesses.
    extra = {"crouch_run" + suffix: 23 for suffix in (
        "", "_forwardright", "_right", "_backwardright", "_backward",
        "_backwardleft", "_left", "_forwardleft")}
    extra.update(jump_walk=13, jump_run=16, fall_walk=61, fall_run=61,
                 land_walk=30, land_run=16)
    total_rows = sum(len(b["frames"]) for b in bank.values())
    need(rows["schema"]==1 and len(set(rows["native_bones"]))==len(rows["native_bones"])==64 and
         len(bank)==75+len(extra) and total_rows==4369+sum(extra.values()) and
         all(k in bank and len(bank[k]["frames"])==n and
             len(bank[k]["root_motion_floor"])==n and
             all(len(row)==4 and all(map(math.isfinite,row)) for row in bank[k]["root_motion_floor"])
             for k,n in extra.items()),
         "Wrong native clip matrix roster")
    need(all(math.isfinite(k["duration"]) and 0<k["duration"]<=16 and
             abs(k["duration"]*30-(len(k["native_frame"])-1))<.001 and
             len(k["frames"])==len(k["native_frame"])==len(k["native_pilot"]) and
             all(len(row)==64 for row in k["native_frame"]) and
             all(0<=value[0]<=k["duration"] for value in k.get("audio_keys",[]))
             for k in bank.values()),"Invalid stock clip cadence or ownership")
    frozen=json.loads((root/"worn-work/worn/stage.json").read_bytes())
    expected={"armor_idle","armor_walk","armor_run","armor_sprint","crouch_idle","crouch_walk",
              "jump_up","fall_loop","land","hard_land","armor_start","armor_stop","crouch_in","crouch_out"}
    need(set(frozen["actions"])==expected and expected<=set(bank),"Same-job frozen worn roster incomplete")
    # This native64 document supplies relative-time stock clips only. The
    # source runtime's calibrated 64-to-110 map must not use it to replace the
    # original reviewed 18x110 absolute startup bank.
    wc,src=_capture(a.fo4,a.addon,code/"worn")
    need(src==proof["original_fo4_motion_members"] and proof["slots"]["mesh-19"]["paired_rows"]==414
         and proof["frozen_review_numerical_proof"]["verified_integer_frames"]==62,"Wrong fresh reviewed phase")
    payload=_encode(wc);a0=typed(payload); names=wc.names
    sem=semantic(a0,names,proof["closed_frame_rig"])
    axes=axis_replay(a0,names,previous,same_job_sha=nd['files']['paired-poses.json'])
    decoded={f:dict(zip(names,map(matrix,row),strict=True)) for f,row in zip(FRAMES,a0,strict=True)}
    vals={}
    for i in (18,19,20):
        keys,*args=skin_input(dp,proof,i)
        vals[i]={}
        for f in map(float,np.arange(253,267.25,.5) if i==19 else (253.,263.)):
            p=decoded.get(f)
            if p is None:
                p={}
                for k,m in wc.sample(f).items():
                    t,r,_=m.decompose();p[k]=matrix((*t,r.x,r.y,r.z,r.w))
            vals[i][f]=position([p[n] for n in keys],i,args,f,LIMITS[i])
    bad={}
    def reject(key,cb):
        try: cb()
        except ValueError as e:bad[key]=str(e)
        else:raise ValueError("Validation admitted "+key)
    rev=a0.copy();rev[10]=rev[9]
    reject("old_or_wrong_f263_even_with_normalized_quaternion",lambda:semantic(rev,names,proof["closed_frame_rig"]))
    sw=a0.copy();sw[:,[0,1]]=sw[:,[1,0]]
    reject("reordered_110_source_nodes",lambda:semantic(sw,names,proof["closed_frame_rig"]))
    reject("worn_owns_exit_f460",lambda:wc.sample(460.))
    reject("legacy_renamed_header",lambda:typed(b"F4PHQA1\0"+payload[8:]))
    a.out.mkdir()
    with (a.out/BLOB).open("xb") as f:f.write(payload)
    report={"schema":"f4paport.same-job-native-pair-and-startup/1","installable":False,"mount_allowed":False,
            "continuous_runtime_live_proven":False,"relative_native_clips":{"count":len(bank),"rows":total_rows,"sha256":h(previous)},
            "reviewed_absolute_startup":{"sha256":h(payload),"native_roster":110,"rows":18,
               "frames":list(FRAMES),"negative_cases":bad,"first_step_swing":False,"max_f32_bind_error_u":{k:max(v.values()) for k,v in vals.items()},
               "f253_u":{k:v[253.] for k,v in vals.items()},"f263_u":{k:v[263.] for k,v in vals.items()},
               "half_frames":len(vals[19]),"original_fo4_members":src},
            "orthonormal_native_axis_mismatch_u_dot":list(axes),"independent_110_source_anchor_error_u_dot":list(sem),
            "separate_startup_never_stock_clip_fallback":True}
    with (a.out/"SOURCE-PAIR-AND-OWNED-STARTUP.QA.json").open("xb") as f:f.write(canonical(report))
    print("SOURCE_NATIVE_PAIR_AND_STARTUP_COMPLETE",h(previous),h(payload),vals[19][263.],flush=True)
if __name__=="__main__":
    p=argparse.ArgumentParser()
    for k in ("job","source","fo4","addon","out"):p.add_argument("--"+k,type=Path,required=True)
    run(p.parse_args(sys.argv[sys.argv.index("--")+1:]))
