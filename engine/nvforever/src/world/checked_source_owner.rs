//! Exact owned-byte witness at the final /2 load-order boundary.
//! Not admission for armor parts, placements, inventory, or effective World state.

use fnv_esm::raw::record_flags::{COMPRESSED, DELETED};
use fnv_esm::{LoadOrder, Plugin, Record, Subrecord};

const FRAME: u32 = 0x0100_0800;
const BASE: u32 = 0x0100_0801;

pub(crate) struct StockOwner<'a> {
    pub(crate) plugin: &'a Plugin,
    pub(crate) frame: u32,
    pub(crate) base: u32,
}

pub(super) fn parse_owned(bytes: Vec<u8>) -> Result<Plugin, String> {
    // Valid /2 emits an uncompressed TES4 header. Do not let a small wire
    // role trigger a larger decompression in the otherwise general parser.
    if bytes.get(..4) != Some(b"TES4".as_slice())
        || bytes.get(8..12).and_then(|r| <[u8; 4]>::try_from(r).ok())
            .is_none_or(|f| u32::from_le_bytes(f) & COMPRESSED != 0)
    {
        return Err("F4PAPORT /2 checked ESP has a malformed or compressed TES4 header".into());
    }
    // Transfer the very allocation read from the verified handle. No path
    // lookup, mmap, fresh file read, parallel parser or digest-dependent fallback.
    Plugin::parse_bytes(bytes.into(), fnv_install::fo4_port::PLUGIN.into())
        .map_err(|e| format!("F4PAPORT /2 checked ESP cannot be parsed: {e}"))
}

pub(super) fn same_parse(witness: &Record, candidate: &Plugin) -> bool {
    // The cloned TES4 raw Bytes keeps this exact allocation alive while the
    // plugin is moved/filtered; independently parsed equal bytes cannot alias it.
    let a: &[u8] = witness.raw.as_ref();
    let b: &[u8] = candidate.header_record().raw.as_ref();
    !a.is_empty() && std::ptr::eq(a, b)
}

pub(super) fn winning<'a>(lo: &LoadOrder<'a>, slot: usize, wire: u32, tag: &[u8; 4]) -> Result<(u32, &'a Record), String> {
    let global = lo.to_global(slot, wire).ok_or("F4PAPORT /2 could not remap the checked stock ID")?;
    let (plugin, record) = lo.winner(global).ok_or("F4PAPORT /2 checked stock winner is missing")?;
    if !std::ptr::eq(plugin, &lo.plugins[slot]) || lo.to_local(slot, global) != Some(wire)
        || record.header.form_id != wire || &record.header.sig != tag
        || record.header.flags & (COMPRESSED | DELETED) != 0
        || lo.records[slot].iter().filter(|r| lo.to_global(slot, r.header.form_id) == Some(global)).count() != 1
    {
        return Err("F4PAPORT /2 checked stock winner is overridden, ambiguous or unrelated".into());
    }
    Ok((global, record))
}

pub(super) fn one_field<'a>(fields: &'a [Subrecord], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let mut matches = fields.iter().filter(|r| &r.sig == tag);
    let datum = &matches.next()?.data;
    matches.next().is_none().then_some(datum.as_slice())
}

