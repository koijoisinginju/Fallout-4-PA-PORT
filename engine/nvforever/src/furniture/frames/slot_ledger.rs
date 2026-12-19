//! Runtime action boundary for the typed PA bag. Fallible checks precede publication.
//! Normal stock /2 has no authenticated ARMO or restored ledger; no implicit grants.
#[path = "slot_ledger_core.rs"]
mod core;
use self::core::{Command, Error, Loadout, Owner, Part, PartId, Slot};
use super::armor_ownership::{self, SavedFrame, SavedPart};
use crate::world::checked_armor_catalog::{ArmorSlot, Catalog as CheckedCatalog, Key};
use bevy::prelude::Resource;
use fnv_sim::{forms::ItemKind, FormId};
use nvf_play::{frame_menu::{MovePart, PartRow, PartsView, Witness}, sim::SimState};
use std::{collections::BTreeMap, num::NonZeroU64};

/// Parts only the checked loader may map. Definition keys are stable catalog keys,
/// never naked runtime FormIDs or a number typed into a menu.
struct Definition {
    native: FormId,
    slot: Slot,
    label: String,
}

struct Catalog {
    frame: u32,
    base: u32,
    definitions: BTreeMap<u32, Definition>,
}

impl Catalog {
    fn part(&self, s: &SimState, value: Part) -> Option<PartRow> {
        let definition = self.definitions.get(&value.definition_key)?;
        if definition.slot != value.slot || value.condition_milli > 1000
            || s.forms.sig(definition.native) != Some(*b"ARMO")
            || s.forms.get(definition.native)?.script.is_some()
            || s.world.item_override(definition.native).is_some()
            || s.world.effective_slots(definition.native) != Some(0)
        {
            return None;
        }
        let item = s.forms.item(definition.native)?;
        if item.kind != ItemKind::Armor || item.slots != Some(0)
            || !item.non_playable || !item.power_armor
        {
            return None;
        }
        Some(PartRow { id: value.id.0.get(), name: definition.label.clone(), condition_milli: value.condition_milli })
    }
}

/// Authoritative only within one already-restored solo epoch. The UI holds no copy
/// of mutable ownership. The current branch does not attach an unproven save reader.
#[derive(Resource)]
pub(crate) struct FrameParts {
    catalog: Catalog,
    owner: Owner<u32>,
    stable: Option<StableCatalog>,
}

struct StableCatalog {
    registry: std::sync::Arc<CheckedCatalog>,
    keys: BTreeMap<u32, Key>,
    next_id: u64,
}

impl FrameParts {
    fn current(&self, s: &SimState, w: &Witness) -> bool {
        s.world.created_epoch() == w.world_epoch
            && self.owner.epoch == w.world_epoch
            && self.catalog.frame == w.reference && self.owner.stock == w.reference
            && self.owner.base == self.catalog.base
            && s.present(w.reference) && self.owner.frames.contains_key(&w.reference)
            && armor_ownership::world_has_frame(&s.world,w.reference,self.catalog.base)
    }

    fn validated(&self, s: &SimState, w: &Witness) -> Result<(), Error> {
        if !self.current(s, w) { return Err(Error::RefusedRef); }
        self.owner.check()?;
        if let Some(stable) = &self.stable { stable.registry.selection_check().map_err(|_| Error::Disabled)?; }
        for p in self.owner.bag.iter().copied().chain(self.owner.frames.values().flat_map(|f| {
            match &f.loadout { Loadout::Managed(slots) => slots.as_slice(), Loadout::Legacy => &[] }
                .iter().flatten().copied()
        })) {
            if self.catalog.part(s, p).is_none() { return Err(Error::InvalidState); }
        }
        Ok(())
    }

    pub(super) fn view(&self, s: &SimState, w: &Witness) -> Option<PartsView> {
        self.validated(s, w).ok()?;
        let frame = self.owner.frames.get(&w.reference)?;
        let Loadout::Managed(slots) = &frame.loadout else { return None; };
        let installed = slots.map(|p| p.and_then(|part| self.catalog.part(s, part)));
        let mut bag: [Vec<_>; 6] = Default::default();
        for &p in &self.owner.bag {
            bag[p.slot as usize].push(self.catalog.part(s, p)?);
        }
        Some(PartsView { frame: w.reference, epoch: w.world_epoch, revision: frame.revision, installed, bag })
    }

