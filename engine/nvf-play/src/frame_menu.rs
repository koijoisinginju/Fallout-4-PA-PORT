//! Engine-owned parked-frame interaction; never queues a stock script activation.
use bevy::prelude::*;
use fnv_phys::world::FrameRegistration;
use fnv_util::words::tr;
use crate::message_menu::PanelView;
mod parts;
pub use parts::{MovePart, PartRow, PartsView};
pub(crate) use parts::{Exchange, ExchangeButton, ExchangeRoot, PAGE};

/// A current renderer + physics join, refreshed by the frame owner every update.
#[derive(Debug, PartialEq, Eq)]
pub struct Witness {
    pub reference: u32,
    pub world_epoch: u64,
    pub cell: Entity,
    pub root: Entity,
    pub anchor_bits: [u32; 7],
    pub collision: FrameRegistration,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Options,
    Inventory,
    Repair,
}

struct Open {
    witness: Witness,
    picked: bool,
    page: Page,
}

#[derive(Resource, Default)]
pub struct FrameMenu {
    owned: Option<u32>,
    spawned: Vec<u32>,
    live: Option<Witness>,
    open: Option<Open>,
    enter: Option<Open>,
    exchange: Exchange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Claim {
    Other,
    Unavailable,
    Opened,
}

impl FrameMenu {
    /// Publish no grant for a stale state, never silently adopt another target.
    pub fn publish_owners(&mut self, owned: Option<u32>, spawned: Vec<u32>, live: Option<Witness>) {
        self.owned = owned;
        self.spawned = spawned;
        self.live = live.filter(|w| self.owns(w.reference));
        if self.open.as_ref().is_some_and(|o| self.live.as_ref() != Some(&o.witness)) {
            self.open = None;
            self.exchange.reset();
        }
        if self.enter.as_ref().is_some_and(|o| self.live.as_ref() != Some(&o.witness)) {
            self.enter = None;
        }
    }

    pub(crate) fn owns(&self, reference: u32) -> bool {
        self.owned == Some(reference) || self.spawned.contains(&reference)
    }
    pub(crate) fn permits_furniture_dispatch(&self, reference:u32, confirmed_enter:bool) -> bool {
        confirmed_enter || !self.spawned.contains(&reference)
    }
    pub fn focus_reference(&self) -> Option<u32> {
        self.open.as_ref().or(self.enter.as_ref()).map(|o| o.witness.reference)
    }
    #[cfg(test)]
    fn publish(&mut self, owned: Option<u32>, live: Option<Witness>) {
        self.publish_owners(owned, Vec::new(), live);
    }
    pub(crate) fn is_open(&self) -> bool { self.open.is_some() }
    pub fn needs_witness(&self) -> bool { self.open.is_some() || self.enter.is_some() }
    pub(crate) fn cancel(&mut self) { self.open = None; self.enter = None; self.exchange.reset(); }

    pub(crate) fn claim(&mut self, reference: u32, picked: bool) -> Claim {
        if !self.owns(reference) {
            return Claim::Other;
        }
        if self.open.is_some() || self.enter.is_some() {
            return Claim::Unavailable;
        }
        if self.live.as_ref().is_none_or(|w| w.reference != reference) {
            return Claim::Unavailable;
        }
        let witness = self.live.take().expect("matching live witness");
        self.exchange.reset();
        self.open = Some(Open { witness, picked, page: Page::Options });
        Claim::Opened
    }

    /// Exactly one normal activation may be issued after the menu releases input.
    /// A different hover/target, blocked controls, or replaced owner consumes it as a refusal.
    pub(crate) fn take_enter(&mut self, picked: Option<u32>, clear: bool) -> Option<u32> {
        let open = self.enter.take()?;
        let id = open.witness.reference;
        (clear && self.live.as_ref() == Some(&open.witness)
            && same_target(id, open.picked, picked)).then_some(id)
    }

    pub(crate) fn choose(&mut self, row: usize) {
        let Some(open) = self.open.as_mut() else { return; };
        match choice(open.page, row) {
            Choice::Enter => self.enter = self.open.take(),
            Choice::Cancel => self.cancel(),
            Choice::Page(page) => {
                open.page = page;
                self.exchange.reset();
            }
            Choice::Ignore => {}
        }
    }

