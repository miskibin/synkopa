//! What a MIDI or MusicXML import leaves tidy: the starter channels nobody used can make room for
//! the file's own, and no two channels it makes share a name.
//! `ui/src/lib/importTidy.ts` is the browser mock's twin; keep the two in step.

use std::collections::HashSet;

use wave_engine::{AutoTarget, Channel, ChannelSrc, Op, Project};

use crate::midi_actions::free_inserts;

/// The starter channels (Kick, Clap, Hat, Snare) that are still exactly as a new project makes
/// them: no notes, loops or automation, no MIDI link, and an insert of their own that nobody
/// prepared or routed anything else into. Anything changed is the user's and is not listed.
fn unused_starter(p: &Project) -> Vec<&Channel> {
    let fresh = Project::empty();
    let path = |p: &Project, c: &Channel| c.sample_source().and_then(|s| p.sources.iter().find(|x| x.id == s)).map(|s| s.path.clone());
    let kit = &fresh.channels;
    p.channels
        .iter()
        .filter(|c| {
            let Some(made) = kit.iter().find(|k| k.name == c.name) else { return false };
            let same_src = match (&made.src, &c.src) {
                (ChannelSrc::Sample { sampler: a, slices: x, .. }, ChannelSrc::Sample { sampler: b, slices: y, .. }) => a == b && x == y,
                _ => false,
            };
            let as_made = same_src
                && path(&fresh, made) == path(p, c)
                // a project from before the kit had inserts plays it through its track
                && (c.insert.is_none() || c.insert == made.insert)
                && **c == Channel { id: c.id, src: c.src.clone(), insert: c.insert, ..made.clone() };
            as_made && !in_use(p, c)
        })
        .collect()
}

fn in_use(p: &Project, c: &Channel) -> bool {
    let id = c.id;
    let links = |t: &AutoTarget| match t {
        AutoTarget::ChanVol { id: x } | AutoTarget::ChanPan { id: x } => *x == id,
        AutoTarget::InsertVol { id: x }
        | AutoTarget::InsertPan { id: x }
        | AutoTarget::InsertWidth { id: x }
        | AutoTarget::InsertEq { id: x, .. } => Some(*x) == c.insert,
        _ => false,
    };
    p.patterns.iter().any(|t| {
        t.notes.iter().any(|n| n.ch == id)
            || t.channel_loops.contains_key(&id)
            || t.channel_rates.contains_key(&id)
            || t.channel_loop_modes.contains_key(&id)
    }) || p.automations.iter().any(|a| links(&a.target))
        || p.cc_maps.iter().any(|m| links(&m.target))
        || c.insert.is_some_and(|i| !free_inserts(&without(p, c)).contains(&i))
}

/// The project once `c` is gone and its insert has the plain name a new insert has. An insert the
/// user renamed keeps its name (and so is not free).
fn without(p: &Project, c: &Channel) -> Project {
    let mut q = p.clone();
    q.channels.retain(|x| x.id != c.id);
    if let Some(m) = q.inserts.iter_mut().find(|m| Some(m.id) == c.insert && m.name == c.name) {
        m.name = format!("Insert {}", m.id);
    }
    q
}

/// The names of the starter channels an import may take away, for its dialog.
pub(crate) fn unused_starter_names(p: &Project) -> Vec<String> {
    unused_starter(p).into_iter().map(|c| c.name.clone()).collect()
}

/// The ops that take the unused starter channels away and free their inserts, and the project as
/// it is after them.
pub(crate) fn drop_starter(p: &Project) -> (Vec<Op>, Project) {
    let mut q = p.clone();
    let mut ops = vec![];
    for c in unused_starter(p) {
        q = without(&q, c);
        ops.push(Op::RemoveChannel { id: c.id });
        if let Some(m) = q.inserts.iter().find(|m| Some(m.id) == c.insert) {
            ops.push(Op::PutInsert { insert: m.clone() });
        }
    }
    (ops, q)
}

/// `wanted` with the repeats numbered: "Strings", "Strings 2" (after a digit "Violin 1 (2)"), also
/// against the channels the project has. A number never takes the name of another part.
pub(crate) fn numbered(p: &Project, wanted: &[&str]) -> Vec<String> {
    let key = |s: &str| s.trim().to_lowercase();
    let mut used: HashSet<String> = p.channels.iter().map(|c| key(&c.name)).collect();
    let asked: HashSet<String> = wanted.iter().map(|w| key(w)).collect();
    wanted
        .iter()
        .map(|w| {
            let w = w.trim();
            let mut name = w.to_string();
            let mut k = 2;
            while used.contains(&key(&name)) || (k > 2 && asked.contains(&key(&name))) {
                name = if w.ends_with(|c: char| c.is_ascii_digit()) { format!("{w} ({k})") } else { format!("{w} {k}") };
                k += 1;
            }
            used.insert(key(&name));
            name
        })
        .collect()
}

/// The next of the names `numbered` gave, in the order they were asked for.
pub(crate) struct Names(std::vec::IntoIter<String>);

impl Names {
    pub(crate) fn new(p: &Project, wanted: &[&str]) -> Self {
        Self(numbered(p, wanted).into_iter())
    }
    pub(crate) fn next(&mut self) -> String {
        self.0.next().unwrap_or_default()
    }
}
