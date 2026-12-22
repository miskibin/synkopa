//! Where an effect lives, by id.
//!
//! Effects are reached two ways, and callers say which one they mean:
//!
//! - **Addressable**: every effect the project can name by id, the modules inside a Patcher
//!   (#679) included. [`Project::locate_fx`], [`Project::locate_fx_mut`],
//!   [`Project::addressable_fx`] and [`Project::for_each_addressable_mut`] answer for lookups by
//!   identity: id collisions, error and key bookkeeping, "is this effect still in the project".
//! - **Slot**: an effect that sits directly in an insert's serial chain, with its position.
//!   [`Project::fx_slot`], [`Project::fx_slot_mut`] and [`Project::chain_fx`] answer for the
//!   chain itself: moving, removing and inserting slots, sidechain selection on an insert,
//!   saving a chain, and the processors the graph builds per slot. They never look inside a
//!   Patcher.
//!
//! An effect inside a Patcher has [`FxAt::owner`] set to the Patcher's id; `insert` and `slot`
//! then name where that Patcher sits.

use crate::model::{Fx, Id, Insert, Project};

/// An effect found by id, read-only.
#[derive(Clone, Copy, Debug)]
pub struct FxAt<'a> {
    /// The insert whose chain holds the effect (or the Patcher that holds it).
    pub insert: &'a Insert,
    /// The insert's position in [`Project::inserts`]. Insert ids are meant to be unique, but
    /// a scripted project may repeat one: the position always names this insert.
    pub pos: usize,
    /// The position in `insert.fx` of the slot that is, or holds, the effect.
    pub slot: usize,
    /// The Patcher slot that holds this effect, when it is not a slot itself.
    pub owner: Option<Id>,
    /// With `owner`: the effect's position in the Patcher's modules.
    pub module: Option<usize>,
    pub fx: &'a Fx,
}

/// An effect found by id, to change in place. Holds the insert's id, not the insert, so the
/// effect can be borrowed mutably.
#[derive(Debug)]
pub struct FxAtMut<'a> {
    pub insert: Id,
    pub pos: usize,
    pub slot: usize,
    pub owner: Option<Id>,
    pub module: Option<usize>,
    pub fx: &'a mut Fx,
}

impl<'a> FxAt<'a> {
    fn slot_of(pos: usize, insert: &'a Insert, slot: usize) -> Self {
        FxAt { insert, pos, slot, owner: None, module: None, fx: &insert.fx[slot] }
    }

    /// Whether automation or a controller may drive the latency parameter `param` here: one with
    /// bounded steps, on an effect in the chain. A Patcher lines its branches up when it is
    /// built, so a module's delay cannot follow an envelope.
    pub fn latency_automatable(&self, param: &str) -> bool {
        self.owner.is_none() && crate::catalog::latency_automatable(self.fx.kind, param)
    }

    /// The slot and the modules it holds, the slot first.
    fn with_modules(self) -> impl Iterator<Item = FxAt<'a>> {
        let inner = self.fx.patch.iter().flat_map(move |p| {
            p.modules.iter().enumerate().map(move |(i, m)| FxAt { owner: Some(self.fx.id), module: Some(i), fx: &m.fx, ..self })
        });
        std::iter::once(self).chain(inner)
    }
}

