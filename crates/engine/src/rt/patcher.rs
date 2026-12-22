//! A Patcher's graph on the audio thread (#679).
//!
//! [`PatcherRt`] is the processor of a Patcher slot. It is built off the audio thread from a
//! valid graph and its [`crate::patch::Plan`]: the modules on a From → To path in processing
//! order, each an ordinary [`FxSlot`] run by the same code as an insert chain's slots
//! ([`super::run_slot`]: Mix, bypass declick, dry-path delay, sanitation), and the cables
//! carrying sound, each with its compensation delay and a level that glides to its target.
//!
//! A graph swap (`Cmd::Graph`) hands the running Patcher to the new one ([`PatcherRt::adopt`]).
//! Modules that stay keep their processor and tail (by id and kind), cables that stay keep
//! their level and what is in flight in their delay line (by id and both ends). A new cable
//! starts silent and fades in. Removed cables (and with them every route out of a removed
//! module) first fade out on the old graph; the new one takes over at the next block after.
//! When the swap moves the alignment (a cable's compensation or the patch latency changes, or
//! a new cable runs against the old order), the whole patch output fades down instead, the
//! new graph takes over, and its output fades back up. Every fade is [`FADE_S`] long. The
//! retired graph is kept inside the new one until the next swap trashes it off-thread.
//!
//! Nothing here allocates, locks or frees: every buffer is sized when the graph is built.

use std::cell::Cell;

use super::{finite_or_silent, run_slot, FxSlot, Ring};
use crate::model::{FxKind, Id};
use crate::processor::{FxData, ProcessCtx, Processor};

/// Length of every fade in a graph handoff and of a cable's level glide, in seconds.
pub const FADE_S: f32 = 0.005;

/// Where a cable takes its sound from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    /// From Synkopa: the patch's input.
    Input,
    Instrument(Id),
    /// The module at this index of the processing order.
    Module(usize),
}

/// Where a cable delivers its sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dst {
    /// To Synkopa: the patch's output.
    Output,
    /// The module at this index of the processing order.
    Module(usize),
}

/// One cable as the graph builder describes it (see [`PatcherRt::new`]).
#[derive(Clone, Debug)]
pub struct CableSpec {
    pub id: Id,
    pub from: Src,
    pub to: Dst,
    /// Ids of the modules at either end (`None` for From / To Synkopa), for matching across swaps.
    pub ends: (Option<Id>, Option<Id>),
    /// Level, 0 when muted.
    pub gain: f32,
    /// Compensation delay in samples.
    pub delay: usize,
}

struct CableRt {
    id: Id,
    from: Src,
    ends: (Option<Id>, Option<Id>),
    delay: usize,
    target: f32,
    g: f32,
    /// A new cable stays silent while its delay line fills, then glides in (gliding while the
    /// line still plays its initial zeros would step in once it fills).
    wait: usize,
    line: (Ring, Ring),
}

struct ModuleRt {
    slot: FxSlot,
    latency: usize,
    l: Vec<f32>,
    r: Vec<f32>,
    /// Its position in the watch list while an editor shows it (see [`watch`]).
    tap: Option<usize>,
}

/// A watched module's compensated inlet, kept for the analysis taps (its outlet is the module's
/// own buffer). `n`: frames of the last block that ran it, 0 when none did.
struct Inlet {
    l: Vec<f32>,
    r: Vec<f32>,
    n: usize,
}

/// Cable levels sent without rebuilding the graph (`Cmd::FxData` to the Patcher's id): each
/// cable's level, 0 when muted. Unknown ids are ignored.
pub struct Levels(pub Vec<(Id, f32)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Live,
    /// The retired graph (`prev`) still runs while its removed routes (or, with `duck`, its
    /// whole output) fade out; `left` samples to go.
    Out {
        left: usize,
        duck: bool,
    },
}

/// One preallocated stereo block per distinct instrument send.
struct Source {
    strip: Id,
    l: Vec<f32>,
    r: Vec<f32>,
}

/// The processor of a Patcher slot. See the module docs.
pub struct PatcherRt {
    sources: Vec<Source>,
    mods: Vec<ModuleRt>,
    cables: Vec<CableRt>,
    /// Per module: the cables into it.
    ins: Vec<Vec<usize>>,
    /// The cables into To Synkopa.
    outs: Vec<usize>,
    /// The graph is not run (broken, or past the delay budget): the input passes through.
    pass: bool,
    latency: usize,
    inp: (Vec<f32>, Vec<f32>),
    tmp: (Vec<f32>, Vec<f32>),
    dry: (Vec<f32>, Vec<f32>),
    /// Level step per sample of a [`FADE_S`] glide.
    step: f32,
    fade_len: usize,
    out_g: f32,
    out_target: f32,
    /// After a duck: samples the output stays silent while the new graph's delay lines fill,
    /// before it fades up (a line that grew would otherwise step in mid-fade).
    hold: usize,
    prev: Option<Box<dyn Processor>>,
    phase: Phase,
    /// The last block ran in low-latency monitoring (see [`monitor`]).
    low: bool,
    /// Scratch of [`Processor::tail_samples`] (`&self`): one settle time per module.
    settle: Vec<Cell<usize>>,
    /// One per watch slot, preallocated: the inlets of watched modules.
    inlets: Vec<Inlet>,
    /// Some module has a watch slot.
    watching: bool,
}

