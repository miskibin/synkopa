//! A Patcher's graph as data (#679): validation, `editPatch`, and the rules every other write
//! path shares (creation by `putFx`, embedded inserts, whole-project replacement).
//!
//! A graph that breaks a rule is refused by every edit. One read from a file keeps its data and
//! is reported on its Patcher ([`problem`]), so nothing in it is lost and a valid repair can
//! still be applied; until then it passes its input through. A valid graph is processed by
//! the mixer as [`plan`] lays it out (`rt::patcher`).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::model::{
    AutoTarget, Cable, ClipKind, Fx, FxKind, Id, Patch, PatchEnd, PatchModule, Project, PATCH_MAX_CABLES, PATCH_MAX_GAIN, PATCH_MAX_MODULES,
};
use crate::ops::{Dirty, OpError};

/// Longest name a module can have on the map.
pub const LABEL_MAX_CHARS: usize = 64;

/// One change of an `editPatch` batch. A batch applies in order and is checked as a whole
/// when it ends, so a module can be added and wired in the same batch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PatchChange {
    /// A new module with a fresh id (nothing in the project uses it yet), not connected.
    Add {
        module: PatchModule,
    },
    /// A module, with every cable to or from it and every automation and MIDI binding that
    /// addresses it.
    Remove {
        id: Id,
    },
    /// Another effect in a module's place: same position, same cables (now ending at the new
    /// effect), a fresh id. What addressed the old effect goes with it: the controls differ.
    Replace {
        id: Id,
        fx: Fx,
    },
    /// A copy of a module's settings under a fresh id, not connected; by default a little
    /// below and to the right of the original.
    Duplicate {
        id: Id,
        new_id: Id,
        #[serde(default)]
        x: Option<f32>,
        #[serde(default)]
        y: Option<f32>,
    },
    /// The name shown on the map (empty: the effect's own name).
    Rename {
        id: Id,
        label: String,
    },
    /// A module's place on the map.
    Move {
        id: Id,
        x: f32,
        y: f32,
    },
    /// A new cable with a fresh id.
    Connect {
        cable: Cable,
    },
    Disconnect {
        id: Id,
    },
    /// A cable's level, linear 0..=2.
    Level {
        id: Id,
        gain: f32,
    },
    Mute {
        id: Id,
        mute: bool,
    },
}

/// How far a duplicate lands from its original by default, map units.
pub const DUPLICATE_OFFSET: f32 = 40.0;

/// Ids an effect occupies: its own and, for a Patcher, its modules' and cables'.
pub fn ids_of(fx: &Fx) -> impl Iterator<Item = Id> + '_ {
    let patch = fx.patch.iter().flat_map(|p| p.modules.iter().map(|m| m.fx.id).chain(p.cables.iter().map(|c| c.id)));
    std::iter::once(fx.id).chain(patch)
}

/// The modules' ids of a Patcher (none for any other effect).
pub fn module_ids(fx: &Fx) -> Vec<Id> {
    fx.patch.iter().flat_map(|p| p.modules.iter().map(|m| m.fx.id)).collect()
}

/// Every id the project's effects, patch cables and channels use, except those of the Patcher
/// `skip` (its own id stays in). Effects, cables and channels share one namespace: errors and
/// hosted instances are kept by these ids.
pub fn ids_outside(p: &Project, skip: Option<Id>) -> HashSet<Id> {
    let mut out: HashSet<Id> = p.channels.iter().map(|c| c.id).collect();
    for at in p.chain_fx() {
        if Some(at.fx.id) == skip {
            out.insert(at.fx.id);
        } else {
            out.extend(ids_of(at.fx));
        }
    }
    out
}

fn end_name(e: PatchEnd) -> String {
    match e {
        PatchEnd::Instrument { id } => format!("instrument strip {id}"),
        PatchEnd::Input => "From Synkopa".into(),
        PatchEnd::Output => "To Synkopa".into(),
        PatchEnd::Module { id } => format!("module {id}"),
    }
}

fn invalid(msg: impl Into<String>) -> OpError {
    OpError::Invalid(msg.into())
}

/// The rules for an effect that sits inside a Patcher, besides the slot rules
/// (`ops::validate_fx`): no Patcher in a Patcher, no sidechain from another insert.
pub fn check_module_fx(fx: &Fx) -> Result<(), OpError> {
    if fx.kind == FxKind::Patcher || fx.patch.is_some() {
        return Err(invalid("a Patcher cannot hold another Patcher"));
    }
    if fx.key.is_some() {
        return Err(invalid("an effect inside a Patcher takes no sidechain from another insert"));
    }
    Ok(())
}

