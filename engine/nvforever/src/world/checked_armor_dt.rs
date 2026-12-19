//! Generated from read-only Fallout4/FO4 official expansions and FNV DT audit.
use super::{ArmorSlot, Key};

const PROOF: &str = "35f965f7f379b3fe1ee8278174a29a3aa62e8a07b73164a503ac847d99e35b32";

type Origin = (&'static str, u32);
type TypedSource = (&'static str, u32, Option<Origin>);
const PARTS: [(TypedSource, ArmorSlot, &str, u8); 94] = [
    (("ccbgsfo4044-hellfirepowerarmor.esl", 0x000800, None), ArmorSlot::ArmLeft, "hellfire", 3),
    (("ccbgsfo4044-hellfirepowerarmor.esl", 0x000801, None), ArmorSlot::LegRight, "hellfire", 4),
    (("ccbgsfo4044-hellfirepowerarmor.esl", 0x000802, None), ArmorSlot::ArmRight, "hellfire", 3),
    (("ccbgsfo4044-hellfirepowerarmor.esl", 0x000803, None), ArmorSlot::Torso, "hellfire", 10),
    (("ccbgsfo4044-hellfirepowerarmor.esl", 0x000804, None), ArmorSlot::LegLeft, "hellfire", 4),
    (("ccbgsfo4044-hellfirepowerarmor.esl", 0x000805, None), ArmorSlot::Head, "hellfire", 6),
    (("ccbgsfo4115-x02.esl", 0x000805, None), ArmorSlot::ArmRight, "x02", 5),
    (("ccbgsfo4115-x02.esl", 0x000806, None), ArmorSlot::Head, "x02", 8),
    (("ccbgsfo4115-x02.esl", 0x000807, None), ArmorSlot::Torso, "x02", 11),
    (("ccbgsfo4115-x02.esl", 0x000808, None), ArmorSlot::LegRight, "x02", 5),
    (("ccbgsfo4115-x02.esl", 0x000809, None), ArmorSlot::LegLeft, "x02", 5),
    (("ccbgsfo4115-x02.esl", 0x00080a, None), ArmorSlot::ArmLeft, "x02", 5),
    (("ccfsvfo4007-halloween.esl", 0x000233, None), ArmorSlot::Head, "decapitalist", 7),
    (("dlccoast.esm", 0x043c74, Some(("dlccoast.esm", 0x043c70))), ArmorSlot::ArmLeft, "t51_vimred", 4),
    (("dlccoast.esm", 0x043c75, Some(("dlccoast.esm", 0x043c70))), ArmorSlot::ArmRight, "t51_vimred", 4),
    (("dlccoast.esm", 0x043c76, Some(("dlccoast.esm", 0x043c70))), ArmorSlot::Head, "t51_vimred", 6),
    (("dlccoast.esm", 0x043c77, Some(("dlccoast.esm", 0x043c70))), ArmorSlot::LegLeft, "t51_vimred", 4),
    (("dlccoast.esm", 0x043c78, Some(("dlccoast.esm", 0x043c70))), ArmorSlot::LegRight, "t51_vimred", 4),
    (("dlccoast.esm", 0x043c79, Some(("dlccoast.esm", 0x043c70))), ArmorSlot::Torso, "t51_vimred", 9),
    (("dlccoast.esm", 0x043c7a, Some(("dlccoast.esm", 0x043c71))), ArmorSlot::ArmLeft, "t51_vimgreen", 4),
    (("dlccoast.esm", 0x043c7b, Some(("dlccoast.esm", 0x043c71))), ArmorSlot::ArmRight, "t51_vimgreen", 4),
    (("dlccoast.esm", 0x043c7c, Some(("dlccoast.esm", 0x043c71))), ArmorSlot::Head, "t51_vimgreen", 6),
    (("dlccoast.esm", 0x043c7d, Some(("dlccoast.esm", 0x043c71))), ArmorSlot::LegLeft, "t51_vimgreen", 4),
    (("dlccoast.esm", 0x043c7e, Some(("dlccoast.esm", 0x043c71))), ArmorSlot::LegRight, "t51_vimgreen", 4),
    (("dlccoast.esm", 0x043c7f, Some(("dlccoast.esm", 0x043c71))), ArmorSlot::Torso, "t51_vimgreen", 9),
    (("dlcnukaworld.esm", 0x00dc27, None), ArmorSlot::ArmLeft, "overboss", 5),
    (("dlcnukaworld.esm", 0x00dc28, None), ArmorSlot::ArmRight, "overboss", 5),
    (("dlcnukaworld.esm", 0x00dc29, None), ArmorSlot::Head, "overboss", 8),
    (("dlcnukaworld.esm", 0x00dc2a, None), ArmorSlot::LegRight, "overboss", 5),
    (("dlcnukaworld.esm", 0x00dc2b, None), ArmorSlot::Torso, "overboss", 11),
    (("dlcnukaworld.esm", 0x00dc2c, None), ArmorSlot::LegLeft, "overboss", 5),
    (("dlcnukaworld.esm", 0x011511, Some(("dlcnukaworld.esm", 0x01152a))), ArmorSlot::ArmLeft, "t51_nukacola", 5),
    (("dlcnukaworld.esm", 0x011513, Some(("dlcnukaworld.esm", 0x01152a))), ArmorSlot::ArmRight, "t51_nukacola", 5),
    (("dlcnukaworld.esm", 0x011515, Some(("dlcnukaworld.esm", 0x01152a))), ArmorSlot::Head, "t51_nukacola", 9),
    (("dlcnukaworld.esm", 0x011517, Some(("dlcnukaworld.esm", 0x01152a))), ArmorSlot::LegLeft, "t51_nukacola", 6),
    (("dlcnukaworld.esm", 0x011519, Some(("dlcnukaworld.esm", 0x01152a))), ArmorSlot::LegRight, "t51_nukacola", 6),
    (("dlcnukaworld.esm", 0x01151b, Some(("dlcnukaworld.esm", 0x01152a))), ArmorSlot::Torso, "t51_nukacola", 11),
    (("dlcnukaworld.esm", 0x040cfa, Some(("dlcnukaworld.esm", 0x0417e8))), ArmorSlot::ArmLeft, "x01_quantum", 6),
    (("dlcnukaworld.esm", 0x040cfb, Some(("dlcnukaworld.esm", 0x0417e8))), ArmorSlot::ArmRight, "x01_quantum", 6),
    (("dlcnukaworld.esm", 0x040cfc, Some(("dlcnukaworld.esm", 0x0417e8))), ArmorSlot::Head, "x01_quantum", 10),
    (("dlcnukaworld.esm", 0x040cfd, Some(("dlcnukaworld.esm", 0x0417e8))), ArmorSlot::LegLeft, "x01_quantum", 7),
    (("dlcnukaworld.esm", 0x040cfe, Some(("dlcnukaworld.esm", 0x0417e8))), ArmorSlot::LegRight, "x01_quantum", 7),
    (("dlcnukaworld.esm", 0x040cff, Some(("dlcnukaworld.esm", 0x0417e8))), ArmorSlot::Torso, "x01_quantum", 11),
    (("dlcrobot.esm", 0x00c576, None), ArmorSlot::ArmLeft, "t60_tesla", 4),
    (("dlcrobot.esm", 0x00c57a, None), ArmorSlot::ArmRight, "t60_tesla", 4),
    (("dlcrobot.esm", 0x00c57b, None), ArmorSlot::Torso, "t60_tesla", 10),
    (("dlcworkshop02.esm", 0x000b5f, Some(("dlcworkshop02.esm", 0x000b79))), ArmorSlot::ArmLeft, "t51_abraxo", 4),
    (("dlcworkshop02.esm", 0x000b60, Some(("dlcworkshop02.esm", 0x000b7a))), ArmorSlot::ArmLeft, "t51_sugarbombs", 4),
    (("dlcworkshop02.esm", 0x000b61, Some(("dlcworkshop02.esm", 0x000b79))), ArmorSlot::ArmRight, "t51_abraxo", 4),
    (("dlcworkshop02.esm", 0x000b62, Some(("dlcworkshop02.esm", 0x000b7a))), ArmorSlot::ArmRight, "t51_sugarbombs", 4),
    (("dlcworkshop02.esm", 0x000b63, Some(("dlcworkshop02.esm", 0x000b79))), ArmorSlot::Head, "t51_abraxo", 6),
    (("dlcworkshop02.esm", 0x000b64, Some(("dlcworkshop02.esm", 0x000b7a))), ArmorSlot::Head, "t51_sugarbombs", 6),
    (("dlcworkshop02.esm", 0x000b65, Some(("dlcworkshop02.esm", 0x000b79))), ArmorSlot::LegLeft, "t51_abraxo", 4),
    (("dlcworkshop02.esm", 0x000b66, Some(("dlcworkshop02.esm", 0x000b7a))), ArmorSlot::LegLeft, "t51_sugarbombs", 4),
    (("dlcworkshop02.esm", 0x000b67, Some(("dlcworkshop02.esm", 0x000b79))), ArmorSlot::LegRight, "t51_abraxo", 4),
    (("dlcworkshop02.esm", 0x000b68, Some(("dlcworkshop02.esm", 0x000b7a))), ArmorSlot::LegRight, "t51_sugarbombs", 4),
    (("dlcworkshop02.esm", 0x000b69, Some(("dlcworkshop02.esm", 0x000b79))), ArmorSlot::Torso, "t51_abraxo", 9),
    (("dlcworkshop02.esm", 0x000b6a, Some(("dlcworkshop02.esm", 0x000b7a))), ArmorSlot::Torso, "t51_sugarbombs", 9),
    (("fallout4.esm", 0x140c3d, None), ArmorSlot::ArmLeft, "t60", 4),
    (("fallout4.esm", 0x140c3f, None), ArmorSlot::LegRight, "t60", 5),
    (("fallout4.esm", 0x140c42, None), ArmorSlot::Torso, "t60", 10),
    (("fallout4.esm", 0x140c45, None), ArmorSlot::ArmRight, "t60", 4),
    (("fallout4.esm", 0x140c49, None), ArmorSlot::LegLeft, "t60", 5),
    (("fallout4.esm", 0x140c4a, None), ArmorSlot::Head, "t60", 7),
    (("fallout4.esm", 0x140c4c, None), ArmorSlot::ArmLeft, "t51", 4),
    (("fallout4.esm", 0x140c4d, None), ArmorSlot::ArmRight, "t51", 4),
    (("fallout4.esm", 0x140c4e, None), ArmorSlot::Head, "t51", 6),
    (("fallout4.esm", 0x140c4f, None), ArmorSlot::LegLeft, "t51", 4),
    (("fallout4.esm", 0x140c50, None), ArmorSlot::LegRight, "t51", 4),
    (("fallout4.esm", 0x140c51, None), ArmorSlot::Torso, "t51", 9),
    (("fallout4.esm", 0x140c52, None), ArmorSlot::ArmLeft, "raider", 3),
    (("fallout4.esm", 0x140c53, None), ArmorSlot::ArmRight, "raider", 3),
    (("fallout4.esm", 0x140c54, None), ArmorSlot::Head, "raider", 5),
    (("fallout4.esm", 0x140c55, None), ArmorSlot::LegLeft, "raider", 3),
    (("fallout4.esm", 0x140c56, None), ArmorSlot::LegRight, "raider", 3),
    (("fallout4.esm", 0x140c57, None), ArmorSlot::Torso, "raider", 10),
    (("fallout4.esm", 0x154abd, None), ArmorSlot::ArmLeft, "t45", 3),
    (("fallout4.esm", 0x154abe, None), ArmorSlot::ArmRight, "t45", 3),
    (("fallout4.esm", 0x154abf, None), ArmorSlot::Head, "t45", 5),
    (("fallout4.esm", 0x154ac0, None), ArmorSlot::LegLeft, "t45", 3),
    (("fallout4.esm", 0x154ac1, None), ArmorSlot::LegRight, "t45", 3),
    (("fallout4.esm", 0x154ac2, None), ArmorSlot::Torso, "t45", 10),
    (("fallout4.esm", 0x154ac3, None), ArmorSlot::ArmLeft, "x01", 5),
    (("fallout4.esm", 0x154ac4, None), ArmorSlot::ArmRight, "x01", 5),
    (("fallout4.esm", 0x154ac5, None), ArmorSlot::Head, "x01", 8),
    (("fallout4.esm", 0x154ac6, None), ArmorSlot::LegLeft, "x01", 5),
    (("fallout4.esm", 0x154ac7, None), ArmorSlot::LegRight, "x01", 5),
    (("fallout4.esm", 0x154ac8, None), ArmorSlot::Torso, "x01", 11),
    (("fallout4.esm", 0x24a3fc, Some(("fallout4.esm", 0x24a402))), ArmorSlot::ArmLeft, "x01_enclave", 5),
    (("fallout4.esm", 0x24a3fd, Some(("fallout4.esm", 0x24a402))), ArmorSlot::ArmRight, "x01_enclave", 5),
    (("fallout4.esm", 0x24a3fe, Some(("fallout4.esm", 0x24a402))), ArmorSlot::Head, "x01_enclave", 8),
    (("fallout4.esm", 0x24a3ff, Some(("fallout4.esm", 0x24a402))), ArmorSlot::LegLeft, "x01_enclave", 5),
    (("fallout4.esm", 0x24a400, Some(("fallout4.esm", 0x24a402))), ArmorSlot::LegRight, "x01_enclave", 5),
    (("fallout4.esm", 0x24a401, Some(("fallout4.esm", 0x24a402))), ArmorSlot::Torso, "x01_enclave", 11),
];

pub(super) fn dt(key: &Key, slot: ArmorSlot, set: &str) -> Option<u8> {
    let raw = (key.source.plugin.as_str(), key.source.local,
        key.variant.as_ref().map(|v| (v.plugin.as_str(), v.local)));
    let ix = PARTS.binary_search_by(|r| r.0.cmp(&raw)).ok()?;
    let (_, listed, family, dt) = PARTS[ix];
    (listed == slot && family == set).then_some(dt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn exact_94_variant_keys_and_stock_body_helm_anchors() {
        assert_eq!(PROOF.len(), 64);
        assert!(PARTS.windows(2).all(|x| x[0].0 < x[1].0));
        let mut groups = BTreeMap::<&str, [u8; 6]>::new();
        for &((plugin, local, variant), slot, set, points) in &PARTS {
            assert!(points > 0);
            let key: Key = serde_json::from_value(serde_json::json!({
                "source":{"plugin":plugin,"local":local},
                "variant":variant.map(|(p,n)|serde_json::json!({"plugin":p,"local":n}))
            })).unwrap();
            assert_eq!(dt(&key, slot, set), Some(points));
            assert_eq!(dt(&key, slot, "other"), None);
            assert_eq!(dt(&key, ArmorSlot::ALL[(slot as usize + 1) % 6], set), None);
            let row = groups.entry(set).or_default();
            assert_eq!(row[slot as usize], 0);
            row[slot as usize] = points;
        }
        assert_eq!(groups.len(), 17);
        assert_eq!(groups["t45"], [5, 10, 3, 3, 3, 3]);
        assert_eq!(groups["t51"], [6, 9, 4, 4, 4, 4]);
        assert_eq!(groups["t60_tesla"], [0, 10, 4, 4, 0, 0]);
        assert_eq!(groups["decapitalist"], [7, 0, 0, 0, 0, 0]);
        assert_eq!(groups["t51_nukacola"].into_iter().sum::<u8>(), 42);
        assert_eq!(groups["x01_quantum"].into_iter().sum::<u8>(), 47);
    }
}