    /// Caller refreshed this exact witness synchronously and did not yield or stage any
    /// modification to SimWorld. Failure never spends anything or creates another part.
    pub(super) fn apply(&mut self, s: &SimState, w: &Witness, request: MovePart) -> Result<(), &'static str> {
        if w.reference != request.frame || w.world_epoch != request.epoch {
            return Err("The selected frame is no longer available.");
        }
        // Rebuild from the exact current catalog, not the previously rendered rows.
        if !self.view(s, w).is_some_and(|v| v.permits(request)) {
            return Err("The part, owner or slot changed. Nothing was moved.");
        }
        if let Some(stable) = &self.stable {
            stable.registry.live_check().map_err(|_| "The verified armor catalog changed. Nothing was moved.")?;
        }
        let slot = Slot::ALL.get(usize::from(request.slot)).copied().ok_or("Invalid armor slot.")?;
        let id = |n: u64| NonZeroU64::new(n).map(PartId).ok_or("The selected part is no longer available.");
        let command = Command { epoch: request.epoch, frame: request.frame, revision: request.revision, slot,
            old: request.old.map(id).transpose()?, new: request.incoming.map(id).transpose()? };
        self.owner.exchange_admitted(command)
            .map(|_| ()).map_err(|_| "The selected part or frame changed. Nothing was moved.")
    }

}

fn armor_slot(native: ArmorSlot) -> Slot {
    Slot::ALL[native as usize]
}

impl FrameParts {
    /// Stage a new service from an immutable checked catalog and complete saved
    /// ownership. The caller must pair its eventual publication with GameSnapshot
    /// restore, and must obtain the existing exact parked witness independently.
    /// Not called by /2 or the old game save reader.
    pub(super) fn stage_from_catalog(
        registry: std::sync::Arc<CheckedCatalog>, raw: &[u8], sim: &SimState, parked: &Witness,
    ) -> Result<Self, String> {
        let staged = armor_ownership::stage(raw,&registry,&sim.world)?.into_owned();
        let mut keys = BTreeMap::new();
        let mut definitions = BTreeMap::new();
        for (ordinal,key) in registry.definition_keys().enumerate() {
            let id = u32::try_from(ordinal + 1).map_err(|e| e.to_string())?;
            let d = registry.definition(key).ok_or("checked armor definition vanished")?;
            definitions.insert(id, Definition { native:d.native, slot:armor_slot(d.slot), label:d.label.clone() });
            keys.insert(key, id);
        }
        let part = |p: SavedPart| -> Result<Part, String> {
            let id = PartId(NonZeroU64::new(p.id).ok_or("invalid part ID")?);
            let d = registry.definition(&p.definition).ok_or("saved armor definition vanished")?;
            let definition_key = *keys.get(&p.definition).ok_or("saved armor definition was not indexed")?;
            Ok(Part { id, definition_key, slot:armor_slot(d.slot), condition_milli:p.condition_milli })
        };
        let mut frames = BTreeMap::new();
        for f in staged.frames {
            let (reference,_,_) = armor_ownership::resolve_key(&registry,f.local_ref).ok_or("saved armor frame vanished")?;
            let mut slots = [None; 6];
            for (i,p) in f.slots.into_iter().enumerate() {
                slots[i] = p.map(&part).transpose()?;
            }
            frames.insert(reference, self::core::Frame { revision:f.revision, loadout:Loadout::Managed(slots) });
        }
        let bag = staged.bag.into_iter().map(part).collect::<Result<_,_>>()?;
        let base = sim.base_of(parked.reference).ok_or("parked armor frame lost its base")?.0;
        if !frames.contains_key(&parked.reference) { return Err("no saved owner for exact parked armor frame".into()); }
        let stable_keys = keys.into_iter().map(|(k,v)| (v,(*k).clone())).collect();
        let service = Self {
            catalog: Catalog { frame:parked.reference, base, definitions },
            owner: Owner { epoch:sim.world.created_epoch(), stock:parked.reference, base, frames, bag },
            stable: Some(StableCatalog { registry, keys:stable_keys, next_id:staged.next_id }),
        };
        service.validated(sim, parked).map_err(|e| format!("PA mounted owner: {e:?}"))?;
        Ok(service)
    }