impl Project {
    /// The slot in an insert's chain whose effect has this id. Slot-only: it does not look
    /// inside a Patcher. Use it for operations on the chain (move, remove, put in place).
    pub fn fx_slot(&self, fx_id: Id) -> Option<FxAt<'_>> {
        self.chain_fx().find(|at| at.fx.id == fx_id)
    }

    /// [`Project::fx_slot`], to change the slot's effect in place.
    pub fn fx_slot_mut(&mut self, fx_id: Id) -> Option<FxAtMut<'_>> {
        let (pos, slot) = self.fx_slot(fx_id).map(|at| (at.pos, at.slot))?;
        let m = &mut self.inserts[pos];
        Some(FxAtMut { insert: m.id, pos, slot, owner: None, module: None, fx: &mut m.fx[slot] })
    }

    /// Every slot effect, insert by insert in project order and slot by slot in chain order.
    pub fn chain_fx(&self) -> impl Iterator<Item = FxAt<'_>> {
        self.inserts.iter().enumerate().flat_map(|(pos, m)| (0..m.fx.len()).map(move |slot| FxAt::slot_of(pos, m, slot)))
    }

    /// Any effect the project can address by this id. An id that names an effect inside a
    /// Patcher and also something else (a file written by hand, or broken) is ambiguous: it
    /// resolves to nothing, so no edit lands on the wrong effect. Two slots that share an id
    /// resolve to the first, as they always have.
    pub fn locate_fx(&self, fx_id: Id) -> Option<FxAt<'_>> {
        let mut hits = self.addressable_fx().filter(|at| at.fx.id == fx_id);
        let first = hits.next()?;
        let inner = first.owner.is_some();
        if hits.any(|at| inner || at.owner.is_some()) {
            return None;
        }
        Some(first)
    }

    /// [`Project::locate_fx`], to change the effect in place.
    pub fn locate_fx_mut(&mut self, fx_id: Id) -> Option<FxAtMut<'_>> {
        let at = self.locate_fx(fx_id)?;
        let (pos, slot, owner, module) = (at.pos, at.slot, at.owner, at.module);
        let m = &mut self.inserts[pos];
        let insert = m.id;
        let fx = match module {
            None => &mut m.fx[slot],
            Some(i) => &mut m.fx[slot].patch.as_mut()?.modules[i].fx,
        };
        Some(FxAtMut { insert, pos, slot, owner, module, fx })
    }

    /// Every addressable effect, insert by insert in project order and slot by slot in chain
    /// order, a Patcher's modules right after it in map order.
    pub fn addressable_fx(&self) -> impl Iterator<Item = FxAt<'_>> {
        self.chain_fx().flat_map(FxAt::with_modules)
    }

    /// Calls `f` for every addressable effect, in [`Project::addressable_fx`] order, to change
    /// it in place. (A callback, not an iterator: a Patcher and the modules inside it cannot be
    /// borrowed mutably at once.)
    pub fn for_each_addressable_mut(&mut self, mut f: impl FnMut(FxAtMut<'_>)) {
        for (pos, m) in self.inserts.iter_mut().enumerate() {
            let insert = m.id;
            for (slot, fx) in m.fx.iter_mut().enumerate() {
                let owner = fx.id;
                f(FxAtMut { insert, pos, slot, owner: None, module: None, fx: &mut *fx });
                if let Some(p) = fx.patch.as_mut() {
                    for (i, md) in p.modules.iter_mut().enumerate() {
                        f(FxAtMut { insert, pos, slot, owner: Some(owner), module: Some(i), fx: &mut md.fx });
                    }
                }
            }
        }
    }

    /// The insert and slot effect with this id: [`Project::fx_slot`] in the shape callers
    /// have used since before it existed. Slot-only, like it.
    pub fn find_fx(&self, fx_id: Id) -> Option<(&Insert, &Fx)> {
        self.fx_slot(fx_id).map(|at| (at.insert, at.fx))
    }
}

#[cfg(test)]
mod tests {
    use crate::catalog::new_fx;
    use crate::model::{Fx, FxKind, Id, Insert, Patch, PatchModule, Project};

    fn fx(id: Id, kind: FxKind) -> Fx {
        new_fx(id, kind, 120.0)
    }

    fn patcher(id: Id, modules: &[(Id, FxKind)]) -> Fx {
        let mut f = fx(id, FxKind::Patcher);
        let mut p = Patch::passthrough(id + 100);
        p.modules = modules.iter().map(|&(m, k)| PatchModule { fx: fx(m, k), label: String::new(), x: 0.0, y: 0.0 }).collect();
        f.patch = Some(p);
        f
    }

    fn project() -> Project {
        let mut p = Project::empty();
        let base = p.inserts[0].clone();
        let insert = |id: Id, fx: Vec<Fx>| Insert { id, fx, ..base.clone() };
        p.inserts = vec![
            insert(0, vec![fx(10, FxKind::Eq), fx(11, FxKind::Comp)]),
            insert(1, vec![]),
            insert(2, vec![fx(20, FxKind::Reverb), fx(21, FxKind::Delay), fx(22, FxKind::Eq)]),
        ];
        p
    }

    /// `project()` with a Patcher (30, holding 31 and 32) between 20 and 21 on insert 2.
    fn patched() -> Project {
        let mut p = project();
        p.inserts[2].fx.insert(1, patcher(30, &[(31, FxKind::Sat), (32, FxKind::Delay)]));
        p
    }

    #[test]
    fn slot_lookup_names_insert_and_position() {
        let p = project();
        let at = p.fx_slot(21).unwrap();
        assert_eq!((at.insert.id, at.pos, at.slot, at.owner, at.fx.kind), (2, 2, 1, None, FxKind::Delay));
        let at = p.fx_slot(10).unwrap();
        assert_eq!((at.insert.id, at.pos, at.slot), (0, 0, 0));
    }

    #[test]
    fn missing_ids_are_none_everywhere() {
        let mut p = patched();
        for id in [0, 1, 2, 12, 99, 130] {
            assert!(p.fx_slot(id).is_none(), "slot {id}");
            assert!(p.fx_slot_mut(id).is_none(), "slot mut {id}");
            assert!(p.locate_fx(id).is_none(), "locate {id}");
            assert!(p.locate_fx_mut(id).is_none(), "locate mut {id}");
            assert!(p.find_fx(id).is_none(), "find {id}");
        }
        p.inserts.iter_mut().for_each(|m| m.fx.clear());
        assert_eq!(p.addressable_fx().count(), 0);
        let mut n = 0;
        p.for_each_addressable_mut(|_| n += 1);
        assert_eq!(n, 0);
    }