impl PatcherRt {
    /// A graph to run. `mods` in processing order (each with its own latency), `cables` only
    /// the ones carrying sound, `latency` the patch's input-to-output delay. Allocates: call
    /// off the audio thread.
    pub fn new(sr: f32, max_block: usize, mods: Vec<(FxSlot, usize)>, cables: Vec<CableSpec>, latency: usize) -> Self {
        let n = mods.len();
        let mut ins = vec![Vec::new(); n];
        let mut outs = Vec::new();
        let mut sources: Vec<Source> = Vec::new();
        for (k, c) in cables.iter().enumerate() {
            if let Src::Instrument(strip) = c.from {
                if !sources.iter().any(|s| s.strip == strip) {
                    sources.push(Source { strip, l: vec![0.0; max_block], r: vec![0.0; max_block] });
                }
            }
            match c.to {
                Dst::Module(j) => ins[j].push(k),
                Dst::Output => outs.push(k),
            }
        }
        let mods = mods
            .into_iter()
            .map(|(slot, latency)| ModuleRt { slot, latency, l: vec![0.0; max_block], r: vec![0.0; max_block], tap: None })
            .collect();
        let cables = cables
            .into_iter()
            .map(|c| CableRt {
                id: c.id,
                from: c.from,
                ends: c.ends,
                delay: c.delay,
                target: c.gain,
                g: c.gain,
                wait: 0,
                line: (Ring::new(c.delay), Ring::new(c.delay)),
            })
            .collect();
        let buf = || (vec![0.0; max_block], vec![0.0; max_block]);
        Self {
            sources,
            mods,
            cables,
            ins,
            outs,
            pass: false,
            latency,
            inp: buf(),
            tmp: buf(),
            dry: buf(),
            step: 1.0 / (FADE_S * sr.max(1.0)),
            fade_len: ((FADE_S * sr.max(1.0)) as usize).max(1),
            out_g: 1.0,
            out_target: 1.0,
            hold: 0,
            prev: None,
            phase: Phase::Live,
            low: false,
            settle: (0..n).map(|_| Cell::new(0)).collect(),
            inlets: if n == 0 {
                Vec::new()
            } else {
                (0..super::WATCH_SLOTS).map(|_| Inlet { l: vec![0.0; max_block], r: vec![0.0; max_block], n: 0 }).collect()
            },
            watching: false,
        }
    }

    /// Capture the compensated send before summing it into the dry/bypass bus.
    pub(super) fn receive(&mut self, strip: Id, l: &[f32], r: &[f32]) -> bool {
        let mut received = false;
        if let Phase::Out { .. } = self.phase {
            if let Some(old) = self.prev.as_mut().and_then(|p| p.as_patcher()) {
                received = old.receive(strip, l, r);
            }
        }
        if let Some(s) = self.sources.iter_mut().find(|s| s.strip == strip) {
            s.l[..l.len()].copy_from_slice(l);
            s.r[..r.len()].copy_from_slice(r);
            received = true;
        }
        received
    }

    /// A Patcher whose graph is not run: unity passthrough, no delay.
    pub fn passthrough(sr: f32, max_block: usize) -> Self {
        let mut p = Self::new(sr, max_block, Vec::new(), Vec::new(), 0);
        p.pass = true;
        p
    }

    /// Whether the graph runs (false: unity passthrough).
    pub fn runs(&self) -> bool {
        !self.pass
    }

