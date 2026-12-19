use super::*;
use serde_json::{Value, json};

const SLOTS: [(&str, ArmorSlot); 6] = [
    ("fallout4.esm", ArmorSlot::Head), ("dlcrobot.esm", ArmorSlot::Torso),
    ("dlcrobot.esm", ArmorSlot::ArmLeft), ("dlcrobot.esm", ArmorSlot::ArmRight),
    ("dlcnukaworld.esm", ArmorSlot::LegLeft), ("dlcnukaworld.esm", ArmorSlot::LegRight),
];
fn key(i: usize) -> Value {
    json!({"source":{"plugin":SLOTS[i].0,"local":(i as u32+1)},"variant":null})
}
fn test_keys() -> [Key;6] { std::array::from_fn(|i| serde_json::from_value(key(i)).unwrap()) }
fn unit() -> Value {
    let slots: Vec<_> = (0..6).map(|i| json!({"id":i+1,"definition":key(i),
        "fingerprint":"checked","condition_milli":440+i})).collect();
    json!({"schema":SCHEMA,"next_id":20,"frames":[{"local_ref":2048,"authored":"authored",
        "revision":6,"slots":slots}],"bag":[{"id":18,"definition":key(3),
        "fingerprint":"checked","condition_milli":930}]})
}
fn decode(v: &Value, missing: Option<usize>, bound: bool) -> Result<Staged,String> {
    let keys = test_keys();
    stage_with(&serde_json::to_vec(v).unwrap(),
        |key| keys.iter().position(|k| k == key).filter(|i| Some(*i) != missing).map(|i| (SLOTS[i].1,"checked")),
        |id| (id == 2048).then_some((0x01000800,0x01000801,"authored")),
        |r,b| bound && r == 0x01000800 && b == 0x01000801)
}
#[test]
fn restores_all_six_mixed_slots_and_same_definition_distinct_condition() {
    let v=unit();
    let s=decode(&v,None,true).unwrap().into_owned();
    assert_eq!(s.next_id,20);
    assert_eq!(s.frames[0].revision,6);
    for (i,p) in s.frames[0].slots.iter().enumerate() {
        let p=p.as_ref().unwrap();
        assert_eq!((p.id,p.condition_milli),(i as u64+1,i as u16+440));
    }
    assert_eq!(s.bag[0].definition,s.frames[0].slots[3].as_ref().unwrap().definition);
    assert_eq!((s.bag[0].id,s.bag[0].condition_milli),(18,930));
    assert_eq!(serde_json::to_value(&s).unwrap(),v);
}