pub(super) fn prove<'a>(lo: &LoadOrder<'a>, witness: &Record) -> Result<StockOwner<'a>, String> {
    let mut sources = lo.plugins.iter().enumerate().filter(|(_, plugin)| same_parse(witness, plugin));
    let (slot, plugin) = sources.next().ok_or("F4PAPORT /2 did not retain the exact parsed ESP owner")?;
    if sources.next().is_some() || plugin.header.is_master() || plugin.self_index() != 1
        || plugin.header.masters[0].name != "FalloutNV.esm"
        || lo.records[slot].iter().any(|r| &r.header.sig == b"ARMO")
    {
        return Err("F4PAPORT /2 checked ESP has an unsupported stock namespace or armor record".into());
    }
    let (frame, frame_rec) = winning(lo, slot, FRAME, b"REFR")?;
    let (base, base_rec) = winning(lo, slot, BASE, b"FURN")?;
    let frame_fields = frame_rec.subrecords().map_err(|e| e.to_string())?;
    let base_fields = base_rec.subrecords().map_err(|e| e.to_string())?;
    let link = one_field(&frame_fields, b"NAME").and_then(|r| <[u8; 4]>::try_from(r).ok()).map(u32::from_le_bytes);
    if one_field(&frame_fields, b"EDID") != Some(b"T45StockFrameRef\0".as_slice())
        || one_field(&base_fields, b"EDID") != Some(b"T45StockFrameProbe\0".as_slice())
        || link != Some(BASE) || link.and_then(|r| lo.to_global(slot, r)) != Some(base)
    {
        return Err("F4PAPORT /2 checked stock frame does not link to its own winning base".into());
    }
    Ok(StockOwner { plugin, frame, base })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_esm::raw::write_subrecords;

    fn sub(sig: &[u8; 4], data: &[u8]) -> Subrecord {
        Subrecord { sig: *sig, data: data.to_vec(), extended: false }
    }

    fn row(sig: &[u8; 4], flags: u32, wire: u32, fields: &[Subrecord]) -> Vec<u8> {
        let payload = write_subrecords(fields);
        [sig.as_slice(), &(payload.len() as u32).to_le_bytes(), &flags.to_le_bytes(),
            &wire.to_le_bytes(), &[0; 4], &15u16.to_le_bytes(), &[0; 2], &payload].concat()
    }

    fn bytes(masters: &[&str], records: &[Vec<u8>]) -> Vec<u8> {
        let mut fields = vec![sub(b"HEDR", &[1.34f32.to_le_bytes(), (records.len() as u32).to_le_bytes(),
            0x807u32.to_le_bytes()].concat())];
        for name in masters {
            let mut z = name.as_bytes().to_vec();
            z.push(0);
            fields.push(sub(b"MAST", &z));
            fields.push(sub(b"DATA", &[0; 8]));
        }
        let mut data = row(b"TES4", 0, 0, &fields);
        for record in records {
            data.extend_from_slice(record);
        }
        data
    }

    fn reference(wire: u32, base: u32) -> Vec<u8> {
        row(b"REFR", 0, wire, &[sub(b"EDID", b"T45StockFrameRef\0"), sub(b"NAME", &base.to_le_bytes())])
    }

    fn furniture(wire: u32) -> Vec<u8> {
        row(b"FURN", 0, wire, &[sub(b"EDID", b"T45StockFrameProbe\0")])
    }

    fn master() -> Plugin {
        Plugin::parse(&bytes(&[], &[furniture(0x0000_0801)]), "FalloutNV.esm".into()).unwrap()
    }

    fn source(records: &[Vec<u8>]) -> Plugin {
        parse_owned(bytes(&["FalloutNV.esm"], records)).unwrap()
    }

    #[test]
    fn owned_parse_preserves_exact_stock_owner_in_the_native_load_order() {
        let records = [reference(FRAME, BASE), furniture(BASE)];
        let exact = source(&records);
        let witness = exact.header_record().clone();
        let independent = source(&records); // exact same bytes/name, distinct allocation
        let decoy = Plugin::parse(&bytes(&["FalloutNV.esm"], &records), "Lookalike.esp".into()).unwrap();
        let earlier = Plugin::parse(&bytes(&[], &[]), "Earlier.esm".into()).unwrap();
        let (plugins, rejected) = fnv_esm::loadorder::drop_unloadable(vec![master(), earlier, exact, decoy]);
        assert!(rejected.is_empty());
        let lo = LoadOrder::new(&plugins).unwrap();
        let proved = prove(&lo, &witness).unwrap();
        assert_eq!((proved.frame, proved.base), (0x0200_0800, 0x0200_0801));
        assert!(std::ptr::eq(proved.plugin, &plugins[2]));
        assert_eq!(lo.to_global(3, FRAME), Some(0x0300_0800));
        assert!(prove(&lo, independent.header_record()).is_err());
    }

    #[test]
    fn foreign_same_namespace_winner_refuses_even_with_identical_stock_wire_fields() {
        let exact = source(&[reference(FRAME, BASE), furniture(BASE)]);
        let witness = exact.header_record().clone();
        // Local index 1 now denotes the second master (the checked ESP), not this plugin.
        let override_esp = Plugin::parse(&bytes(&["FalloutNV.esm", "F4PAPORT.esp"],
            &[reference(FRAME, BASE)]), "Override.esp".into()).unwrap();
        let plugins = [master(), exact, override_esp];
        let lo = LoadOrder::new(&plugins).unwrap();
        assert_eq!(lo.winner(0x0100_0800).unwrap().0.name.as_str(), "Override.esp");
        assert!(prove(&lo, &witness).err().unwrap().contains("overridden"));
    }

    #[test]
    fn unrelated_remap_alias_duplicate_and_new_armor_are_not_stock_proof() {
        let cases = [
            (vec![reference(FRAME, 0x0000_0801), furniture(BASE)], "does not link"),
            (vec![reference(0x1200_0800, BASE), furniture(BASE)], "unrelated"),
            (vec![reference(FRAME, BASE), reference(0x1200_0800, BASE), furniture(BASE)], "ambiguous"),
            (vec![reference(FRAME, BASE), furniture(BASE), row(b"ARMO", 0, 0x0100_0900, &[])], "armor record"),
            (vec![reference(FRAME, BASE)], "missing"),
        ];
        for (records, expected) in cases {
            let exact = source(&records);
            let witness = exact.header_record().clone();
            let plugins = [master(), exact];
            let lo = LoadOrder::new(&plugins).unwrap();
            assert!(prove(&lo, &witness).err().unwrap().contains(expected), "{expected}");
        }
    }

    #[test]
    fn parse_owned_rejects_malformed_or_compressed_esp_bytes() {
        let valid = bytes(&["FalloutNV.esm"], &[reference(FRAME, BASE), furniture(BASE)]);
        let mut truncated = valid.clone();
        truncated.pop();
        assert!(parse_owned(truncated).is_err());
        let mut compressed = valid;
        compressed[8..12].copy_from_slice(&COMPRESSED.to_le_bytes());
        assert!(parse_owned(compressed).err().unwrap().contains("compressed"));
        assert!(parse_owned(b"not a TES4 file".to_vec()).is_err());
    }
}