    /// Ids of the modules that run, in processing order.
    pub fn module_ids(&self) -> impl Iterator<Item = Id> + '_ {
        self.mods.iter().map(|m| m.slot.id)
    }

    /// The running module `id`'s slot (for parameters, data and meters by id).
    pub fn module_mut(&mut self, id: Id) -> Option<&mut FxSlot> {
        self.mods.iter_mut().map(|m| &mut m.slot).find(|s| s.id == id)
    }

    /// The running module `id`'s slot, read only.
    pub fn module(&self, id: Id) -> Option<&FxSlot> {
        self.mods.iter().map(|m| &m.slot).find(|s| s.id == id)
    }

    /// Whether a module of this graph is in `watch`.
    pub fn watches(&self, watch: &[Id]) -> bool {
        !watch.is_empty() && self.mods.iter().any(|m| watch.contains(&m.slot.id))
    }

    /// Every running module's slot.
    pub fn modules_mut(&mut self) -> impl Iterator<Item = &mut FxSlot> {
        self.mods.iter_mut().map(|m| &mut m.slot)
    }

    /// A handoff is running (the retired graph still fades out).
    pub fn handing_off(&self) -> bool {
        self.phase != Phase::Live
    }

    /// Takes over from the running Patcher `old` at a graph swap (see the module docs). Returns
    /// what must leave the audio thread now: the graph `old` itself retired earlier, or `old`
    /// when it is not a Patcher. Audio thread: moves and bounded loops only.
    pub fn adopt(&mut self, mut old: Box<dyn Processor>) -> Option<Box<dyn Processor>> {
        let Some(o) = old.as_patcher() else { return Some(old) };
        // a handoff of the old graph still in flight ends here: its own predecessor's
        // processors move into it first, so nothing running is lost
        o.finish();
        let older = o.prev.take();
        let same = |a: &CableRt, b: &CableRt| a.id == b.id && a.ends == b.ends;
        let removed = o.cables.iter().any(|c| !self.cables.iter().any(|n| same(n, c)));
        let moved = self.pass != o.pass
            || self.latency != o.latency
            || self.cables.iter().any(|n| o.cables.iter().any(|c| same(n, c) && c.delay != n.delay))
            || self.against_order(o);
        // new cables start silent and glide in; retained ones carry their level at take-over
        for c in self.cables.iter_mut() {
            if !o.cables.iter().any(|oc| same(c, oc)) {
                c.g = 0.0;
                c.wait = c.delay;
            }
        }
        if moved {
            o.out_target = 0.0;
        } else {
            for c in o.cables.iter_mut() {
                if !self.cables.iter().any(|n| same(n, c)) {
                    c.target = 0.0;
                }
            }
        }
        self.prev = Some(old);
        if moved || removed {
            self.phase = Phase::Out { left: self.fade_len, duck: moved };
        } else {
            self.take_over(false);
        }
        older
    }

    /// A new cable between two modules that stay runs against the old processing order.
    fn against_order(&self, o: &PatcherRt) -> bool {
        let pos = |id: Id| o.mods.iter().position(|m| m.slot.id == id);
        self.cables.iter().any(|c| match c.ends {
            (Some(a), Some(b)) => matches!((pos(a), pos(b)), (Some(x), Some(y)) if x > y),
            _ => false,
        })
    }

    /// Ends a running handoff at once.
    fn finish(&mut self) {
        if let Phase::Out { duck, .. } = self.phase {
            self.take_over(duck);
        }
    }

    /// Moves the retired graph's running modules and cable state into this one.
    fn take_over(&mut self, duck: bool) {
        self.phase = Phase::Live;
        let Some(o) = self.prev.as_mut().and_then(|p| p.as_patcher()) else { return };
        for m in self.mods.iter_mut() {
            let Some(om) = o.mods.iter_mut().find(|x| x.slot.id == m.slot.id) else { continue };
            let (s, os) = (&mut m.slot, &mut om.slot);
            if s.fresh || os.kind != s.kind {
                continue;
            }
            // as the outer swap does: carry the running processor; a fresh one built for a
            // same-kind rebuild goes back with the retired graph
            if s.proc.is_none() || os.proc.is_some() {
                std::mem::swap(&mut s.proc, &mut os.proc);
            }
            s.idle = os.idle;
            s.fade = os.fade;
            s.dly_fade = if s.bypass { os.dly_fade } else { 1.0 };
            if os.dly_l.len() == s.dly_l.len() {
                std::mem::swap(&mut s.dly_l, &mut os.dly_l);
                std::mem::swap(&mut s.dly_r, &mut os.dly_r);
                s.dly_w = os.dly_w;
            }
            // the carried processor still has the old settings: the rebuild may have come from
            // new ones (a look-ahead the plan already compensates), so apply them as the outer
            // swap does
            if let (Some(p), Some(pb)) = (s.proc.as_mut(), s.params.as_ref()) {
                p.set_params(pb);
            }
        }
        for c in self.cables.iter_mut() {
            let Some(oc) = o.cables.iter_mut().find(|x| x.id == c.id && x.ends == c.ends) else { continue };
            c.g = oc.g;
            c.line.0.carry(&mut oc.line.0);
            c.line.1.carry(&mut oc.line.1);
        }
        self.low = o.low;
        if duck {
            self.out_g = 0.0;
            self.hold = if self.pass { 0 } else { self.latency };
        } else {
            self.out_g = o.out_g;
        }
        self.out_target = 1.0;
    }

    /// Runs the graph on one block in place. `low`: low-latency monitoring (modules with
    /// latency pass their input, no cable delays).
    fn run(&mut self, l: &mut [f32], r: &mut [f32], ctx: &ProcessCtx, low: bool) {
        let n = l.len();
        if let Phase::Out { left, duck } = self.phase {
            if let Some(p) = self.prev.as_mut() {
                match p.as_patcher() {
                    Some(o) => o.run(l, r, ctx, low),
                    None => p.process(l, r, ctx),
                }
            }
            if left <= n {
                self.take_over(duck);
            } else {
                self.phase = Phase::Out { left: left - n, duck };
            }
            return;
        }
        if self.low && !low {
            // monitoring is over: the compensation lines hold audio from before it
            self.clear_lines();
        }
        self.low = low;
        if !self.pass {
            self.inp.0[..n].copy_from_slice(l);
            self.inp.1[..n].copy_from_slice(r);
            let declick = self.step;
            let step = self.step;
            let Self { mods, cables, ins, outs, inp, tmp, dry, inlets, .. } = self;
            for (i, feeds) in ins.iter().enumerate().take(mods.len()) {
                let (done, rest) = mods.split_at_mut(i);
                let m = &mut rest[0];
                m.l[..n].fill(0.0);
                m.r[..n].fill(0.0);
                for &k in feeds {
                    feed(&mut cables[k], done, &self.sources, inp, tmp, &mut m.l[..n], &mut m.r[..n], step, low);
                }
                if let Some(t) = m.tap.and_then(|w| inlets.get_mut(w)) {
                    t.l[..n].copy_from_slice(&m.l[..n]);
                    t.r[..n].copy_from_slice(&m.r[..n]);
                    t.n = n;
                }
                if low && m.latency > 0 {
                    // monitoring: the look-ahead module is skipped, its branch passes dry
                    m.slot.idle = true;
                    continue;
                }
                run_slot(&mut m.slot, &mut m.l[..n], &mut m.r[..n], &mut dry.0[..n], &mut dry.1[..n], ctx, None, declick);
            }
            l.fill(0.0);
            r.fill(0.0);
            for &k in outs.iter() {
                feed(&mut cables[k], mods, &self.sources, inp, tmp, l, r, step, low);
            }
            finite_or_silent(l);
            finite_or_silent(r);
        }
        if self.out_g != 1.0 || self.out_target != 1.0 {
            let mut g = self.out_g;
            for i in 0..n {
                if self.hold > 0 {
                    self.hold -= 1;
                    l[i] = 0.0;
                    r[i] = 0.0;
                    continue;
                }
                g = glide(g, self.out_target, self.step);
                l[i] *= g;
                r[i] *= g;
            }
            self.out_g = g;
        }
    }

    fn clear_lines(&mut self) {
        for c in self.cables.iter_mut() {
            c.line.0.clear();
            c.line.1.clear();
        }
        for m in self.mods.iter_mut() {
            m.slot.dly_l.fill(0.0);
            m.slot.dly_r.fill(0.0);
        }
    }
}