#[test]
fn v2_keeps_authored_and_two_exact_spawn_ids_but_v1_and_wrong_owners_refuse() {
    let mut v=unit();
    let a=0xff000002u32;
    let b=0xff000003u32;
    v["schema"]=json!(SPAWNED_SCHEMA);
    v["frames"].as_array_mut().unwrap().extend([a,b].into_iter().map(|id|json!({
        "local_ref":id,"authored":"template","revision":0,"slots":[null,null,null,null,null,null]
    })));
    let decode_v2=|m:&Value, deny:Option<u32>, alias:bool| {
        let keys=test_keys();
        stage_with(&serde_json::to_vec(m).unwrap(),
            |q| keys.iter().position(|k|k==q).map(|i|(SLOTS[i].1,"checked")),
            |id| match id {
                2048=>Some((0x14000800,0x14000801,"authored")),
                q if q==a || q==b=>Some((if alias && q==a {b} else {q},0x14000801,"template")),
                _=>None,
            },
            |ref_,base|Some(ref_)!=deny && base==0x14000801)
    };
    let good=decode_v2(&v,None,false).unwrap();
    assert!(exact_spawn_enrollment(&good,[a,b]).is_ok());
    assert!(exact_spawn_enrollment(&good,[a]).is_err());
    assert!(exact_spawn_enrollment(&good,[a,b,b]).is_err());
    let mut missing_sibling=v.clone();
    missing_sibling["frames"].as_array_mut().unwrap().pop();
    assert!(exact_spawn_enrollment(&decode_v2(&missing_sibling,None,false).unwrap(),[a,b]).is_err());
    assert!(exact_spawn_enrollment(&decode_v2(&missing_sibling,None,false).unwrap(),[a]).is_ok());
    let authored=unit();
    let downgraded=decode(&authored,None,true).unwrap();
    assert!(exact_spawn_enrollment(&downgraded,[a,b]).is_err());
    assert!(exact_spawn_enrollment(&downgraded,[a]).is_err());
    // A genuine v1 save can contain unmarked legacy shells. They are absent
    // from the typed reference set and therefore neither added nor aliased.
    assert!(exact_spawn_enrollment(&downgraded,[]).is_ok());
    assert!(exact_spawn_enrollment(&downgraded,[0x14000800]).is_err());
    let good=good.into_owned();
    assert_eq!(good.frames.iter().map(|f|f.local_ref).collect::<Vec<_>>(),vec![2048,a,b]);
    assert_eq!(serde_json::to_value(good).unwrap(),v);
    assert!(decode_v2(&v,Some(a),false).is_err());
    assert!(decode_v2(&v,None,true).is_err());
    let mut wrong=v.clone();
    wrong["frames"][2]["authored"]=json!("wrong-template");
    assert!(decode_v2(&wrong,None,false).is_err());
    wrong=v.clone();
    wrong["frames"][2]["local_ref"]=json!(a);
    assert!(decode_v2(&wrong,None,false).is_err());
    wrong=v;
    wrong["schema"]=json!(SCHEMA);
    assert!(decode_v2(&wrong,None,false).is_err());
}
#[test]
fn absent_optional_ownership_refuses_atomically_but_unreferenced_optional_can_be_absent() {
    let mut v=unit();
    assert!(decode(&v,Some(4),true).is_err());
    v["frames"][0]["slots"][4]=Value::Null;
    assert!(decode(&v,Some(4),true).is_ok());
}
#[test]
fn invalid_ownership_does_not_return_partial_state() {
    let valid=unit();
    for case in 0..7 {
        let mut v=valid.clone();
        match case {
            0 => v["bag"][0]["id"]=json!(4),
            1 => v["bag"][0]["condition_milli"]=json!(1001),
            2 => v["frames"][0]["slots"][2]["definition"]=key(3),
            3 => v["frames"][0]["authored"]=json!("sibling"),
            4 => v["bag"][0]["fingerprint"]=json!("changed mesh"),
            5 => v["next_id"]=json!(18),
            _ => v["frames"][0]["unexpected"]=json!(1),
        }
        assert!(decode(&v,None,true).is_err(), "case {case}");
    }
    assert!(decode(&valid,None,false).is_err());
    // No collapse of duplicate recognized fields via a Value roundtrip.
    let repeated=serde_json::to_string(&valid).unwrap().replace("\"next_id\":20","\"next_id\":20,\"next_id\":20");
    assert!(stage_with(repeated.as_bytes(), |_|None, |_|None, |_,_|false).err().is_some_and(|e| e.contains("duplicate field")));
}

#[test]
fn console_grant_allocates_one_distinct_full_condition_instance_without_touching_slots() {
    let valid=unit();
    let mut owner=decode(&valid,None,true).unwrap().into_owned();
    let frames=owner.frames.clone();
    let key=owner.bag[0].definition.clone();
    assert_eq!(append_console_part(&mut owner,&key,"checked"),Ok(20));
    assert_eq!(append_console_part(&mut owner,&key,"checked"),Ok(21));
    assert_eq!(owner.next_id,22);
    assert_eq!(owner.frames,frames);
    assert_eq!(owner.bag.iter().map(|p|(p.id,p.condition_milli)).collect::<Vec<_>>(),
        vec![(18,930),(20,1000),(21,1000)]);
    assert_eq!(decode(&serde_json::to_value(&owner).unwrap(),None,true).unwrap().into_owned(),owner);
}
#[test]
fn console_grant_overflow_and_full_bag_leave_owner_bytes_unchanged() {
    let mut owner=decode(&unit(),None,true).unwrap().into_owned();
    let key=owner.bag[0].definition.clone();
    owner.next_id=u64::MAX;
    let before=serde_json::to_vec(&owner).unwrap();
    assert!(append_console_part(&mut owner,&key,"checked").is_err());
    assert_eq!(serde_json::to_vec(&owner).unwrap(),before);
    owner.next_id=520;
    let part=owner.bag[0].clone();
    owner.bag=(7..519).map(|id|SavedPart{id,..part.clone()}).collect();
    let before=serde_json::to_vec(&owner).unwrap();
    assert!(append_console_part(&mut owner,&key,"checked").is_err());
    assert_eq!(serde_json::to_vec(&owner).unwrap(),before);
}