/// Checks a whole graph for Patcher `owner`. `outside`: the ids the rest of the project
/// uses (none of the graph's may be among them).
pub fn validate(owner: Id, g: &Patch, outside: &HashSet<Id>) -> Result<(), OpError> {
    if g.modules.len() > PATCH_MAX_MODULES {
        return Err(invalid(format!("a Patcher holds at most {PATCH_MAX_MODULES} modules")));
    }
    if g.cables.len() > PATCH_MAX_CABLES {
        return Err(invalid(format!("a Patcher holds at most {PATCH_MAX_CABLES} cables")));
    }
    let mut seen: HashSet<Id> = HashSet::from([owner]);
    let ids = g.modules.iter().map(|m| m.fx.id).chain(g.cables.iter().map(|c| c.id));
    for id in ids {
        if !seen.insert(id) {
            return Err(invalid(format!("id {id} is used twice in Patcher {owner}")));
        }
        if outside.contains(&id) {
            return Err(invalid(format!("id {id} is already used in the project")));
        }
    }
    for m in &g.modules {
        crate::ops::validate_fx(&m.fx)?;
        check_module_fx(&m.fx)?;
        if !(m.x.is_finite() && m.y.is_finite()) {
            return Err(invalid(format!("module {} needs a finite position", m.fx.id)));
        }
        if m.label.chars().count() > LABEL_MAX_CHARS {
            return Err(invalid(format!("a module's name has at most {LABEL_MAX_CHARS} characters")));
        }
    }
    let modules: HashSet<Id> = g.modules.iter().map(|m| m.fx.id).collect();
    let mut routes: HashMap<(PatchEnd, PatchEnd), Id> = HashMap::new();
    // module -> modules it feeds, built cable by cable: the first cable that would close a
    // loop is the one reported
    let mut feeds: HashMap<Id, Vec<Id>> = HashMap::new();
    for c in &g.cables {
        if c.from == PatchEnd::Output {
            return Err(invalid(format!("cable {} starts at To Synkopa: a cable leaves From Synkopa or a module", c.id)));
        }
        if matches!(c.to, PatchEnd::Instrument { .. }) {
            return Err(invalid("an instrument is an output only"));
        }
        if c.to == PatchEnd::Input {
            return Err(invalid(format!("cable {} ends at From Synkopa: a cable reaches To Synkopa or a module", c.id)));
        }
        for e in [c.from, c.to] {
            if let Some(id) = e.module() {
                if !modules.contains(&id) {
                    return Err(OpError::Missing { what: "module", id });
                }
            }
        }
        if !(c.gain.is_finite() && (0.0..=PATCH_MAX_GAIN).contains(&c.gain)) {
            return Err(invalid(format!("cable {} needs a level from 0 to {PATCH_MAX_GAIN}", c.id)));
        }
        if let Some(other) = routes.insert((c.from, c.to), c.id) {
            return Err(invalid(format!("cables {other} and {} both connect {} to {}", c.id, end_name(c.from), end_name(c.to))));
        }
        if let (Some(a), Some(b)) = (c.from.module(), c.to.module()) {
            if a == b {
                return Err(invalid(format!("cable {} connects module {a} to itself", c.id)));
            }
            if reaches(&feeds, b, a) {
                return Err(invalid(format!("cable {} would close a loop: module {b} already feeds module {a}", c.id)));
            }
            feeds.entry(a).or_default().push(b);
        }
    }
    Ok(())
}

fn reaches(feeds: &HashMap<Id, Vec<Id>>, from: Id, to: Id) -> bool {
    let mut stack = vec![from];
    let mut seen = HashSet::new();
    while let Some(n) = stack.pop() {
        if n == to {
            return true;
        }
        if seen.insert(n) {
            stack.extend(feeds.get(&n).into_iter().flatten());
        }
    }
    false
}

/// What is wrong with Patcher `owner`'s graph in `p`, if anything: the reason a graph read
/// from a file is not used (it passes the sound through until repaired).
pub fn problem(p: &Project, owner: &Fx) -> Option<String> {
    let g = owner.patch.as_ref()?;
    validate(owner.id, g, &ids_outside(p, Some(owner.id))).err().map(|e| e.to_string())
}

/// The graph of the Patcher `owner` when it may run: valid, with every id its own in the whole
/// project ([`problem`] reports the fault otherwise, and the Patcher passes its input through).
pub fn runnable<'a>(p: &Project, owner: &'a Fx) -> Option<&'a Patch> {
    let g = owner.patch.as_ref()?;
    validate(owner.id, g, &ids_outside(p, Some(owner.id))).is_ok().then_some(g)
}

/// The Patchers of `p` that break a rule no write may bring in: a Patcher inside a Patcher, or
/// a module with a sidechain from another insert. (`Engine::set_project` refuses those; other
/// faults are reported per Patcher, as on open.)
pub fn forbidden(p: &Project) -> Result<(), OpError> {
    for at in p.chain_fx() {
        if let Some(g) = &at.fx.patch {
            if at.fx.kind != FxKind::Patcher {
                return Err(invalid("only a Patcher has `patch`"));
            }
            for m in &g.modules {
                check_module_fx(&m.fx)?;
            }
        }
    }
    Ok(())
}

/// A new Patcher `fx` (not yet in `p`): a graph is made when none is given, a given one is
/// checked. Returns the effect to store; the caller advances the id counter past every id in
/// it.
/// `outside`: the ids already taken.
pub fn create(p: &Project, mut fx: Fx, outside: &HashSet<Id>) -> Result<Fx, OpError> {
    if outside.contains(&fx.id) {
        return Err(invalid(format!("id {} is already used in the project", fx.id)));
    }
    if fx.patch.is_none() {
        // the owner's id is taken first; the first cable gets the next one
        let cable = p.next_id.max(fx.id + 1);
        fx.patch = Some(Patch::passthrough(cable));
    }
    validate(fx.id, fx.patch.as_ref().unwrap(), outside)?;
    Ok(fx)
}

/// Leaves out a graph's hosted plugins and their cables (an embedded insert brings no hosted
/// instance: those are added with `putFx`, which vets them).
pub fn drop_hosted(g: &mut Patch) {
    let gone: HashSet<Id> = g.modules.iter().filter(|m| m.fx.kind == FxKind::Plugin).map(|m| m.fx.id).collect();
    if gone.is_empty() {
        return;
    }
    g.modules.retain(|m| !gone.contains(&m.fx.id));
    g.cables.retain(|c| ![c.from, c.to].iter().any(|e| e.module().is_some_and(|id| gone.contains(&id))));
}

/// Ids of every effect inside a Patcher, in any insert.
pub fn inner_ids(p: &Project) -> HashSet<Id> {
    p.chain_fx().flat_map(|at| module_ids(at.fx)).collect()
}

