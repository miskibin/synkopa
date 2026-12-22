//! What a MIDI or MusicXML import leaves tidy: the starter channels nobody used can make room for
//! the file's own, and no two channels it makes share a name.
//! `ui/src/lib/importTidy.ts` is the browser mock's twin; keep the two in step.

use std::borrow::Cow;
use std::collections::HashSet;

use wave_engine::{AutoTarget, Channel, ChannelSrc, Op, Project};

use crate::midi_actions::free_inserts_without;

/// The starter channels (Kick, Clap, Hat, Snare) that are still exactly as a new project makes
/// them: no notes, loops or automation, no MIDI link, and an insert of their own that nobody
/// prepared or routed anything else into. Anything changed is the user's and is not listed.
fn unused_starter(p: &Project) -> Vec<&Channel> {
    let fresh = Project::empty();
    let path = |p: &Project, c: &Channel| c.sample_source().and_then(|s| p.sources.iter().find(|x| x.id == s)).map(|s| s.path.clone());
    let kit = &fresh.channels;
    let insert_color = |p: &Project, c: &Channel| p.inserts.iter().find(|m| Some(m.id) == c.insert).map(|m| m.color.clone());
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
                && (c.insert.is_none() || (c.insert == made.insert && insert_color(p, c) == insert_color(&fresh, made)))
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
        || c.insert.is_some_and(|i| !free_inserts_without(p, Some(c)).contains(&i))
}

/// The names of the starter channels an import may take away, for its dialog.
pub(crate) fn unused_starter_names(p: &Project) -> Vec<String> {
    unused_starter(p).into_iter().map(|c| c.name.clone()).collect()
}

/// The ops that take the unused starter channels away and free their inserts, and the project as
/// it is after them (copied once, and only when there is something to take away).
pub(crate) fn drop_starter(p: &Project) -> (Vec<Op>, Cow<'_, Project>) {
    let gone = unused_starter(p);
    if gone.is_empty() {
        return (vec![], Cow::Borrowed(p));
    }
    let mut q = p.clone();
    let mut ops = vec![];
    for c in gone {
        q.channels.retain(|x| x.id != c.id);
        ops.push(Op::RemoveChannel { id: c.id });
        if let Some(m) = q.inserts.iter_mut().find(|m| Some(m.id) == c.insert) {
            // the plain name a new insert has: the next channel names it
            if m.name == c.name {
                m.name = format!("Insert {}", m.id);
            }
            ops.push(Op::PutInsert { insert: m.clone() });
        }
    }
    (ops, Cow::Owned(q))
}

/// Columns of a [`note_preview`]: the file's length in this many steps.
const PREVIEW_COLS: usize = 200;

/// A part's notes (`(key, start, len)`, any unit) as the import window draws them: runs
/// `[from, to, key]` in 200ths of the file's length, so a long file stays a short reply. A held
/// note stops short of the next, so repeats show. `ui/src/lib/importTidy.ts` has the mock's twin.
pub(crate) fn note_preview(notes: impl Iterator<Item = (u8, f64, f64)>, end: f64) -> Vec<[usize; 3]> {
    if end <= 0.0 {
        return vec![];
    }
    let at = |x: f64| ((x / end * PREVIEW_COLS as f64).round().max(0.0) as usize).min(PREVIEW_COLS);
    let mut keys: std::collections::BTreeMap<u8, [bool; PREVIEW_COLS]> = Default::default();
    for (key, start, len) in notes {
        let (a, to) = (at(start).min(PREVIEW_COLS - 1), at(start + len));
        let b = (if to > a + 2 { to - 1 } else { to }).max(a + 1);
        keys.entry(key).or_insert([false; PREVIEW_COLS])[a..b].fill(true);
    }
    let mut runs: Vec<[usize; 3]> = vec![];
    for (key, on) in keys {
        let first = runs.len();
        for x in (0..PREVIEW_COLS).filter(|x| on[*x]) {
            match runs[first..].last_mut() {
                Some(r) if r[1] == x => r[1] += 1,
                _ => runs.push([x, x + 1, key as usize]),
            }
        }
    }
    runs
}

/// A part's name as the import shows it; a score may leave it empty.
pub(crate) fn part_name(name: &str) -> &str {
    match name.trim() {
        "" => "Part",
        n => n,
    }
}

/// `wanted` with the repeats numbered: "Strings", "Strings 2" (after a digit "Violin 1 (2)"), also
/// against the channels the project has; a part without a name is a "Part". A number never takes the name of another part.
pub(crate) fn numbered(p: &Project, wanted: &[&str]) -> Vec<String> {
    let key = |s: &str| s.trim().to_lowercase();
    let mut used: HashSet<String> = p.channels.iter().map(|c| key(&c.name)).collect();
    let asked: HashSet<String> = wanted.iter().map(|w| key(w)).collect();
    wanted
        .iter()
        .map(|w| {
            let w = part_name(w);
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

#[cfg(test)]
mod tests {
    use super::note_preview;

    /// The mock's twin has the same cases (`ui/src/lib/importTidy.test.ts`).
    #[test]
    fn a_preview_shows_repeats_apart_and_stays_short() {
        let notes = [(60, 0.0, 4.0), (60, 4.0, 4.0), (67, 2.0, 1.0), (36, 8.0, 0.0)];
        assert_eq!(note_preview(notes.into_iter(), 8.0), [[199, 200, 36], [0, 99, 60], [100, 199, 60], [50, 74, 67]]);
        assert!(note_preview(std::iter::empty(), 0.0).is_empty());
        // an hour of 16ths on one key is one run
        let long = note_preview((0..60_000).map(|i| (60, f64::from(i) * 0.25, 0.25)), 15_000.0);
        assert_eq!(long, [[0, 200, 60]]);
    }
}