    pub(super) fn transfer_receipt(&self, sim:&SimState,w:&Witness,request:MovePart)->Option<serde_json::Value> {
        let stable=self.stable.as_ref()?;
        let key=armor_ownership::key_for_reference(&stable.registry,w.reference)?;
        let dynamic=FormId(w.reference).is_dynamic();
        let frame_local=(!dynamic).then_some(key);
        let frame_spawned=dynamic.then_some(key);
        if request.frame!=w.reference || request.epoch!=w.world_epoch {return None}
        let after=self.view(sim,w)?;
        let slot=*Slot::ALL.get(usize::from(request.slot))?;
        let id=|n:u64| NonZeroU64::new(n).map(PartId).ok_or(());
        let cmd=Command {frame:request.frame,epoch:request.epoch,revision:request.revision,slot,
            old:request.old.map(id).transpose().ok()?,new:request.incoming.map(id).transpose().ok()?};
        let (installed,returned)=self.owner.committed_parts(cmd)?;
        let take=installed.is_none();
        let part=installed.or(returned)?;
        let displaced=match (installed,returned) {
            (Some(_),Some(p))=>Some(serde_json::json!({"instance":p.id.0.get(),
                "definition":stable.keys.get(&p.definition_key)?,"condition_milli":p.condition_milli,
                "from":"frame","to":"bag"})), _=>None
        };
        let definition=stable.keys.get(&part.definition_key)?;
        let (from,to)=if take {("frame","bag")} else {("bag","frame")};
        let mut receipt=serde_json::json!({
            "event":"exchange_commit","definition":definition,"instance":part.id.0.get(),"condition_milli":part.condition_milli,
            "frame_local":frame_local,"frame_spawned":frame_spawned,"frame_runtime":w.reference,"slot":request.slot,"from":from,"to":to,
            "old_revision":request.revision,"new_revision":after.revision,"world_epoch":w.world_epoch,
        });
        if let Some(displaced)=displaced {receipt["returned"]=displaced;}
        Some(receipt)
    }

    /// Capture the exact owned instance, definition provenance, CND, frame and
    /// revision. The eventual SaveBody caller must capture under the same
    /// exclusive world borrow as GameSnapshot; this method writes no files.
    pub(super) fn snapshot_for_save(&self, sim: &SimState, parked: &Witness) -> Result<Vec<u8>, String> {
        self.validated(sim, parked).map_err(|e| format!("PA save owner: {e:?}"))?;
        let stable = self.stable.as_ref().ok_or("ordinary or private demo owner cannot emit PA ownership")?;
        let part = |p: Part| -> Result<SavedPart,String> {
            let k = stable.keys.get(&p.definition_key).ok_or("PA save lost a definition key")?;
            let d = stable.registry.definition(k).ok_or("PA save lost a definition")?;
            Ok(SavedPart { id:p.id.0.get(), definition:k.clone(),
                fingerprint:d.fingerprint.clone(), condition_milli:p.condition_milli })
        };
        let mut frames = Vec::new();
        for (&reference, f) in &self.owner.frames {
            let local_ref=armor_ownership::key_for_reference(&stable.registry,reference).ok_or("PA save lost a checked frame")?;
            let (resolved,_,proof)=armor_ownership::resolve_key(&stable.registry,local_ref).ok_or("PA save lost a frame proof")?;
            if resolved!=reference {return Err("PA save found a frame alias".into());}
            let Loadout::Managed(slots) = &f.loadout else { return Err("legacy frame cannot emit PA ownership".into()); };
            let mut saved = std::array::from_fn(|_|None);
            for (i,p) in slots.iter().copied().enumerate() { saved[i]=p.map(&part).transpose()?; }
            frames.push(SavedFrame { local_ref, authored:proof.to_owned(), revision:f.revision, slots:saved });
        }
        let bag = self.owner.bag.iter().copied().map(part).collect::<Result<_,_>>()?;
        armor_ownership::encode_verified_snapshot(stable.next_id,frames,bag,&stable.registry,&sim.world)
    }
}