fn glide(g: f32, target: f32, step: f32) -> f32 {
    if g < target {
        (g + step).min(target)
    } else if g > target {
        (g - step).max(target)
    } else {
        g
    }
}

/// Adds one cable's block (delayed, at its gliding level) into `l`/`r`.
#[allow(clippy::too_many_arguments)]
fn feed(
    c: &mut CableRt,
    done: &[ModuleRt],
    sources: &[Source],
    inp: &(Vec<f32>, Vec<f32>),
    tmp: &mut (Vec<f32>, Vec<f32>),
    l: &mut [f32],
    r: &mut [f32],
    step: f32,
    low: bool,
) {
    let n = l.len();
    let silent = c.g == 0.0 && c.target == 0.0 && c.wait == 0;
    if silent && (low || c.line.0.is_empty()) {
        return;
    }
    let (sl, sr) = match c.from {
        Src::Input => (&inp.0[..n], &inp.1[..n]),
        Src::Instrument(id) => {
            let Some(s) = sources.iter().find(|s| s.strip == id) else { return };
            (&s.l[..n], &s.r[..n])
        }
        Src::Module(j) => (&done[j].l[..n], &done[j].r[..n]),
    };
    tmp.0[..n].copy_from_slice(sl);
    tmp.1[..n].copy_from_slice(sr);
    if !low {
        c.line.0.run(&mut tmp.0[..n]);
        c.line.1.run(&mut tmp.1[..n]);
    }
    if silent {
        return;
    }
    if c.g == c.target && c.wait == 0 {
        let g = c.g;
        for i in 0..n {
            l[i] += tmp.0[i] * g;
            r[i] += tmp.1[i] * g;
        }
    } else {
        let mut g = c.g;
        for i in 0..n {
            if c.wait > 0 {
                c.wait -= 1;
                continue;
            }
            g = glide(g, c.target, step);
            l[i] += tmp.0[i] * g;
            r[i] += tmp.1[i] * g;
        }
        c.g = g;
    }
}

impl Processor for PatcherRt {
    fn prepare(&mut self, _sample_rate: f32, _max_block: usize) {}

    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &ProcessCtx) {
        self.run(l, r, ctx, false);
    }

    fn swap_data(&mut self, data: FxData) -> Option<FxData> {
        if let Some(lv) = data.downcast_ref::<Levels>() {
            for &(id, g) in &lv.0 {
                if let Some(c) = self.cables.iter_mut().find(|c| c.id == id) {
                    c.target = if g.is_finite() { g.clamp(0.0, crate::model::PATCH_MAX_GAIN) } else { 0.0 };
                }
            }
        }
        Some(data)
    }

    fn reset(&mut self) {
        self.finish();
        for m in self.mods.iter_mut() {
            if let Some(p) = m.slot.proc.as_mut() {
                p.reset();
            }
        }
        self.clear_lines();
    }

    fn device_period(&mut self, frames: usize) {
        for m in self.mods.iter_mut() {
            if let Some(p) = m.slot.proc.as_mut() {
                p.device_period(frames);
            }
        }
    }

    fn latency_samples(&self) -> usize {
        if self.pass {
            0
        } else {
            self.latency
        }
    }

    /// The longest From → To settle time: on every path, each cable's compensation plus each
    /// module's dry-path delay and tail. `None` while a fade runs or when an active module on
    /// a path has an unknown tail.
    fn tail_samples(&self) -> Option<usize> {
        if self.pass {
            return Some(0);
        }
        if self.phase != Phase::Live
            || self.hold > 0
            || self.out_g != self.out_target
            || self.cables.iter().any(|c| c.g != c.target || c.wait > 0)
        {
            return None;
        }
        let at = |s: Src| match s {
            Src::Input | Src::Instrument(_) => 0,
            Src::Module(j) => self.settle[j].get(),
        };
        for (i, m) in self.mods.iter().enumerate() {
            let arrive = self.ins[i].iter().map(|&k| at(self.cables[k].from) + self.cables[k].delay).max().unwrap_or(0);
            let s = &m.slot;
            let own = if s.bypass {
                if (s.fade > 0.0 && s.proc.is_some()) || (s.dly_fade > 0.0 && !s.dly_l.is_empty()) {
                    return None; // a bypass ramp is still audible
                }
                0
            } else {
                let tail = match (s.mix > 0.0005, s.proc.as_ref()) {
                    (true, Some(p)) => p.tail_samples()?,
                    _ => 0,
                };
                s.dly_l.len().saturating_add(tail)
            };
            self.settle[i].set(arrive.saturating_add(own));
        }
        Some(self.outs.iter().map(|&k| at(self.cables[k].from) + self.cables[k].delay).max().unwrap_or(0))
    }

    fn park(&mut self) {
        self.finish();
        for m in self.mods.iter_mut() {
            if let Some(p) = m.slot.proc.as_mut() {
                p.park();
            }
        }
        self.clear_lines();
        for c in self.cables.iter_mut() {
            c.g = c.target;
            c.wait = 0;
        }
        self.out_g = self.out_target;
        self.hold = 0;
    }

    fn as_patcher(&mut self) -> Option<&mut PatcherRt> {
        Some(self)
    }

    fn as_patcher_ref(&self) -> Option<&PatcherRt> {
        Some(self)
    }
}