/// Drops what addresses the effects `ids` by id (automation lanes with their clips, project
/// MIDI bindings): they are gone, or their controls are not the same anymore.
pub fn drop_fx_targets(p: &mut Project, ids: &HashSet<Id>) {
    if ids.is_empty() {
        return;
    }
    let hit = |t: &AutoTarget| match t {
        AutoTarget::Fx { fx_id, .. } | AutoTarget::Mix { fx_id } | AutoTarget::Plugin { fx_id, .. } => ids.contains(fx_id),
        _ => false,
    };
    let gone: HashSet<Id> = p.automations.iter().filter(|a| hit(&a.target)).map(|a| a.id).collect();
    if !gone.is_empty() {
        p.automations.retain(|a| !gone.contains(&a.id));
        p.clips.retain(|c| !(c.kind == ClipKind::Auto && gone.contains(&c.source)));
    }
    p.cc_maps.retain(|m| !hit(&m.target));
}

fn module_mut(g: &mut Patch, id: Id) -> Result<&mut PatchModule, OpError> {
    g.modules.iter_mut().find(|m| m.fx.id == id).ok_or(OpError::Missing { what: "module", id })
}

fn cable_mut(g: &mut Patch, id: Id) -> Result<&mut Cable, OpError> {
    g.cables.iter_mut().find(|c| c.id == id).ok_or(OpError::Missing { what: "cable", id })
}

/// `editPatch`: applies `changes` to Patcher `patcher_id`'s graph as one edit, or refuses the
/// whole batch.
pub fn edit(p: &mut Project, patcher_id: Id, changes: &[PatchChange]) -> Result<Dirty, OpError> {
    let Some(owner) = p.fx_slot(patcher_id) else {
        if let Some(at) = p.locate_fx(patcher_id) {
            return Err(invalid(format!(
                "effect {patcher_id} is inside Patcher {}: a Patcher cannot hold another Patcher",
                at.owner.unwrap_or_default()
            )));
        }
        return Err(OpError::Missing { what: "effect", id: patcher_id });
    };
    if owner.fx.kind != FxKind::Patcher {
        return Err(invalid(format!("effect {patcher_id} is not a Patcher")));
    }
    // ids in use before the batch: a new module or cable takes none of them, not even one
    // this batch removes (an id is never handed out twice)
    let before: HashSet<Id> = ids_outside(p, None).into_iter().chain(ids_of(owner.fx)).collect();
    let mut g = owner.fx.patch.clone().unwrap_or_default();
    let mut d = Dirty::default();
    let mut fresh: Vec<Id> = vec![];
    for ch in changes {
        match ch {
            PatchChange::Add { module } => {
                fresh.push(module.fx.id);
                g.modules.push(module.clone());
                d.mixer = true;
            }
            PatchChange::Remove { id } => {
                let i = g.modules.iter().position(|m| m.fx.id == *id).ok_or(OpError::Missing { what: "module", id: *id })?;
                g.modules.remove(i);
                let end = PatchEnd::Module { id: *id };
                g.cables.retain(|c| c.from != end && c.to != end);
                d.mixer = true;
            }
            PatchChange::Replace { id, fx } => {
                if fx.id == *id {
                    return Err(invalid(format!("a replacement takes a new id (module {id} keeps its own until it is gone)")));
                }
                let m = module_mut(&mut g, *id)?;
                m.fx = fx.clone();
                m.label.clear();
                let (old, new) = (PatchEnd::Module { id: *id }, PatchEnd::Module { id: fx.id });
                for c in &mut g.cables {
                    if c.from == old {
                        c.from = new;
                    }
                    if c.to == old {
                        c.to = new;
                    }
                }
                fresh.push(fx.id);
                d.mixer = true;
            }
            PatchChange::Duplicate { id, new_id, x, y } => {
                let m = module_mut(&mut g, *id)?;
                let mut copy = m.clone();
                copy.fx.id = *new_id;
                copy.x = x.unwrap_or(m.x + DUPLICATE_OFFSET);
                copy.y = y.unwrap_or(m.y + DUPLICATE_OFFSET);
                g.modules.push(copy);
                fresh.push(*new_id);
                d.mixer = true;
            }
            PatchChange::Rename { id, label } => module_mut(&mut g, *id)?.label = label.clone(),
            PatchChange::Move { id, x, y } => {
                let m = module_mut(&mut g, *id)?;
                (m.x, m.y) = (*x, *y);
            }
            PatchChange::Connect { cable } => {
                fresh.push(cable.id);
                g.cables.push(cable.clone());
                d.mixer = true;
            }
            PatchChange::Disconnect { id } => {
                let i = g.cables.iter().position(|c| c.id == *id).ok_or(OpError::Missing { what: "cable", id: *id })?;
                g.cables.remove(i);
                d.mixer = true;
            }
            PatchChange::Level { id, gain } => {
                cable_mut(&mut g, *id)?.gain = *gain;
                d.params = true;
            }
            PatchChange::Mute { id, mute } => {
                cable_mut(&mut g, *id)?.mute = *mute;
                d.params = true;
            }
        }
    }
    if let Some(id) = fresh.iter().find(|id| before.contains(id)) {
        return Err(invalid(format!("id {id} is already used in the project")));
    }
    validate(patcher_id, &g, &ids_outside(p, Some(patcher_id)))?;
    let top = g.modules.iter().map(|m| m.fx.id).chain(g.cables.iter().map(|c| c.id)).max();
    p.fx_slot_mut(patcher_id).unwrap().fx.patch = Some(g);
    if let Some(top) = top {
        p.next_id = p.next_id.max(top + 1);
    }
    Ok(d)
}

/// Most delay the cables of one Patcher may hold for compensation, in seconds of audio at the
/// running rate (every cable's line counted). Past it the graph is not run: its owner reports
/// the error and passes the sound through, its data kept.
pub const PATCH_MAX_DELAY_S: f32 = 20.0;