    pub(crate) fn panel(&self) -> Option<PanelView> {
        let (title, text, buttons) = match self.open.as_ref()?.page {
            Page::Options => ("Power armor frame", "Choose an action.", vec![tr("Enter").into(), tr("Frame inventory").into(), tr("Repair").into(), tr("Cancel").into()]),
            Page::Inventory => return None, // uses the companion-style exchange, not a message box
            Page::Repair => ("Repair", "Repairs are unavailable without an authenticated installed part and material quote. Nothing was spent.", vec![tr("Back").into(), tr("Cancel").into()]),
        };
        let text = tr(text).to_owned();
        Some(PanelView { title: Some(tr(title).into()), text, buttons, icon: None })
    }
}

const SLOTS: [&str; 6] = ["Helmet", "Torso", "Left arm", "Right arm", "Left leg", "Right leg"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice { Enter, Cancel, Page(Page), Ignore }

fn choice(page: Page, row: usize) -> Choice {
    match (page, row) {
        (Page::Options, 0) => Choice::Enter,
        (Page::Options, 1) => Choice::Page(Page::Inventory),
        (Page::Options, 2) => Choice::Page(Page::Repair),
        (Page::Options, 3) => Choice::Cancel,
        (Page::Inventory | Page::Repair, 0) => Choice::Page(Page::Options),
        (Page::Inventory | Page::Repair, 1) => Choice::Cancel,
        _ => Choice::Ignore,
    }
}

fn same_target(expected: u32, from_pick: bool, picked: Option<u32>) -> bool {
    match picked { Some(id) => id == expected, None => !from_pick }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_enter_on_option_page_can_seat() {
        assert!(choice(Page::Options, 0) == Choice::Enter);
        assert!(choice(Page::Options, 1) == Choice::Page(Page::Inventory));
        assert!(choice(Page::Options, 2) == Choice::Page(Page::Repair));
        assert!(choice(Page::Options, 3) == Choice::Cancel);
        for page in [Page::Inventory, Page::Repair] {
            assert!(choice(page, 0) == Choice::Page(Page::Options));
            assert!(choice(page, 1) == Choice::Cancel);
            assert!(choice(page, 2) == Choice::Ignore);
        }
        assert_eq!(SLOTS, ["Helmet", "Torso", "Left arm", "Right arm", "Left leg", "Right leg"]);
    }

    #[test]
    fn dropped_pick_is_not_retargeted_and_nearby_cannot_override_a_pick() {
        let a = 0x1400_0800;
        assert!(same_target(a, true, Some(a)));
        assert!(!same_target(a, true, None));
        assert!(!same_target(a, true, Some(a + 1)));
        assert!(same_target(a, false, None));
        assert!(!same_target(a, false, Some(a + 1)));
    }


    fn live_frame(reference:u32, epoch:u64) -> Witness {
        use fnv_collide::{CollisionObject, Iso, Motion, Shape};
        use fnv_phys::{PhysParams, PhysWorld, RefPose};
        let mut phys=PhysWorld::new(PhysParams::default());
        let pose=RefPose {form_id:reference,position:[1.,2.,3.],rotation:[1.,0.,0.,0.,1.,0.,0.,0.,1.],scale:1.};
        let collider=CollisionObject {node:None,node_block:0,node_transform:Iso::IDENTITY,body_transform:Iso::IDENTITY,
            motion:Motion::Static,layer:1,mass:10.,friction:0.5,restitution:0.,
            shape:Shape::Box {half_extents:[5.;3]}.into(),shell:0.,material:None,wind:false};
        assert_eq!(phys.add_ref(&pose,&[collider]).bodies,1);
        let mut world=World::new();
        Witness {reference,world_epoch:epoch,cell:world.spawn_empty().id(),root:world.spawn_empty().id(),
            anchor_bits:[0;7],collision:phys.current_frame_registration(reference).unwrap()}
    }

    #[test]
    fn spawned_owner_claims_its_own_live_witness_only() {
        let stock=0x14000800;
        let a=0xff000002;
        let b=0xff000003;
        let mut m=FrameMenu::default();
        m.publish_owners(Some(stock),vec![a,b],Some(live_frame(a,1)));
        assert!(!m.permits_furniture_dispatch(a,false));
        assert!(!m.permits_furniture_dispatch(b,false));
        assert!(m.permits_furniture_dispatch(a,true));
        assert!(m.permits_furniture_dispatch(stock,false));
        assert!(m.permits_furniture_dispatch(a+3,false));
        assert_eq!(m.claim(b,true),Claim::Unavailable);
        assert_eq!(m.claim(a+2,true),Claim::Other);
        assert_eq!(m.claim(a,true),Claim::Opened);
        m.choose(1);
        assert_eq!(m.take_enter(Some(a),true),None);
        m.choose(0); // Inventory -> options
        m.choose(2); // Repair is read-only
        assert_eq!(m.take_enter(Some(a),true),None);
        m.choose(0); // Repair -> options
        m.choose(0); // Explicit Enter is revalidated next update
        m.publish_owners(Some(stock),vec![a,b],Some(live_frame(b,2)));
        assert_eq!(m.take_enter(Some(a),true),None);
        assert_eq!(m.claim(a,true),Claim::Unavailable);
    }
    #[test]
    fn unavailable_and_foreign_owners_never_manufacture_an_enter() {
        let a = 0x1400_0800;
        let mut menu = FrameMenu::default();
        menu.publish(Some(a), None);
        assert_eq!(menu.claim(a, true), Claim::Unavailable);
        assert_eq!(menu.claim(a + 1, true), Claim::Other);
        menu.cancel();
        menu.choose(0);
        assert_eq!(menu.take_enter(Some(a), true), None);
    }
}