/// Whether low-latency monitoring keeps running this slot (a Patcher with latency): its
/// zero-latency modules stay audible ([`monitor`]). Every other delayed slot is skipped.
/// Before a Patcher slot runs: marks its modules in `watch` (an editor shows them), so the
/// run keeps their inlets. Returns whether any is watched. Allocation-free.
pub(super) fn watch(slot: &mut FxSlot, watch: &[Id]) -> bool {
    let Some(pt) = slot.proc.as_mut().and_then(|p| p.as_patcher()) else { return false };
    if !pt.watching && watch.is_empty() {
        return false;
    }
    pt.watching = false;
    for m in pt.mods.iter_mut() {
        m.tap = watch.iter().position(|&id| id == m.slot.id).filter(|&w| w < pt.inlets.len());
        pt.watching |= m.tap.is_some();
    }
    for t in pt.inlets.iter_mut() {
        t.n = 0;
    }
    pt.watching
}

/// After a watched Patcher slot ran: each watched module's compensated inlet and outlet go to
/// the analysis taps, with its meters, as a slot's do in `run_chain`. Allocation-free.
pub(super) fn push_taps(slot: &mut FxSlot, taps: &mut super::Taps, shared: &super::Shared) {
    let Some(pt) = slot.proc.as_mut().and_then(|p| p.as_patcher()) else { return };
    for m in pt.mods.iter() {
        let Some(w) = m.tap else { continue };
        let Some(t) = pt.inlets.get(w).filter(|t| t.n > 0) else { continue };
        let n = t.n;
        if let Some(input) = taps.input.get_mut(w) {
            super::push_tap(input, &t.l[..n], &t.r[..n]);
        }
        let s = &m.slot;
        if let Some(output) = taps.output.get_mut(w) {
            let wet = if s.bypass { None } else { s.proc.as_ref().and_then(|p| p.wet_tap()) };
            match wet {
                Some(wet) if !wet.is_empty() => super::push_stereo(output, wet, wet),
                _ => super::push_stereo(output, &m.l[..n], &m.r[..n]),
            }
        }
        let gr = if s.bypass { 0.0 } else { s.proc.as_ref().map(|p| p.gain_reduction_db()).unwrap_or(0.0) };
        super::fset(&shared.gr[w], gr);
        let mut v = [0f32; super::METERS];
        if let Some(p) = s.proc.as_ref() {
            p.meters(&mut v);
        }
        for (a, x) in shared.fx_meters[w].iter().zip(v) {
            super::fset(a, x);
        }
    }
}

/// Whether `slot` is, or is a Patcher holding, an effect in `watch`.
pub(super) fn watched(slot: &FxSlot, watch: &[Id]) -> bool {
    !watch.is_empty()
        && (watch.contains(&slot.id) || slot.proc.as_ref().and_then(|p| p.as_patcher_ref()).is_some_and(|pt| pt.watches(watch)))
}

pub(super) fn monitors(slot: &FxSlot) -> bool {
    slot.kind == FxKind::Patcher && !slot.bypass && slot.proc.is_some()
}