/// How a valid graph is run: which modules and cables carry sound from From Synkopa to To
/// Synkopa, in what order, and how much each cable delays to line its branch up with the
/// latest one arriving at the same input (the mixer's longest-arrival rule, inside a patch).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Indices into `modules` of the modules on a From → To path, each after every module
    /// feeding it. Modules off every such path do not run: nothing they make is heard.
    pub order: Vec<usize>,
    /// Per cable (indices into `cables`): `Some(delay)` for a cable on a From → To path, the
    /// samples it delays by; `None` for one that carries nothing to the output.
    pub delay: Vec<Option<usize>>,
    /// Samples from the patch's input to its output: the latest arrival at To Synkopa.
    pub latency: usize,
    /// Some cable reaches To Synkopa from From Synkopa. A valid graph without such a route
    /// is silent.
    pub routed: bool,
}

impl Plan {
    /// Samples of compensation delay every cable together holds.
    pub fn delay_total(&self) -> usize {
        self.delay.iter().flatten().sum()
    }
}

/// Lays out a valid graph (see [`validate`]). `latency` is each module's own delay, as the
/// slot rules compute it (0 when bypassed or not loaded).
pub fn plan(g: &Patch, latency: impl Fn(&Fx) -> usize) -> Plan {
    let n = g.modules.len();
    let index: HashMap<Id, usize> = g.modules.iter().enumerate().map(|(i, m)| (m.fx.id, i)).collect();
    let at = |e: PatchEnd| e.module().and_then(|id| index.get(&id).copied());
    // forward from From Synkopa and backward from To Synkopa, over every cable (a muted cable
    // still carries its branch: unmuting it must not re-plan the compensation)
    let mut fed = vec![false; n];
    let mut feeds_out = vec![false; n];
    let mut changed = true;
    while changed {
        changed = false;
        for c in &g.cables {
            let src_fed = match c.from {
                PatchEnd::Input | PatchEnd::Instrument { .. } => true,
                e => at(e).is_some_and(|i| fed[i]),
            };
            if let (true, Some(j)) = (src_fed, at(c.to)) {
                if !fed[j] {
                    fed[j] = true;
                    changed = true;
                }
            }
            let dst_out = match c.to {
                PatchEnd::Output => true,
                e => at(e).is_some_and(|j| feeds_out[j]),
            };
            if let (true, Some(i)) = (dst_out, at(c.from)) {
                if !feeds_out[i] {
                    feeds_out[i] = true;
                    changed = true;
                }
            }
        }
    }
    let live_mod = |i: usize| fed[i] && feeds_out[i];
    let live_end = |e: PatchEnd| match e {
        PatchEnd::Input | PatchEnd::Instrument { .. } | PatchEnd::Output => true,
        e => at(e).is_some_and(live_mod),
    };
    let live_cable: Vec<bool> = g.cables.iter().map(|c| live_end(c.from) && live_end(c.to)).collect();
    // Kahn's order over the live part (the graph is acyclic, so every live module comes out)
    let mut indeg = vec![0usize; n];
    for (c, _) in g.cables.iter().zip(&live_cable).filter(|(c, &l)| l && at(c.from).is_some()) {
        if let Some(j) = at(c.to) {
            indeg[j] += 1;
        }
    }
    let mut ready: Vec<usize> = (0..n).filter(|&i| live_mod(i) && indeg[i] == 0).collect();
    let mut order = Vec::with_capacity(n);
    while let Some(i) = ready.first().copied() {
        ready.remove(0);
        order.push(i);
        for (c, _) in g.cables.iter().zip(&live_cable).filter(|(c, &l)| l && at(c.from) == Some(i)) {
            if let Some(j) = at(c.to) {
                indeg[j] -= 1;
                if indeg[j] == 0 {
                    ready.push(j);
                }
            }
        }
    }
    // arrival of each module's output, then each input's latest arrival
    let mut arr_in = vec![0usize; n];
    let mut arr_out = vec![0usize; n];
    let src_arr = |e: PatchEnd, arr_out: &[usize]| match e {
        PatchEnd::Input => 0,
        e => at(e).map(|i| arr_out[i]).unwrap_or(0),
    };
    for &i in &order {
        let id = g.modules[i].fx.id;
        arr_in[i] = g
            .cables
            .iter()
            .zip(&live_cable)
            .filter(|(c, &l)| l && c.to.module() == Some(id))
            .map(|(c, _)| src_arr(c.from, &arr_out))
            .max()
            .unwrap_or(0);
        arr_out[i] = arr_in[i] + latency(&g.modules[i].fx);
    }
    let into_out = g.cables.iter().zip(&live_cable).filter(|(c, &l)| l && c.to == PatchEnd::Output);
    let routed = into_out.clone().count() > 0;
    let at_out = into_out.map(|(c, _)| src_arr(c.from, &arr_out)).max().unwrap_or(0);
    let delay = g
        .cables
        .iter()
        .zip(&live_cable)
        .map(|(c, &l)| {
            l.then(|| {
                let arrive = match c.to {
                    PatchEnd::Output => at_out,
                    e => at(e).map(|j| arr_in[j]).unwrap_or(0),
                };
                arrive - src_arr(c.from, &arr_out)
            })
        })
        .collect();
    Plan { order, delay, latency: if routed { at_out } else { 0 }, routed }
}

/// The delay a Patcher adds to its insert: `None` when its graph is not run (a broken one, or
/// one past the delay budget), which passes the sound through without delay.
pub fn latency(p: &Project, fx: &Fx, sr: f32, module_latency: impl Fn(&Fx) -> usize) -> Option<usize> {
    if fx.bypass {
        return None;
    }
    let g = runnable(p, fx)?;
    let plan = plan(g, module_latency);
    (plan.delay_total() <= budget(sr)).then_some(plan.latency)
}

/// [`PATCH_MAX_DELAY_S`] in samples at `sr`.
pub fn budget(sr: f32) -> usize {
    (PATCH_MAX_DELAY_S * sr.max(1.0)) as usize
}

