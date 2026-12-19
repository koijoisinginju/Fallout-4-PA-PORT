use super::*;
use serde_json::{Value, json};

fn fp() -> String { "a".repeat(64) }

fn row(source: &str, idx: u32, slot: &str, set: &str) -> Value {
    json!({
        "key":{"source":{"plugin":source,"local":idx},"variant":null},
        "set_id":set, "slot":slot, "output_local":4096+idx,
        "edid":format!("pa_{idx}"), "label":format!("PA piece {idx}"),
        "mesh":{"role":format!("meshes/qa/p{idx}.nif"),"sha256":fp()},
        "materials":[]
    })
}

fn fixture() -> Value {
    json!({"schema":FORMAT,"output_sha256":fp(),"sources":["fallout4.esm","dlcnukaworld.esm","dlcrobot.esm"],
        "source_sha256":{"fallout4.esm":fp(),"dlcnukaworld.esm":fp(),"dlcrobot.esm":fp()},
        "definitions":[row("fallout4.esm",1,"head","t45"), row("dlcrobot.esm",2,"torso","tesla"),
            row("dlcrobot.esm",3,"arm_left","tesla"), row("dlcrobot.esm",4,"arm_right","tesla"),
            row("dlcnukaworld.esm",5,"leg_left","overboss"), row("dlcnukaworld.esm",6,"leg_right","overboss")],
        "frames":[{"placement_local":2048,"base_local":2049}]})
}

fn parse(v: &Value) -> Result<Manifest,String> {
    Manifest::parse(&serde_json::to_vec(v).unwrap(), |role,d| role.starts_with("meshes/qa/") && d == fp())
}

#[test]
fn all_six_slots_across_sets_and_partial_official_set() {
    let v = fixture();
    let m = parse(&v).unwrap();
    assert_eq!(m.definitions.iter().map(|r| r.slot).collect::<Vec<_>>(), ArmorSlot::ALL);
    assert_eq!(m.definitions.iter().filter(|r| r.set_id == "tesla").count(), 3);
    let mut v = v;
    v["sources"] = json!(["fallout4.esm"]);
    v["source_sha256"]=json!({"fallout4.esm":fp()});
    v["definitions"].as_array_mut().unwrap().truncate(1);
    assert_eq!(parse(&v).unwrap().definitions.len(), 1);
}

#[test]
fn duplicate_missing_role_wrong_side_and_unauthorized_variant_refuse() {
    for case in 0..6 {
        let mut v = fixture();
        match case {
            0 => v["definitions"][1]["key"] = v["definitions"][0]["key"].clone(),
            1 => v["definitions"][1]["output_local"] = v["definitions"][0]["output_local"].clone(),
            2 => v["definitions"][1]["slot"] = json!("arm"),
            3 => v["definitions"][1]["mesh"]["role"] = json!("meshes/unpinned.nif"),
            4 => v["definitions"][1]["key"]["variant"] = json!({"plugin":"unofficial.esp","local":41}),
            _ => v["sources"] = json!(["fallout4.esm","dlcrobot.esm"]),
        }
        assert!(parse(&v).is_err(), "case {case}");
    }
    let mut v = fixture();
    let mut paint = row("fallout4.esm", 7, "head", "vim");
    paint["key"] = json!({"source":{"plugin":"fallout4.esm","local":1},
        "variant":{"plugin":"dlcnukaworld.esm","local":200}});
    v["definitions"].as_array_mut().unwrap().push(paint);
    assert_eq!(parse(&v).unwrap().definitions.len(), 7);
}

#[test]
fn authentic_initial_fixture_may_be_partial_but_cannot_claim_the_other_side() {
    let mut v=fixture();
    let keys:Vec<_>=v["definitions"].as_array().unwrap().iter().map(|r|r["key"].clone()).collect();
    v["frames"][0]["initial"]=json!({"source_furn":{"plugin":"fallout4.esm","local":9},
        "source_lvli":{"plugin":"fallout4.esm","local":10},"parts":keys});
    assert!(parse(&v).is_ok());
    v["frames"][0]["initial"]["parts"][3]=Value::Null;
    assert!(parse(&v).is_ok());
    v["frames"][0]["initial"]["parts"][3]=v["frames"][0]["initial"]["parts"][2].clone();
    assert!(parse(&v).is_err());
}

fn known_portable_subset() -> Value {
    let mut v = fixture();
    v["definitions"] = json!([
        row("fallout4.esm", 0x154abd, "arm_left", "t45"),
        row("fallout4.esm", 0x154abe, "arm_right", "t45"),
    ]);
    v
}

#[test]
fn production_rating_accepts_known_typed_subset_without_private_qa_count() {
    let v=known_portable_subset();
    let m=Manifest::parse(&serde_json::to_vec(&v).unwrap(), |_,_|true).unwrap();
    assert_eq!(m.definitions.len(),2);
    assert!(m.all_calibrated());
}

#[test]
fn production_rating_rejects_structurally_valid_wrong_side_family_or_unrated_variant() {
    for case in 0..4 {
        let mut v=known_portable_subset();
        match case {
            0 => v["definitions"][0]["slot"] = json!("arm_right"),
            1 => v["definitions"][0]["set_id"] = json!("t51"),
            2 => v["definitions"][0]["key"]["variant"] = json!({"plugin":"fallout4.esm","local":0x24a402}),
            _ => v["definitions"][0]["key"]["source"]["local"] = json!(0x154e77),
        }
        let m=Manifest::parse(&serde_json::to_vec(&v).unwrap(),|_,_|true).unwrap();
        assert!(!m.all_calibrated(),"{case}");
    }
}

#[test]
fn console_key_round_trip_retains_plugin_local_and_variant() {
    let expected:Key=serde_json::from_value(json!({
        "source":{"plugin":"fallout4.esm","local":0x24a3fc},
        "variant":{"plugin":"fallout4.esm","local":0x24a402}
    })).unwrap();
    assert_eq!(Key::from_console("Fallout4.esm:24a3fc+Fallout4.esm:24A402"),Some(expected.clone()));
    assert_eq!(expected.console_name(),"fallout4.esm:24A3FC+fallout4.esm:24A402");
    assert_eq!(Key::from_console(&expected.console_name()),Some(expected));
    for invalid in ["00154ABD","Other.esp:154ABD","Fallout4.esm:0","Fallout4.esm:FDA1234","Fallout4.esm:154ABD+",
                    "Fallout4.esm:154ABD+Fallout4.esm:154abd","Fallout4.esm:154ABD+Fallout4.esm:123+Fallout4.esm:456"] {
        assert!(Key::from_console(invalid).is_none(),"{invalid}");
    }
}