    #[test]
    fn mutation_changes_only_the_named_effect() {
        let mut p = patched();
        let before = p.clone();
        let at = p.fx_slot_mut(20).unwrap();
        assert_eq!((at.insert, at.pos, at.slot, at.owner), (2, 2, 0, None));
        at.fx.bypass = true;
        let at = p.locate_fx_mut(11).unwrap();
        assert_eq!((at.insert, at.slot, at.owner), (0, 1, None));
        at.fx.mix = 0.25;
        let at = p.locate_fx_mut(32).unwrap();
        assert_eq!((at.insert, at.slot, at.owner, at.module), (2, 1, Some(30), Some(1)));
        at.fx.mix = 0.5;
        assert!(p.find_fx(20).unwrap().1.bypass);
        assert_eq!(p.find_fx(11).unwrap().1.mix, 0.25);
        assert_eq!(p.locate_fx(32).unwrap().fx.mix, 0.5);
        for at in before.addressable_fx().filter(|at| ![20, 11, 32, 30].contains(&at.fx.id)) {
            assert_eq!(p.locate_fx(at.fx.id).unwrap().fx, at.fx, "effect {} changed", at.fx.id);
        }
    }

    #[test]
    fn iteration_order_is_the_old_traversal_without_patchers() {
        let mut p = project();
        let old: Vec<(u64, u64)> = p.inserts.iter().flat_map(|m| m.fx.iter().map(|f| (m.id, f.id))).collect();
        let chain: Vec<(u64, u64)> = p.chain_fx().map(|at| (at.insert.id, at.fx.id)).collect();
        let addressable: Vec<(u64, u64)> = p.addressable_fx().map(|at| (at.insert.id, at.fx.id)).collect();
        let mut addressable_mut = vec![];
        p.for_each_addressable_mut(|at| addressable_mut.push((at.insert, at.fx.id)));
        assert_eq!(chain, old);
        assert_eq!(addressable, old);
        assert_eq!(addressable_mut, old);
        let slots: Vec<usize> = p.chain_fx().map(|at| at.slot).collect();
        assert_eq!(slots, [0, 1, 0, 1, 2]);
    }

    #[test]
    fn a_patchers_modules_follow_it_and_only_addressable_lookups_see_them() {
        let mut p = patched();
        let chain: Vec<u64> = p.chain_fx().map(|at| at.fx.id).collect();
        assert_eq!(chain, [10, 11, 20, 30, 21, 22]);
        let all: Vec<(u64, Option<u64>)> = p.addressable_fx().map(|at| (at.fx.id, at.owner)).collect();
        assert_eq!(all, [(10, None), (11, None), (20, None), (30, None), (31, Some(30)), (32, Some(30)), (21, None), (22, None)]);
        let mut seen = vec![];
        p.for_each_addressable_mut(|at| seen.push((at.fx.id, at.owner)));
        assert_eq!(seen, all);
        assert!(p.fx_slot(31).is_none() && p.find_fx(31).is_none(), "slot lookups stay slot-only");
        let at = p.locate_fx(31).unwrap();
        assert_eq!((at.insert.id, at.slot, at.owner, at.module, at.fx.kind), (2, 1, Some(30), Some(0), FxKind::Sat));
        assert_eq!(p.locate_fx(30).unwrap().owner, None, "the Patcher itself is a slot");
    }

    #[test]
    fn an_id_inside_a_patcher_that_is_also_used_elsewhere_resolves_to_nothing() {
        let mut p = patched();
        p.inserts[1].fx.push(fx(31, FxKind::Eq));
        assert!(p.locate_fx(31).is_none());
        assert!(p.locate_fx_mut(31).is_none());
        assert_eq!(p.fx_slot(31).unwrap().insert.id, 1, "the slot is still a slot");
        // two slots sharing an id: the first, as before
        p.inserts[1].fx.push(fx(10, FxKind::Eq));
        assert_eq!(p.locate_fx(10).unwrap().insert.id, 0);
    }

    #[test]
    fn duplicate_insert_ids_keep_each_insert_apart() {
        let mut p = project();
        p.inserts[1].id = 2; // inserts 1 and 2 both say 2; effect 20 is on the second
        let at = p.fx_slot(20).unwrap();
        assert_eq!((at.insert.id, at.pos, at.slot), (2, 2, 0));
        let at = p.fx_slot_mut(20).unwrap();
        assert_eq!(at.pos, 2);
        at.fx.bypass = true;
        assert!(p.inserts[2].fx[0].bypass);
    }

    #[test]
    fn slot_and_addressable_agree_on_slots() {
        let p = patched();
        for at in p.chain_fx() {
            let (s, l) = (p.fx_slot(at.fx.id).unwrap(), p.locate_fx(at.fx.id).unwrap());
            assert_eq!((s.insert.id, s.slot, s.owner), (l.insert.id, l.slot, l.owner));
            assert!(std::ptr::eq(s.fx, l.fx));
            assert!(std::ptr::eq(p.find_fx(at.fx.id).unwrap().1, s.fx));
        }
    }

    #[test]
    fn mutable_iteration_reaches_every_effect() {
        let mut p = patched();
        p.for_each_addressable_mut(|at| at.fx.bypass = true);
        assert!(p.addressable_fx().all(|at| at.fx.bypass));
    }
}