/// The graph that plays, at its output, exactly what `module` hears at its inlet: the modules
/// upstream of it and their cables, with the cables into `module` ending at the output instead.
/// The output's arrival is then the module's compensated inlet, branches lined up the same
/// way. For an effect's input render (Listen) on a module.
pub fn heard_by(g: &Patch, module: Id) -> Patch {
    let mut up: HashSet<Id> = HashSet::new();
    let mut todo = vec![module];
    while let Some(id) = todo.pop() {
        for c in &g.cables {
            if let (PatchEnd::Module { id: to }, PatchEnd::Module { id: from }) = (c.to, c.from) {
                if to == id && from != module && up.insert(from) {
                    todo.push(from);
                }
            }
        }
    }
    let keeps = |e: PatchEnd| match e {
        PatchEnd::Input | PatchEnd::Instrument { .. } => true,
        PatchEnd::Module { id } => up.contains(&id),
        PatchEnd::Output => false,
    };
    let cables = g
        .cables
        .iter()
        .filter_map(|c| match c.to {
            PatchEnd::Module { id } if id == module => Some(Cable { to: PatchEnd::Output, ..c.clone() }),
            to if keeps(to) && keeps(c.from) => Some(c.clone()),
            _ => None,
        })
        .collect();
    Patch { modules: g.modules.iter().filter(|m| up.contains(&m.fx.id)).cloned().collect(), cables }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::new_fx;
    use crate::model::{Automation, MidiMap};
    use crate::ops::{apply, apply_all, Op};

    const PATCHER: Id = 5000;

    fn module(id: Id, kind: FxKind, x: f32) -> PatchModule {
        PatchModule { fx: new_fx(id, kind, 120.0), label: String::new(), x, y: 0.0 }
    }

    fn cable(id: Id, from: PatchEnd, to: PatchEnd) -> Cable {
        Cable { id, from, to, gain: 1.0, mute: false }
    }

    fn m(id: Id) -> PatchEnd {
        PatchEnd::Module { id }
    }

    /// The empty project with a new Patcher on insert 1 (its first cable: 5001).
    fn with_patcher() -> Project {
        let mut p = Project::routed();
        p.next_id = PATCHER;
        apply(&mut p, &Op::PutFx { insert_id: 1, fx: new_fx(PATCHER, FxKind::Patcher, 120.0), index: None }).unwrap();
        p
    }

    fn graph(p: &Project) -> &Patch {
        p.fx_slot(PATCHER).unwrap().fx.patch.as_ref().unwrap()
    }

    fn edit_ops(changes: Vec<PatchChange>) -> Vec<Op> {
        vec![Op::EditPatch { patcher_id: PATCHER, changes }]
    }

    /// A low path and a distorted high path, as in the issue: input -> EQ -> output and
    /// input -> Sat -> output.
    fn split() -> Vec<PatchChange> {
        vec![
            PatchChange::Disconnect { id: 5001 },
            PatchChange::Add { module: module(5002, FxKind::Eq, 100.0) },
            PatchChange::Add { module: module(5003, FxKind::Sat, 100.0) },
            PatchChange::Connect { cable: cable(5004, PatchEnd::Input, m(5002)) },
            PatchChange::Connect { cable: cable(5005, m(5002), PatchEnd::Output) },
            PatchChange::Connect { cable: cable(5006, PatchEnd::Input, m(5003)) },
            PatchChange::Connect { cable: cable(5007, m(5003), PatchEnd::Output) },
        ]
    }

    fn err(p: &Project, changes: Vec<PatchChange>) -> String {
        let mut q = p.clone();
        let e = apply_all(&mut q, &edit_ops(changes)).unwrap_err().to_string();
        assert_eq!(&q, p, "a refused batch changes nothing");
        e
    }

    #[test]
    fn a_new_patcher_passes_through_and_takes_the_next_id_for_its_cable() {
        let p = with_patcher();
        assert_eq!(graph(&p), &Patch::passthrough(5001));
        assert_eq!(p.next_id, 5002);
        // a given graph is kept (and checked)
        let mut q = Project::routed();
        let mut f = new_fx(7000, FxKind::Patcher, 120.0);
        f.patch = Some(Patch { modules: vec![module(7001, FxKind::Eq, 0.0)], cables: vec![cable(7002, PatchEnd::Input, m(7001))] });
        apply(&mut q, &Op::PutFx { insert_id: 1, fx: f.clone(), index: None }).unwrap();
        assert_eq!(q.fx_slot(7000).unwrap().fx, &f);
        assert_eq!(q.next_id.max(7003), q.next_id);
    }

    #[test]
    fn a_split_is_one_edit_and_the_counter_moves_past_it() {
        let mut p = with_patcher();
        let d = apply_all(&mut p, &edit_ops(split())).unwrap();
        assert!(d.mixer);
        let g = graph(&p);
        assert_eq!(g.modules.len(), 2);
        assert_eq!(g.cables.iter().map(|c| c.id).collect::<Vec<_>>(), [5004, 5005, 5006, 5007]);
        assert_eq!(p.next_id, 5008);
        assert_eq!(p.locate_fx(5003).unwrap().owner, Some(PATCHER));
    }

    #[test]
    fn layout_and_level_edits_do_not_rebuild_and_owner_puts_do_not_rewire() {
        let mut p = with_patcher();
        apply_all(&mut p, &edit_ops(split())).unwrap();
        let d = apply(
            &mut p,
            &Op::EditPatch {
                patcher_id: PATCHER,
                changes: vec![PatchChange::Move { id: 5002, x: 3.0, y: 4.0 }, PatchChange::Rename { id: 5002, label: "Low".into() }],
            },
        )
        .unwrap();
        assert_eq!(d, Dirty::default());
        let d = apply(
            &mut p,
            &Op::EditPatch {
                patcher_id: PATCHER,
                changes: vec![PatchChange::Level { id: 5004, gain: 0.5 }, PatchChange::Mute { id: 5006, mute: true }],
            },
        )
        .unwrap();
        assert_eq!(d, Dirty { params: true, ..Default::default() });
        // putFx on the Patcher itself changes its own controls, never its graph
        let mut owner = p.fx_slot(PATCHER).unwrap().fx.clone();
        let g = owner.patch.clone();
        owner.mix = 0.5;
        owner.patch = Some(Patch::default());
        apply(&mut p, &Op::PutFx { insert_id: 1, fx: owner, index: None }).unwrap();
        let now = p.fx_slot(PATCHER).unwrap().fx;
        assert_eq!((now.mix, &now.patch), (0.5, &g));
        assert_eq!(graph(&p).module(5002).unwrap().label, "Low");
    }

    #[test]
    fn an_inner_effect_is_edited_by_put_fx_on_its_owners_insert() {
        let mut p = with_patcher();
        apply_all(&mut p, &edit_ops(split())).unwrap();
        let mut sat = p.locate_fx(5003).unwrap().fx.clone();
        sat.params.insert("drive".into(), 12.0);
        apply(&mut p, &Op::PutFx { insert_id: 1, fx: sat.clone(), index: None }).unwrap();
        assert_eq!(p.locate_fx(5003).unwrap().fx, &sat);
        assert_eq!(graph(&p).module(5003).unwrap().x, 100.0, "the map position stays");
        let e = |op: Op| apply(&mut p.clone(), &op).unwrap_err().to_string();
        assert_eq!(
            e(Op::PutFx { insert_id: 2, fx: sat.clone(), index: None }),
            "effect 5003 cannot change insert or type; remove and add it"
        );
        assert_eq!(
            e(Op::PutFx { insert_id: 1, fx: sat.clone(), index: Some(0) }),
            "effect 5003 is inside Patcher 5000: it has no slot index"
        );
        assert_eq!(
            e(Op::PutFx { insert_id: 1, fx: Fx { key: Some(2), ..sat.clone() }, index: None }),
            "an effect inside a Patcher takes no sidechain from another insert"
        );
        assert_eq!(e(Op::RemoveFx { fx_id: 5003 }), "effect 5003 is inside Patcher 5000: remove it with editPatch");
        assert_eq!(e(Op::MoveFx { fx_id: 5003, to: 0 }), "effect 5003 is inside Patcher 5000: move it with editPatch");
        // its id is taken: a new slot with it is refused, not added twice
        assert_eq!(
            e(Op::PutFx { insert_id: 2, fx: new_fx(5003, FxKind::Sat, 120.0), index: None }),
            "effect 5003 cannot change insert or type; remove and add it"
        );
    }

    #[test]
    fn every_rule_refuses_the_whole_batch() {
        let mut p = with_patcher();
        apply_all(&mut p, &edit_ops(split())).unwrap();
        let cases: Vec<(Vec<PatchChange>, &str)> = vec![
            (
                vec![
                    PatchChange::Connect { cable: cable(5010, m(5002), m(5003)) },
                    PatchChange::Connect { cable: cable(5011, m(5003), m(5002)) },
                ],
                "cable 5011 would close a loop: module 5002 already feeds module 5003",
            ),
            (vec![PatchChange::Connect { cable: cable(5010, m(5002), m(5002)) }], "cable 5010 connects module 5002 to itself"),
            (
                vec![PatchChange::Connect { cable: cable(5010, PatchEnd::Input, m(5002)) }],
                "cables 5004 and 5010 both connect From Synkopa to module 5002",
            ),
            (
                vec![PatchChange::Connect { cable: cable(5010, PatchEnd::Output, m(5002)) }],
                "cable 5010 starts at To Synkopa: a cable leaves From Synkopa or a module",
            ),
            (
                vec![PatchChange::Connect { cable: cable(5010, m(5002), PatchEnd::Input) }],
                "cable 5010 ends at From Synkopa: a cable reaches To Synkopa or a module",
            ),
            (vec![PatchChange::Connect { cable: cable(5010, m(5099), PatchEnd::Output) }], "no module with id 5099"),
            (
                vec![PatchChange::Connect { cable: Cable { gain: 2.5, ..cable(5010, m(5002), m(5003)) } }],
                "cable 5010 needs a level from 0 to 2",
            ),
            (vec![PatchChange::Level { id: 5004, gain: f32::NAN }], "cable 5004 needs a level from 0 to 2"),
            (vec![PatchChange::Move { id: 5002, x: f32::INFINITY, y: 0.0 }], "module 5002 needs a finite position"),
            (vec![PatchChange::Rename { id: 5002, label: "x".repeat(65) }], "a module's name has at most 64 characters"),
            (vec![PatchChange::Add { module: module(5004, FxKind::Eq, 0.0) }], "id 5004 is already used in the project"),
            (
                vec![PatchChange::Disconnect { id: 5004 }, PatchChange::Connect { cable: cable(5004, PatchEnd::Input, m(5002)) }],
                "id 5004 is already used in the project",
            ),
            (vec![PatchChange::Add { module: module(5010, FxKind::Patcher, 0.0) }], "a Patcher cannot hold another Patcher"),
            (
                vec![PatchChange::Add {
                    module: PatchModule { fx: Fx { key: Some(2), ..new_fx(5010, FxKind::Comp, 120.0) }, ..module(5010, FxKind::Comp, 0.0) },
                }],
                "an effect inside a Patcher takes no sidechain from another insert",
            ),
            (vec![PatchChange::Remove { id: 5099 }], "no module with id 5099"),
            (vec![PatchChange::Disconnect { id: 5099 }], "no cable with id 5099"),
            (
                vec![PatchChange::Replace { id: 5002, fx: new_fx(5002, FxKind::Comp, 120.0) }],
                "a replacement takes a new id (module 5002 keeps its own until it is gone)",
            ),
        ];
        for (changes, want) in cases {
            assert_eq!(err(&p, changes), want);
        }
        let ch = p.channels[0].id;
        assert_eq!(
            err(&p, vec![PatchChange::Add { module: module(ch, FxKind::Eq, 0.0) }]),
            format!("id {ch} is already used in the project")
        );
        apply_all(&mut p.clone(), &edit_ops(vec![])).unwrap();
        let mut q = p.clone();
        assert_eq!(apply(&mut q, &Op::EditPatch { patcher_id: 9999, changes: vec![] }).unwrap_err().to_string(), "no effect with id 9999");
        assert_eq!(
            apply(&mut q, &Op::EditPatch { patcher_id: 5002, changes: vec![] }).unwrap_err().to_string(),
            "effect 5002 is inside Patcher 5000: a Patcher cannot hold another Patcher"
        );
        apply(&mut q, &Op::PutFx { insert_id: 2, fx: new_fx(6000, FxKind::Eq, 120.0), index: None }).unwrap();
        assert_eq!(
            apply(&mut q, &Op::EditPatch { patcher_id: 6000, changes: vec![] }).unwrap_err().to_string(),
            "effect 6000 is not a Patcher"
        );
    }

    #[test]
    fn both_size_limits_hold_at_the_boundary() {
        let mut p = with_patcher();
        let mods: Vec<PatchChange> =
            (0..PATCH_MAX_MODULES as Id).map(|i| PatchChange::Add { module: module(6000 + i, FxKind::Eq, 0.0) }).collect();
        let mut q = p.clone();
        apply_all(&mut q, &edit_ops(mods.clone())).unwrap();
        assert_eq!(err(&q, vec![PatchChange::Add { module: module(6100, FxKind::Eq, 0.0) }]), "a Patcher holds at most 32 modules");
        // 128 cables: one from the input and one to the output for 32 modules, minus the
        // first cable, plus 64 between modules in a chain-free fan
        let mut cables = vec![];
        let mut id = 7000;
        for i in 0..PATCH_MAX_MODULES as Id {
            cables.push(cable(id, PatchEnd::Input, m(6000 + i)));
            cables.push(cable(id + 1, m(6000 + i), PatchEnd::Output));
            id += 2;
        }
        for i in 0..16 {
            for j in 16..20 {
                cables.push(cable(id, m(6000 + i), m(6000 + j)));
                id += 1;
            }
        }
        assert_eq!(cables.len() + 1, PATCH_MAX_CABLES + 1);
        let mut changes = mods;
        changes.push(PatchChange::Disconnect { id: 5001 });
        changes.extend(cables.iter().cloned().map(|cable| PatchChange::Connect { cable }));
        apply_all(&mut p, &edit_ops(changes)).unwrap();
        assert_eq!(graph(&p).cables.len(), PATCH_MAX_CABLES);
        assert_eq!(err(&p, vec![PatchChange::Connect { cable: cable(9000, m(6020), m(6021)) }]), "a Patcher holds at most 128 cables");
    }

    #[test]
    fn replace_keeps_place_and_cables_with_a_fresh_id_and_duplicate_is_disconnected() {
        let mut p = with_patcher();
        apply_all(&mut p, &edit_ops(split())).unwrap();
        apply_all(
            &mut p,
            &edit_ops(vec![
                PatchChange::Rename { id: 5003, label: "Grit".into() },
                PatchChange::Replace { id: 5003, fx: new_fx(5010, FxKind::Fet, 120.0) },
            ]),
        )
        .unwrap();
        let g = graph(&p);
        let md = g.module(5010).unwrap();
        assert_eq!((md.x, md.label.as_str(), md.fx.kind), (100.0, "", FxKind::Fet));
        assert!(g.module(5003).is_none());
        assert_eq!((g.cable(5006).unwrap().to, g.cable(5007).unwrap().from), (m(5010), m(5010)));
        apply_all(&mut p, &edit_ops(vec![PatchChange::Duplicate { id: 5002, new_id: 5011, x: None, y: None }])).unwrap();
        let g = graph(&p);
        let (a, b) = (g.module(5002).unwrap(), g.module(5011).unwrap());
        assert_eq!((b.x, b.y), (a.x + DUPLICATE_OFFSET, a.y + DUPLICATE_OFFSET));
        assert_eq!(b.fx, Fx { id: 5011, ..a.fx.clone() });
        assert!(!g.cables.iter().any(|c| c.from == m(5011) || c.to == m(5011)));
        assert_eq!(p.next_id, 5012);
    }

    #[test]
    fn removing_a_module_its_owner_or_its_insert_drops_what_addressed_it() {
        let mut p = with_patcher();
        apply_all(&mut p, &edit_ops(split())).unwrap();
        let lane = |id: Id, fx_id: Id| -> Automation {
            serde_json::from_value(
                serde_json::json!({"id": id, "name": "a", "color": "#fff", "target": {"kind": "mix", "fxId": fx_id}, "points": []}),
            )
            .unwrap()
        };
        p.automations = vec![lane(8000, 5002), lane(8001, 5003)];
        let bind: MidiMap =
            serde_json::from_value(serde_json::json!({"id": 8002, "cc": 20, "target": {"kind": "mix", "fxId": 5003}})).unwrap();
        p.cc_maps = vec![bind];
        let mut q = p.clone();
        apply_all(&mut q, &edit_ops(vec![PatchChange::Remove { id: 5003 }])).unwrap();
        assert_eq!(q.automations.iter().map(|a| a.id).collect::<Vec<_>>(), [8000]);
        assert!(q.cc_maps.is_empty());
        assert_eq!(graph(&q).cables.iter().map(|c| c.id).collect::<Vec<_>>(), [5004, 5005], "its cables went with it");
        let mut q = p.clone();
        apply_all(&mut q, &[Op::RemoveFx { fx_id: PATCHER }]).unwrap();
        assert!(q.automations.is_empty() && q.cc_maps.is_empty());
        let mut q = p.clone();
        apply_all(&mut q, &[Op::RemoveInsert { id: 1 }]).unwrap();
        assert!(q.automations.is_empty() && q.cc_maps.is_empty());
        // moved to another insert (the UI's move: removeFx, then putFx with the same ids, one
        // batch): its modules live on, and so does what addressed them
        let mut q = p.clone();
        let owner = q.fx_slot(PATCHER).unwrap().fx.clone();
        let to = q.inserts.iter().find(|m| m.id != 1 && m.id != 0).unwrap().id;
        apply_all(&mut q, &[Op::RemoveFx { fx_id: PATCHER }, Op::PutFx { insert_id: to, fx: owner, index: None }]).unwrap();
        assert_eq!(q.fx_slot(PATCHER).unwrap().insert.id, to);
        assert_eq!(q.automations.iter().map(|a| a.id).collect::<Vec<_>>(), [8000, 8001]);
        assert_eq!(q.cc_maps.len(), 1);
        // a replacement takes a new id: what addressed the old one goes
        let mut q = p.clone();
        let fx = crate::catalog::new_fx(5050, FxKind::Comp, 120.0);
        apply_all(&mut q, &edit_ops(vec![PatchChange::Replace { id: 5003, fx }])).unwrap();
        assert_eq!(q.automations.iter().map(|a| a.id).collect::<Vec<_>>(), [8000]);
        assert!(q.cc_maps.is_empty());
    }

    #[test]
    fn a_graph_read_from_a_file_is_kept_with_its_fault_and_a_full_repair_is_accepted() {
        let mut p = with_patcher();
        apply_all(&mut p, &edit_ops(split())).unwrap();
        // a loop written by hand
        let g = p.fx_slot_mut(PATCHER).unwrap().fx.patch.as_mut().unwrap();
        g.cables.push(cable(5008, m(5002), m(5003)));
        g.cables.push(cable(5009, m(5003), m(5002)));
        let owner = p.fx_slot(PATCHER).unwrap().fx;
        assert_eq!(problem(&p, owner).as_deref(), Some("cable 5009 would close a loop: module 5002 already feeds module 5003"));
        // another edit still sees the fault...
        assert_eq!(
            err(&p, vec![PatchChange::Move { id: 5002, x: 0.0, y: 0.0 }]),
            "cable 5009 would close a loop: module 5002 already feeds module 5003"
        );
        // ...and a batch that leaves a valid graph is the repair
        apply_all(&mut p, &edit_ops(vec![PatchChange::Disconnect { id: 5009 }])).unwrap();
        assert_eq!(problem(&p, p.fx_slot(PATCHER).unwrap().fx), None);
    }

    #[test]
    fn nested_and_keyed_modules_are_refused_on_every_write_path() {
        let mut nested = new_fx(7000, FxKind::Patcher, 120.0);
        nested.patch = Some(Patch { modules: vec![module(7001, FxKind::Patcher, 0.0)], cables: vec![] });
        let mut keyed = new_fx(7000, FxKind::Patcher, 120.0);
        keyed.patch = Some(Patch {
            modules: vec![PatchModule { fx: Fx { key: Some(2), ..new_fx(7001, FxKind::Comp, 120.0) }, ..module(7001, FxKind::Comp, 0.0) }],
            cables: vec![],
        });
        for (fx, want) in [
            (nested, "a Patcher cannot hold another Patcher"),
            (keyed, "an effect inside a Patcher takes no sidechain from another insert"),
        ] {
            let mut p = Project::routed();
            assert_eq!(apply(&mut p, &Op::PutFx { insert_id: 1, fx: fx.clone(), index: None }).unwrap_err().to_string(), want);
            let mut ins = p.inserts[1].clone();
            ins.id = 50;
            ins.fx = vec![fx.clone()];
            assert_eq!(apply(&mut p, &Op::PutInsert { insert: ins }).unwrap_err().to_string(), want);
            p.inserts[1].fx.push(fx);
            assert_eq!(forbidden(&p).unwrap_err().to_string(), want);
        }
        let mut p = Project::routed();
        let mut not_patcher = new_fx(7000, FxKind::Eq, 120.0);
        not_patcher.patch = Some(Patch::default());
        assert_eq!(
            apply(&mut p, &Op::PutFx { insert_id: 1, fx: not_patcher, index: None }).unwrap_err().to_string(),
            "only a Patcher has `patch`"
        );
    }

    #[test]
    fn an_embedded_insert_brings_its_patcher_with_fresh_ids_and_no_hosted_modules() {
        let mut p = Project::routed();
        let mut f = new_fx(7000, FxKind::Patcher, 120.0);
        let plugin = PatchModule { fx: serde_json::from_value(serde_json::json!({"id": 7002, "type": "plugin", "bypass": false, "plugin": {"name": "X", "format": "vst3", "path": "/x.vst3", "cid": "0"}})).unwrap(), ..module(7002, FxKind::Eq, 0.0) };
        f.patch = Some(Patch {
            modules: vec![module(7001, FxKind::Eq, 0.0), plugin],
            cables: vec![cable(7003, PatchEnd::Input, m(7001)), cable(7004, m(7001), m(7002)), cable(7005, m(7002), PatchEnd::Output)],
        });
        let mut ins = p.inserts[1].clone();
        ins.id = 50;
        ins.fx = vec![f];
        apply(&mut p, &Op::PutInsert { insert: ins }).unwrap();
        let g = p.insert(50).unwrap().fx[0].patch.as_ref().unwrap();
        assert_eq!(
            g.modules.iter().map(|m| m.fx.id).collect::<Vec<_>>(),
            [7001],
            "a hosted plugin is added with putFx, not inside an insert"
        );
        assert_eq!(g.cables.iter().map(|c| c.id).collect::<Vec<_>>(), [7003]);
        assert!(p.next_id > 7005);
    }
}
