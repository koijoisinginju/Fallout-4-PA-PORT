//! Admission only for a body/1 solo save with no prior port ownership evidence.
//! The ordinary load remains authoritative when typed initialization is refused.
use fnv_save::{PluginEntry, SaveHeader};
use fnv_sim::{FormId, World};
use nvf_play::save::SaveBody;
use serde_json::Value;

const PORT: &str = "F4PAPORT.esp";

#[derive(Clone, Copy)]
pub(crate) struct Admission(u8);

impl Admission {
    pub(crate) fn from_save(
        header: &SaveHeader,
        body: &SaveBody,
        current: &[PluginEntry],
    ) -> Result<Self, String> {
        if body.format != nvf_play::save::BODY_FORMAT {
            return Err("not the ordinary ledger-less save format".into());
        }
        if !header.coop.is_empty()
            || !body.engine.coop.is_empty()
            || !body.game.coop.is_empty()
            || !body.game.coop_presence.is_empty()
            || !body.game.coop_checked.is_empty()
            || !body.game.coop_checkpoint_gear.is_empty()
        {
            return Err("the saved game is not an unambiguous solo world".into());
        }
        if body.game.loading || body.game.menu.is_some() {
            return Err("the save was captured during a loading or script-menu state".into());
        }
        if body.engine.extra.keys().any(|k| ownership_extension(k))
            || body
                .game
                .sim
                .refs
                .values()
                .any(|r| r.f4pa_spawned || r.f4pa_typed_owner)
        {
            return Err(
                "the save already contains F4PAPORT lifecycle or ownership evidence".into(),
            );
        }
        let ns = saved_port_index(&header.plugins, current)?;
        // The v1 save names plugins and sizes, not package digests. Even with an exact
        // order, any saved dependency on the prior F4PAPORT namespace is a veto.
        // This includes authored runtime refs, unknown unmarked FF bases, their
        // tombstones, script variables, ordinary inventory, and dormant park records.
        let saved = serde_json::to_value(body).map_err(|e| e.to_string())?;
        if references_port(&saved, ns) {
            return Err(
                "the save refers to prior F4PAPORT content without a checked ownership ledger"
                    .into(),
            );
        }
        Ok(Self(ns))
    }

    pub(super) fn port_ref(self, id: FormId) -> bool {
        id.plugin_index() == self.0
    }

    pub(super) fn check_live(self, world: &World<'_>) -> Result<(), &'static str> {
        if world.changed().any(|(id, r)| {
            r.f4pa_spawned || r.f4pa_typed_owner || (id.is_dynamic() && self.port_ref(r.base))
        }) {
            return Err("a live created F4PAPORT frame or item makes initialization ambiguous");
        }
        Ok(())
    }
}

fn saved_port_index(old: &[PluginEntry], current: &[PluginEntry]) -> Result<u8, &'static str> {
    let port = |p: &PluginEntry| p.name.eq_ignore_ascii_case(PORT);
    let mut matches = current.iter().enumerate().filter(|(_, p)| port(p));
    let Some((idx, _)) = matches.next() else {
        return Err("no checked F4PAPORT plugin in the load order");
    };
    if idx == 0 || idx >= 0xff || matches.next().is_some() {
        return Err("ambiguous F4PAPORT plugin index");
    }
    let same = old == current;
    let only_port_appended = idx == old.len() && current.get(..idx) == Some(old);
    if !same && !(only_port_appended && current.len() == idx + 1) {
        return Err("the saved content order or plugin size differs; no ownership initialization after remapping");
    }
    Ok(idx as u8)
}

fn ownership_extension(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.starts_with("f4paport") || matches!(key.as_str(), "frame_slots" | "frame_inventory")
}

fn port_token(s: &str, ns: u8) -> bool {
    s.strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .filter(|s| s.len() == 8)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .is_some_and(|v| (v >> 24) == u32::from(ns))
}

fn port_number(n: f64, ns: u8) -> bool {
    (0.0..=f64::from(u32::MAX)).contains(&n)
        && n.fract() == 0.0
        && ((n as u32) >> 24) == u32::from(ns)
}

fn references_port(v: &Value, ns: u8) -> bool {
    match v {
        Value::Object(o) => o
            .iter()
            .any(|(k, v)| port_token(k, ns) || references_port(v, ns)),
        Value::Array(a) => a.iter().any(|v| references_port(v, ns)),
        Value::String(s) => port_token(s, ns),
        // Some engine IDs and script variables are encoded as numbers, not FormId strings.
        Value::Number(n) => n.as_f64().is_some_and(|n| port_number(n, ns)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(name: &str, size: u64) -> PluginEntry {
        PluginEntry {
            name: name.into(),
            size,
        }
    }

    #[test]
    fn same_legacy_order_or_only_the_checked_port_appended() {
        let vanilla = [plugin("FalloutNV.esm", 42), plugin("Other.esp", 43)];
        let mut current = vanilla.to_vec();
        current.push(plugin(PORT, 99));
        assert_eq!(saved_port_index(&vanilla, &current), Ok(2));
        assert_eq!(saved_port_index(&current, &current), Ok(2));
        let mut wrong_size = current.clone();
        wrong_size[2].size += 1;
        assert!(saved_port_index(&wrong_size, &current).is_err());
        assert!(saved_port_index(&vanilla[0..1], &current).is_err());
        current.swap(1, 2);
        assert!(saved_port_index(&vanilla, &current).is_err());
        current.push(plugin("f4paport.esp", 99));
        assert!(saved_port_index(&current, &current).is_err());
    }

    #[test]
    fn stock_ff_refs_and_tombstones_are_not_an_armor_dependency() {
        let world = serde_json::json!({
            "refs": {"0xFF000000":{"base":"0x0011E6E4"}},
            "deleted_created": {"0xFF000001": "0x0011E6E4"}
        });
        assert!(!references_port(&world, 0x14));
    }

    #[test]
    fn port_ref_base_tombstone_script_or_part_blocks_an_empty_seed() {
        for saved in [
            serde_json::json!({"refs":{"0x14000800":{"enabled":false}}}),
            serde_json::json!({"refs":{"0xFF000001":{"base":"0x14000801"}}}),
            serde_json::json!({"deleted_created":{"0xFF000001":"0x14000801"}}),
            serde_json::json!({"instances":[{"script": 335546374.0}]}),
            serde_json::json!({"inventory":{"stacks":[{"item":"0x1400080A"}]}}),
        ] {
            assert!(references_port(&saved, 0x14), "{saved}");
        }
        assert!(ownership_extension(
            "f4paport.authored-frame.completed-park/1"
        ));
        assert!(ownership_extension("frame_slots"));
        assert!(!ownership_extension("ai_progress"));
    }
}