/// A Patcher slot in low-latency monitoring: inside it, every module with latency passes its
/// input through and no cable delays, so the zero-latency modules are heard at once with the
/// same wiring, levels and mutes. The slot's own dry-path delay is out of the path too: the
/// wet is blended at Mix with the undelayed input.
pub(super) fn monitor(slot: &mut FxSlot, l: &mut [f32], r: &mut [f32], dry_l: &mut [f32], dry_r: &mut [f32], ctx: &ProcessCtx) {
    let mix = slot.mix.min(1.0);
    let was_idle = std::mem::replace(&mut slot.idle, false);
    slot.mon = true;
    let Some(p) = slot.proc.as_mut().and_then(|p| p.as_patcher()) else { return };
    if was_idle {
        p.reset();
    }
    let blend = mix < 0.9995;
    if blend {
        dry_l.copy_from_slice(l);
        dry_r.copy_from_slice(r);
    }
    p.run(l, r, ctx, true);
    if blend {
        for i in 0..l.len() {
            l[i] = dry_l[i] + (l[i] - dry_l[i]) * mix;
            r[i] = dry_r[i] + (r[i] - dry_r[i]) * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cable, Fx, Patch, PatchEnd, PatchModule};
    use std::collections::HashMap;

    /// test processors by module id, with the latency each reports
    type Procs = HashMap<Id, (Box<dyn Processor>, usize)>;

    const SR: f32 = 48000.0;
    const BLOCK: usize = 64;

    /// A pure delay that reports its latency (a stand-in for a look-ahead effect).
    struct Delay {
        line: Vec<(f32, f32)>,
        w: usize,
    }
    impl Processor for Delay {
        fn prepare(&mut self, _: f32, _: usize) {}
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
            for i in 0..l.len() {
                let (a, b) = std::mem::replace(&mut self.line[self.w], (l[i], r[i]));
                l[i] = a;
                r[i] = b;
                self.w = (self.w + 1) % self.line.len();
            }
        }
        fn latency_samples(&self) -> usize {
            self.line.len()
        }
        fn tail_samples(&self) -> Option<usize> {
            Some(self.line.len())
        }
        fn reset(&mut self) {
            self.line.fill((0.0, 0.0));
        }
    }

    /// Multiplies by its gain; its parameters set the gain (`values[0]`).
    struct Gain(f32, Option<usize>);
    impl Processor for Gain {
        fn prepare(&mut self, _: f32, _: usize) {}
        fn set_params(&mut self, p: &crate::processor::ParamBlock) {
            self.0 = p.values[0];
        }
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &ProcessCtx) {
            l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= self.0);
        }
        fn tail_samples(&self) -> Option<usize> {
            self.1
        }
    }

    fn delay(n: usize) -> Box<dyn Processor> {
        Box::new(Delay { line: vec![(0.0, 0.0); n], w: 0 })
    }

    fn module(id: Id) -> PatchModule {
        PatchModule { fx: Fx { patch: None, ..crate::catalog::new_fx(id, FxKind::Comp, 120.0) }, label: String::new(), x: 0.0, y: 0.0 }
    }

    fn cable(id: Id, from: PatchEnd, to: PatchEnd) -> Cable {
        Cable { id, from, to, gain: 1.0, mute: false }
    }

    fn m(id: Id) -> PatchEnd {
        PatchEnd::Module { id }
    }

    /// What `engine::graph::build_patcher` does, with test processors: `procs` by module id,
    /// with each one's latency.
    fn build(g: &Patch, procs: Procs) -> PatcherRt {
        build_with(g, procs.into_iter().map(|(id, (p, l))| (id, (Some(p), l))).collect())
    }

    /// `None`: the module's running processor is carried over at the swap.
    fn build_with(g: &Patch, mut procs: HashMap<Id, (Option<Box<dyn Processor>>, usize)>) -> PatcherRt {
        let lat: HashMap<Id, usize> = procs.iter().map(|(id, (_, l))| (*id, *l)).collect();
        let plan = crate::patch::plan(g, |f| lat.get(&f.id).copied().unwrap_or(0));
        let pos: HashMap<Id, usize> = plan.order.iter().enumerate().map(|(k, &i)| (g.modules[i].fx.id, k)).collect();
        let mods = plan
            .order
            .iter()
            .map(|&i| {
                let id = g.modules[i].fx.id;
                let (p, l) = procs.remove(&id).unwrap_or((None, 0));
                (FxSlot::new(id, FxKind::Comp, false, 1.0, p, None, l), l)
            })
            .collect();
        let cables = g
            .cables
            .iter()
            .zip(&plan.delay)
            .filter_map(|(c, d)| {
                let delay = (*d)?;
                let from = c.from.module().map(|id| Src::Module(pos[&id])).unwrap_or(Src::Input);
                let to = c.to.module().map(|id| Dst::Module(pos[&id])).unwrap_or(Dst::Output);
                Some(CableSpec {
                    id: c.id,
                    from,
                    to,
                    ends: (c.from.module(), c.to.module()),
                    gain: if c.mute { 0.0 } else { c.gain },
                    delay,
                })
            })
            .collect();
        PatcherRt::new(SR, BLOCK, mods, cables, plan.latency)
    }

    fn ctx() -> ProcessCtx {
        ProcessCtx { sample_rate: SR, bpm: 120.0, beat: 0.0, playing: true }
    }

    /// Runs `input` (left = right) through `p` in blocks; returns the left output.
    fn run(p: &mut PatcherRt, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity(input.len());
        for chunk in input.chunks(BLOCK) {
            let (mut l, mut r) = (chunk.to_vec(), chunk.to_vec());
            p.process(&mut l, &mut r, &ctx());
            assert_eq!(l, r);
            out.extend(l);
        }
        out
    }

    fn impulse(len: usize, at: usize) -> Vec<f32> {
        let mut x = vec![0.0; len];
        x[at] = 1.0;
        x
    }

    /// From → A (delay 10) → To and From → B (×0.5) → To.
    fn split() -> (Patch, Procs) {
        let g = Patch {
            modules: vec![module(1), module(2)],
            cables: vec![
                cable(10, PatchEnd::Input, m(1)),
                cable(11, m(1), PatchEnd::Output),
                cable(12, PatchEnd::Input, m(2)),
                cable(13, m(2), PatchEnd::Output),
            ],
        };
        let procs = HashMap::from([(1, (delay(10), 10)), (2, (Box::new(Gain(0.5, Some(0))) as Box<dyn Processor>, 0))]);
        (g, procs)
    }

    #[test]
    fn parallel_branches_with_different_latencies_line_up() {
        let (g, procs) = split();
        let mut p = build(&g, procs);
        assert_eq!(p.latency_samples(), 10);
        // the impulse crosses a block boundary on its way through the delay
        let out = run(&mut p, &impulse(4 * BLOCK, BLOCK - 3));
        let peak = BLOCK - 3 + 10;
        assert_eq!(out[peak], 1.5, "both branches arrive together");
        for (i, x) in out.iter().enumerate() {
            if i != peak {
                assert_eq!(*x, 0.0, "nothing early or late at {i}");
            }
        }
    }

    #[test]
    fn a_cable_level_glides_and_mute_silences_its_branch() {
        let (g, procs) = split();
        let mut p = build(&g, procs);
        let _ = p.swap_data(Box::new(Levels(vec![(13, 0.0)])));
        let out = run(&mut p, &vec![1.0; 8 * BLOCK]);
        // both branches arrive after the 10-sample alignment; the ×0.5 one glides out over FADE_S
        let fade = (FADE_S * SR) as usize;
        assert!(out[15] > 1.0 && out[15] < 1.5, "gliding, not cut: {}", out[15]);
        assert!(out.windows(2).skip(11).all(|w| (w[1] - w[0]).abs() <= 1.0 / fade as f32 + 1e-6), "no step past the glide");
        assert!((out[fade + 20] - 1.0).abs() < 1e-6, "only the delayed branch is left");
    }

    #[test]
    fn a_kept_module_keeps_its_tail_and_a_new_cable_fades_in() {
        // old: From → A (delay 100) → To
        let g0 = Patch { modules: vec![module(1)], cables: vec![cable(10, PatchEnd::Input, m(1)), cable(11, m(1), PatchEnd::Output)] };
        let mut p0 = build(&g0, HashMap::from([(1, (delay(100), 100))]));
        let out0 = run(&mut p0, &impulse(BLOCK, 0));
        assert!(out0.iter().all(|&x| x == 0.0), "the impulse is inside A");
        // new: the same, plus From → To (compensated by 100): A is live, so it is carried
        let mut g1 = g0.clone();
        g1.cables.push(cable(12, PatchEnd::Input, PatchEnd::Output));
        let mut p1 = build_with(&g1, HashMap::from([(1, (None, 100))]));
        assert!(p1.adopt(Box::new(p0)).is_none(), "nothing retired before");
        assert!(!p1.handing_off(), "nothing removed and the alignment holds: no fade-out");
        let out1 = run(&mut p1, &vec![0.0; 2 * BLOCK]);
        assert_eq!(out1[100 - BLOCK], 1.0, "A's tail plays on after the swap");
        assert_eq!(out1.iter().filter(|&&x| x != 0.0).count(), 1);
        // the new direct cable starts silent and glides in from the swap on
        let mut p0 = build(&g0, HashMap::from([(1, (delay(100), 100))]));
        let _ = run(&mut p0, &vec![1.0; 4 * BLOCK]);
        let mut p1 = build_with(&g1, HashMap::from([(1, (None, 100))]));
        let _ = p1.adopt(Box::new(p0));
        let out = run(&mut p1, &vec![1.0; 12 * BLOCK]);
        let fade = (FADE_S * SR) as usize;
        assert!((out[0] - 1.0).abs() < 0.01, "A at first, the new cable near silent: {}", out[0]);
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() <= 1.0 / fade as f32 + 1e-6), "a glide, no step");
        assert!((out[out.len() - 1] - 2.0).abs() < 1e-6);
    }

    #[test]
    fn a_carried_module_takes_the_new_settings_of_the_rebuild() {
        // From → A (×0.5) → To, rebuilt because A's settings changed (×0.25): the running
        // processor is carried, and it must play the new settings, not the old
        let g = Patch { modules: vec![module(1)], cables: vec![cable(10, PatchEnd::Input, m(1)), cable(11, m(1), PatchEnd::Output)] };
        let mut p0 = build(&g, HashMap::from([(1, (Box::new(Gain(0.5, Some(0))) as Box<dyn Processor>, 0))]));
        let _ = run(&mut p0, &vec![1.0; BLOCK]);
        let mut p1 = build_with(&g, HashMap::from([(1, (Some(Box::new(Gain(1.0, Some(0))) as Box<dyn Processor>), 0))]));
        let mut pb = crate::processor::ParamBlock::default();
        pb.values[0] = 0.25;
        p1.mods[0].slot.params = Some(pb);
        let _ = p1.adopt(Box::new(p0));
        assert!(!p1.handing_off(), "same wiring: taken over at once");
        let out = run(&mut p1, &vec![1.0; BLOCK]);
        assert!(out.iter().all(|&x| x == 0.25), "the carried processor plays the new settings: {}", out[0]);
    }

    #[test]
    fn a_removed_cable_fades_out_on_the_old_graph() {
        let (g0, procs) = split();
        let mut p0 = build(&g0, procs);
        let _ = run(&mut p0, &vec![1.0; 4 * BLOCK]);
        // new: the ×0.5 branch is gone (cables 12 and 13 and module 2)
        let g1 = Patch { modules: vec![module(1)], cables: vec![cable(10, PatchEnd::Input, m(1)), cable(11, m(1), PatchEnd::Output)] };
        let mut p1 = build_with(&g1, HashMap::from([(1, (None, 10))]));
        let _ = p1.adopt(Box::new(p0));
        assert!(p1.handing_off(), "the removed branch fades out first");
        let out = run(&mut p1, &vec![1.0; 10 * BLOCK]);
        assert!((out[0] - 1.5).abs() < 0.01, "both branches at first: {}", out[0]);
        let fade = (FADE_S * SR) as usize;
        let worst =
            out.windows(2).enumerate().map(|(i, w)| (i, (w[1] - w[0]).abs())).fold((0, 0.0f32), |a, b| if b.1 > a.1 { b } else { a });
        // the branch's two cables glide out together (at most twice one glide's slope)
        assert!(worst.1 <= 1.0 / fade as f32 + 1e-6, "a glide, no step: {worst:?} {:?}", &out[worst.0.saturating_sub(3)..worst.0 + 4]);
        assert!((out[out.len() - 1] - 1.0).abs() < 1e-6, "then only A, carried with its state");
        assert!(!p1.handing_off());
    }

    #[test]
    fn a_swap_that_moves_the_alignment_fades_the_patch_down_and_up() {
        let g0 = Patch { modules: vec![], cables: vec![cable(10, PatchEnd::Input, PatchEnd::Output)] };
        let mut p0 = build(&g0, HashMap::new());
        let _ = run(&mut p0, &vec![1.0; BLOCK]);
        // new: a latent module on a second branch: the direct cable's compensation changes
        let g1 = Patch {
            modules: vec![module(1)],
            cables: vec![cable(10, PatchEnd::Input, PatchEnd::Output), cable(11, PatchEnd::Input, m(1)), cable(12, m(1), PatchEnd::Output)],
        };
        let mut p1 = build(&g1, HashMap::from([(1, (delay(32), 32))]));
        let _ = p1.adopt(Box::new(p0));
        let out = run(&mut p1, &vec![1.0; 20 * BLOCK]);
        let fade = (FADE_S * SR) as usize;
        let low = out.iter().copied().fold(f32::MAX, f32::min);
        assert!(low < 0.05, "the output dips to silence at the handoff: {low}");
        let worst =
            out.windows(2).enumerate().map(|(i, w)| (i, (w[1] - w[0]).abs())).fold((0, 0.0f32), |a, b| if b.1 > a.1 { b } else { a });
        // the output glide meets two new cables gliding in: a few glides' slope, no step
        assert!(worst.1 <= 4.0 / fade as f32 + 1e-3, "and glides both ways: {worst:?} {:?}", &out[worst.0.saturating_sub(3)..worst.0 + 4]);
        assert!((out[out.len() - 1] - 2.0).abs() < 1e-6, "then both branches, lined up");
    }

    #[test]
    fn monitoring_skips_only_the_latent_module_and_then_lines_up_again() {
        let (g, procs) = split();
        let p = build(&g, procs);
        let mut slot = FxSlot::new(9, FxKind::Patcher, false, 1.0, Some(Box::new(p)), None, 10);
        let (mut dl, mut dr) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        let (mut l, mut r) = (impulse(BLOCK, 5), impulse(BLOCK, 5));
        monitor(&mut slot, &mut l, &mut r, &mut dl, &mut dr, &ctx());
        assert_eq!(l[5], 1.5, "the latent branch passes dry, the ×0.5 one still processes, both at once");
        assert!(l.iter().enumerate().all(|(i, &x)| i == 5 || x == 0.0));
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        monitor(&mut slot, &mut l, &mut r, &mut dl, &mut dr, &ctx());
        assert!(l.iter().all(|&x| x == 0.0), "no late copy while monitoring");
        // monitoring ends: normal processing, with nothing stale replayed from the lines
        let mut b = slot.proc.take().unwrap();
        let out = run(b.as_patcher().unwrap(), &impulse(2 * BLOCK, 0));
        assert_eq!(out[10], 1.5);
        assert!(out.iter().enumerate().all(|(i, &x)| i == 10 || x == 0.0), "{out:?}");
    }

    #[test]
    fn the_tail_is_the_longest_path_and_park_settles_every_module() {
        let (g, procs) = split();
        let mut p = build(&g, procs);
        // via A: its dry-path line (10) and its tail (10); via B: the cable's compensation (10)
        assert_eq!(p.tail_samples(), Some(20));
        let _ = run(&mut p, &impulse(BLOCK, 60));
        p.park();
        let out = run(&mut p, &vec![0.0; BLOCK]);
        assert!(out.iter().all(|&x| x == 0.0), "park left nothing in A or in the lines");
        // an unknown tail on a path keeps the patch awake
        let (g, mut procs) = split();
        procs.insert(2, (Box::new(Gain(1.0, None)), 0));
        assert_eq!(build(&g, procs).tail_samples(), None);
        // but not off every path: module 3 feeds nothing that reaches To Synkopa
        let (mut g, mut procs) = split();
        g.modules.push(module(3));
        g.cables.push(cable(14, PatchEnd::Input, m(3)));
        procs.insert(3, (Box::new(Gain(1.0, None)), 0));
        assert_eq!(build(&g, procs).tail_samples(), Some(20));
    }

    #[test]
    fn a_routed_nowhere_graph_is_silent_and_a_passthrough_is_unity() {
        let g = Patch { modules: vec![module(1)], cables: vec![cable(10, PatchEnd::Input, m(1))] };
        let mut p = build(&g, HashMap::from([(1, (delay(3), 3))]));
        assert_eq!(p.latency_samples(), 0);
        assert!(run(&mut p, &vec![1.0; BLOCK]).iter().all(|&x| x == 0.0));
        let mut pass = PatcherRt::passthrough(SR, BLOCK);
        assert_eq!(run(&mut pass, &vec![0.25; BLOCK]), vec![0.25; BLOCK]);
        assert!(!pass.runs());
    }
}
