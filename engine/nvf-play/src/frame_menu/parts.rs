//! Scoped companion exchange. Never construct a vanilla Container, or send a stock pick.
use super::{FrameMenu, Page, Witness};
use bevy::prelude::*;
pub(crate) const PAGE: usize = 7;
const SLOT_COUNT: usize = 6;

#[derive(Clone, PartialEq, Eq)]
pub struct PartRow {
    pub id: u64,
    pub name: String,
    pub condition_milli: u16,
}

#[derive(Clone, PartialEq, Eq)]
pub struct PartsView {
    pub frame: u32,
    pub epoch: u64,
    pub revision: u64,
    pub installed: [Option<PartRow>; SLOT_COUNT],
    pub bag: [Vec<PartRow>; SLOT_COUNT],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovePart {
    pub frame: u32,
    pub epoch: u64,
    pub revision: u64,
    pub slot: u8,
    pub old: Option<u64>,
    pub incoming: Option<u64>,
}

impl PartsView {
    fn valid(&self) -> bool {
        let mut ids = std::collections::BTreeSet::new();
        self.installed
            .iter()
            .flatten()
            .chain(self.bag.iter().flatten())
            .all(|p| p.id != 0 && p.condition_milli <= 1000 && ids.insert(p.id))
    }

    // The exact instance and its side are checked twice, here and in the owner.
    pub fn permits(&self, m: MovePart) -> bool {
        let i = usize::from(m.slot);
        (self.frame, self.epoch, self.revision) == (m.frame, m.epoch, m.revision)
            && i < SLOT_COUNT
            && self.valid()
            && match (m.old, m.incoming) {
                (old, Some(id)) => {
                    self.installed[i].as_ref().map(|p| p.id) == old && self.bag[i].iter().any(|p| p.id == id)
                }
                (Some(id), None) => self.installed[i].as_ref().is_some_and(|p| p.id == id),
                _ => false,
            }
    }

    fn rows(&self, side: usize) -> impl Iterator<Item = (usize, &PartRow)> {
        self.bag
            .iter()
            .enumerate()
            .flat_map(|(i, b)| b.iter().map(move |p| (i, p)))
            .filter(move |_| side == 0)
            .chain(
                self.installed
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| Some((i, p.as_ref()?)))
                    .filter(move |_| side == 1),
            )
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExchangeButton {
    Back,
    Close,
    Row(usize, usize),
}

#[derive(Component)]
pub(crate) struct ExchangeRoot(pub Exchange);

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ExchangeNote {
    Changed(&'static str),
}
impl ExchangeNote {
    pub(crate) fn text(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Self::Changed(text) => fnv_util::words::tr(*text).into(),
        }
    }
}

#[derive(Default, Clone, PartialEq, Eq)]
pub(crate) struct Exchange {
    generation: u64,
    view: Option<PartsView>,
    pub side: usize,
    pub selected: [usize; 2],
    pub note: Option<ExchangeNote>,
    pending: Option<MovePart>,
}

impl Exchange {
    pub(super) fn reset(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..default()
        };
    }
    pub fn available(&self) -> bool {
        self.view.is_some()
    }
    pub fn rows(&self, side: usize) -> impl Iterator<Item = (&'static str, &PartRow)> {
        self.view
            .iter()
            .flat_map(move |v| v.rows(side))
            .map(|(i, p)| (super::SLOTS[i], p))
    }
    pub fn first(&self, side: usize) -> usize {
        self.selected[side].saturating_sub(PAGE - 1)
    }
    fn refresh(&mut self, view: Option<PartsView>) {
        let view = view.filter(PartsView::valid);
        if self.view != view {
            // An index is not an instance: removing one row can shift every
            // later item. Keep the same eligible instance in its own pane only.
            let kept: [Option<u64>; 2] = self.view.as_ref().zip(view.as_ref())
                .filter(|(old, new)| (old.frame, old.epoch) == (new.frame, new.epoch))
                .map(|(old, _)| std::array::from_fn(|s|
                    old.rows(s).nth(self.selected[s]).map(|(_, p)| p.id)))
                .unwrap_or_default();
            self.pending = None;
            self.note = None;
            self.view = view;
            for (side, id) in kept.into_iter().enumerate() {
                // If the instance left this pane or its frame changed, select
                // the first visible row deterministically, never auto-transfer.
                self.selected[side] = self.view.as_ref().zip(id)
                    .and_then(|(v, id)| v.rows(side).position(|(_, p)| p.id == id))
                    .unwrap_or(0);
            }
        }
    }
    fn pick(&mut self, side: usize, index: usize) {
        if side > 1 || self.pending.is_some() {
            return;
        }
        let Some(view) = self.view.as_ref() else {
            return;
        };
        let Some((slot, part)) = view.rows(side).nth(index) else {
            return;
        };
        self.side = side;
        self.selected[side] = index;
        let request = MovePart {
            frame: view.frame,
            epoch: view.epoch,
            revision: view.revision,
            slot: slot as u8,
            old: view.installed[slot].as_ref().map(|p| p.id),
            incoming: (side == 0).then_some(part.id),
        };
        if view.permits(request) {
            self.note = None;
            self.pending = Some(request);
        } else {
            let occupied = if side == 0 { view.installed[slot].as_ref() } else { None };
            self.note = Some(ExchangeNote::Changed("The selected part or frame changed. Nothing was moved."));
            if std::env::var_os("NVF_F4PAPORT_INVENTORY_TRACE").is_some_and(|s| s == "1") {
                eprintln!(
                    "F4PAPORT_INVENTORY selection_refused frame={:08x} epoch={} revision={} side={} slot={} selected_id={} occupied_id={:?}",
                    view.frame, view.epoch, view.revision, side, slot, part.id, occupied.map(|p| p.id),
                );
            }
        }
    }
    fn navigate(&mut self, side: usize, delta: isize) {
        self.side = side;
        let max = self.rows(side).count().saturating_sub(1);
        self.selected[side] = self.selected[side].saturating_add_signed(delta).min(max);
        self.note = None;
    }
}

impl FrameMenu {
    pub(crate) fn exchange(&self) -> Option<&Exchange> {
        self.open
            .as_ref()
            .filter(|o| o.page == Page::Inventory)
            .map(|_| &self.exchange)
    }
    pub fn publish_parts(&mut self, view: Option<PartsView>) {
        let grant = self
            .open
            .as_ref()
            .filter(|o| o.page == Page::Inventory && self.live.as_ref() == Some(&o.witness));
        self.exchange.refresh(view.filter(|v| {
            grant
                .is_some_and(|o| v.frame == o.witness.reference && v.epoch == o.witness.world_epoch)
        }));
    }
    pub fn take_part_move(&mut self, now: &Witness) -> Option<MovePart> {
        let m = self.exchange.pending.take()?;
        let open = self.open.as_ref()?;
        (open.page == Page::Inventory
            && &open.witness == now
            && self.live.as_ref() == Some(now)
            && self.owns(now.reference)
            && (now.reference, now.world_epoch) == (m.frame, m.epoch)
            && self.exchange.view.as_ref()?.permits(m))
        .then_some(m)
    }
    pub fn report_part_move(&mut self, result: Result<(), &'static str>) {
        self.exchange.note = result.err().map(ExchangeNote::Changed);
    }
    pub(crate) fn exchange_keys(
        &mut self,
        drawn: Option<&Exchange>,
        keys: &ButtonInput<KeyCode>,
        click: Option<ExchangeButton>,
        wheel: f32,
    ) {
        use KeyCode::*;
        if keys.any_just_pressed([Escape, Tab, KeyE]) {
            self.cancel();
            return;
        }
        if keys.just_pressed(Backspace) {
            self.choose(0);
            return;
        }
        if drawn.is_none() || drawn != self.exchange() {
            return;
        }
        if click == Some(ExchangeButton::Close) {
            self.cancel();
            return;
        }
        if click == Some(ExchangeButton::Back) {
            self.choose(0);
            return;
        }
        let e = &mut self.exchange;
        if e.pending.is_some() {
            return;
        }
        if let Some(ExchangeButton::Row(s, i)) = click {
            e.pick(s, i);
            return;
        }
        let s = e.side;
        if keys.any_just_pressed([ArrowLeft, KeyA]) {
            e.navigate(0, 0);
        } else if keys.any_just_pressed([ArrowRight, KeyD]) {
            e.navigate(1, 0);
        } else if keys.any_just_pressed([ArrowUp, KeyW]) || wheel > 0.0 {
            e.navigate(s, -1);
        } else if keys.any_just_pressed([ArrowDown, KeyS]) || wheel < 0.0 {
            e.navigate(s, 1);
        } else if keys.just_pressed(PageUp) {
            e.navigate(s, -(PAGE as isize));
        } else if keys.just_pressed(PageDown) {
            e.navigate(s, PAGE as isize);
        } else if keys.any_just_pressed([Enter, NumpadEnter, Space]) {
            e.pick(s, e.selected[s]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn part(id: u64) -> PartRow {
        PartRow {
            id,
            name: "T-51".into(),
            condition_milli: 373,
        }
    }
    fn view() -> PartsView {
        PartsView {
            frame: 7,
            epoch: 5,
            revision: 4,
            installed: Default::default(),
            bag: std::array::from_fn(|i| vec![part(i as u64 + 10)]),
        }
    }

    #[test]
    fn two_panes_select_exact_instances_by_side_not_label() {
        let mut e = Exchange::default();
        let mut v = view();
        v.bag[3].push(part(404));
        e.refresh(Some(v.clone()));
        e.pick(0, 4);
        let m = e.pending.take().unwrap();
        assert_eq!((m.slot, m.old, m.incoming), (3, None, Some(404)));
        v.installed[3] = v.bag[3].pop();
        v.revision += 1;
        e.refresh(Some(v));
        e.pick(0, 3);
        assert_eq!(e.pending.take().map(|m| (m.slot,m.old,m.incoming)), Some((3,Some(404),Some(13))));
        e.pick(1, 0);
        let m = e.pending.take().unwrap();
        assert_eq!(
            (m.slot, m.old, m.incoming, m.revision),
            (3, Some(404), None, 5)
        );
    }

    #[test]
    fn retain_leg_identity_after_peer_slot_swap() {
        let mut e = Exchange::default();
        let mut v = view();
        v.installed[4] = Some(PartRow { name: "T-45 Left Leg".into(), ..part(50) });
        e.refresh(Some(v.clone()));
        e.pick(0, 4);
        assert_eq!(e.pending.take().map(|m| (m.slot,m.old,m.incoming)), Some((4,Some(50),Some(14))));
        e.navigate(0, 1);
        v.installed[0] = v.bag[0].pop(); // another row shifts the right leg one position
        v.revision += 1;
        e.refresh(Some(v.clone()));
        assert_eq!(e.selected[0], 4);
        // The prior occupied left-leg hint is now irrelevant to the retained
        // right-leg selection, even though the left slot is still filled.
        assert!(e.note.is_none() && e.pending.is_none());
        e.pick(0, 4);
        assert_eq!(e.pending.take().map(|m| (m.slot, m.incoming)), Some((5, Some(15))));

        v.installed[5] = v.bag[5].pop(); // old choice leaves the bag
        v.revision += 1;
        e.refresh(Some(v));
        assert_eq!(e.selected[0], 0);
        assert!(e.pending.is_none());
    }

    #[test]
    fn stale_drawn_mouse_or_keyboard_cannot_pick_shifted_row_but_fresh_right_leg_can() {
        exact_frame_exchange(7, &[]);
    }

    #[test]
    fn spawned_frame_can_move_and_swap_its_own_parts() {
        exact_frame_exchange(0xff00_0001, &[0xff00_0001, 0xff00_0002]);
    }

    fn exact_frame_exchange(reference: u32, spawned: &[u32]) {
        use fnv_collide::{CollisionObject, Iso, Motion, Shape};
        use fnv_phys::{PhysParams, PhysWorld, RefPose};

        let mut physics = PhysWorld::new(PhysParams::default());
        let pose = RefPose { form_id: reference, position: [0.; 3],
            rotation: [1.,0.,0.,0.,1.,0.,0.,0.,1.], scale: 1. };
        let fixed = CollisionObject {
            node: None, node_block: 0, node_transform: Iso::IDENTITY, body_transform: Iso::IDENTITY,
            motion: Motion::Static, layer: 1, mass: 10., friction: 0.5, restitution: 0.,
            shape: Shape::Box { half_extents: [10.; 3] }.into(), shell: 0., material: None, wind: false,
        };
        assert_eq!(physics.add_ref(&pose, &[fixed]).bodies, 1);
        let witness = || Witness {
            reference, world_epoch: 5, cell: Entity::PLACEHOLDER, root: Entity::PLACEHOLDER,
            anchor_bits: [0; 7], collision: physics.current_frame_registration(reference).unwrap(),
        };
        let publish = |menu: &mut FrameMenu| {
            menu.publish_owners(Some(7), spawned.to_vec(), Some(witness()));
        };
        let mut menu = FrameMenu::default();
        publish(&mut menu);
        assert_eq!(menu.claim(reference, true), super::super::Claim::Opened);
        publish(&mut menu);
        menu.choose(1);

        let mut v = view();
        v.frame = reference;
        v.bag[5].push(part(88));
        v.installed[4] = Some(PartRow { name: "T-45 Left Leg".into(), ..part(50) });
        menu.publish_parts(Some(v.clone()));
        menu.exchange.navigate(0, 5); // original right leg ID 15
        let old_draw = menu.exchange().unwrap().clone();
        v.installed[0] = v.bag[0].pop();
        v.revision += 1;
        menu.publish_parts(Some(v));
        assert_eq!(menu.exchange.selected[0], 4);
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::Enter);
        menu.exchange_keys(Some(&old_draw), &keys, Some(ExchangeButton::Row(0, 5)), 0.);
        assert!(menu.take_part_move(&witness()).is_none());
        menu.exchange_keys(Some(&old_draw), &keys, None, 0.);
        assert!(menu.take_part_move(&witness()).is_none());

        let fresh = menu.exchange().unwrap().clone();
        if let Some(&sibling) = spawned.iter().find(|&&id| id != reference) {
            menu.exchange_keys(Some(&fresh), &keys, None, 0.);
            let foreign = Witness {
                reference: sibling,
                ..witness()
            };
            assert!(menu.take_part_move(&foreign).is_none());
            assert!(menu.take_part_move(&witness()).is_none());
        }
        menu.exchange_keys(Some(&fresh), &keys, None, 0.);
        let m = menu.take_part_move(&witness()).unwrap();
        assert_eq!(m.frame, reference);
        assert_eq!((m.slot, m.incoming, m.old, m.revision), (5, Some(15), None, 5));
        let fresh = menu.exchange().unwrap().clone();
        menu.exchange_keys(Some(&fresh), &ButtonInput::default(), Some(ExchangeButton::Row(0,3)),0.);
        let swap = menu.take_part_move(&witness()).unwrap();
        assert_eq!(swap.frame, reference);
        assert_eq!((swap.slot, swap.old, swap.incoming),(4,Some(50),Some(14)));

        // The owner may have staged a swap but refused publication. Republish
        // the prior canonical view; the fresh error stays on the real menu.
        let before=menu.exchange.view.as_ref().unwrap().clone();
        menu.report_part_move(Err("Publication refused. Nothing was moved."));
        publish(&mut menu);
        menu.publish_parts(Some(before.clone()));
        assert!(matches!(menu.exchange.note,
            Some(ExchangeNote::Changed("Publication refused. Nothing was moved."))));
        assert!(menu.exchange.view.as_ref()==Some(&before));
        assert!(menu.take_part_move(&witness()).is_none());
        menu.exchange.navigate(0, 1);
        assert!(menu.exchange.note.is_none());

        // A fresh note on the old revision must never carry over.
        menu.report_part_move(Err("Refusal on earlier revision."));
        let mut changed=before.clone();
        changed.revision+=1;
        menu.publish_parts(Some(changed));
        assert!(menu.exchange.note.is_none());
        menu.report_part_move(Err("Refusal on previous owner."));
        let mut foreign=before;
        foreign.frame=8;
        menu.publish_parts(Some(foreign));
        assert!(menu.exchange.note.is_none() && !menu.exchange.available());
    }

    #[test]
    fn selected_bag_part_addresses_only_its_exact_occupant_all_six_slots() {
        let mut v=view();
        for i in 0..6 {v.installed[i]=Some(part(100+i as u64));}
        let mut e=Exchange::default(); e.refresh(Some(v.clone()));
        for i in 0..6 {e.pick(0,i); let m=e.pending.take().unwrap();
            assert_eq!((m.slot,m.old,m.incoming),(i as u8,Some(100+i as u64),Some(10+i as u64)));
            assert!(!v.permits(MovePart{old:Some(99),..m}));}
    }

    #[test]
    fn reject_wrong_side_stale_revision_foreign_and_implicit_swap() {
        let v = view();
        let m = MovePart {
            frame: 7,
            epoch: 5,
            revision: 4,
            slot: 2,
            old: None,
            incoming: Some(12),
        };
        assert!(v.permits(m));
        for bad in [
            MovePart { slot: 3, ..m },
            MovePart { slot: 6, ..m },
            MovePart { frame: 8, ..m },
            MovePart { epoch: 4, ..m },
            MovePart { revision: 3, ..m },
            MovePart {
                old: Some(400),
                ..m
            },
            MovePart {
                incoming: Some(1234),
                ..m
            },
            MovePart {
                incoming: None,
                ..m
            },
        ] {
            assert!(!v.permits(bad));
        }
        let mut v = v;
        v.installed[2] = Some(part(400));
        assert!(!v.permits(m));
        assert!(v.permits(MovePart {
            old: Some(400),
            ..m
        }));
    }

    #[test]
    fn absent_duplicate_and_invalid_views_fail_closed() {
        let mut e = Exchange::default();
        e.pick(0, 0);
        assert!(e.pending.is_none() && !e.available());
        for p in [
            part(0),
            part(11),
            PartRow {
                condition_milli: 1001,
                ..part(99)
            },
        ] {
            let mut v = view();
            v.installed[0] = Some(p);
            e.refresh(Some(v));
            assert!(!e.available());
        }
    }

    #[test]
    fn navigating_does_not_move_and_refresh_or_close_discards_queued_press() {
        let mut e = Exchange::default();
        let mut v = view();
        v.bag[5].extend((90..100).map(part));
        e.refresh(Some(v.clone()));
        e.navigate(0, 99);
        assert_eq!(e.first(0), 9);
        assert!(e.pending.is_none());
        e.pick(0, 15);
        assert_eq!(e.pending.unwrap().incoming, Some(99));
        v.revision += 1;
        e.refresh(Some(v));
        assert!(e.pending.is_none());
        e.pick(0, 15);
        e.reset();
        assert!(e.pending.is_none() && !e.available());
    }
}
