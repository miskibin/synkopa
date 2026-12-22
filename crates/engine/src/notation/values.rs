//! Written values: how a stretch of time inside a bar divides into noteheads or rests. The
//! bar's own hierarchy decides (bar, half bar, beat, half beat …): a value may hide a
//! boundary only when a reader still sees the beat through it, as with a quarter between two
//! eighths; otherwise the note is written as tied pieces that show it. Triplets are read as
//! whole groups, and inside a group the same rules apply to its own three beats.

/// Units per straight note type, longest first (a quarter is 48).
pub const TYPE_UNITS: [u32; 8] = [384, 192, 96, 48, 24, 12, 6, 3];

/// The bar's shape, in units.
#[derive(Clone, Copy, Debug)]
pub struct Meter {
    pub bar: u32,
    /// The felt beat: a dotted value in compound meters.
    pub beat: u32,
    /// Three small notes to the beat (6/8, 9/8, 12/8 …).
    pub compound: bool,
}

impl Meter {
    pub fn new(num: u8, den: u8) -> Self {
        let small = 192 / den as u32;
        let compound = num.is_multiple_of(3) && den >= 8;
        Meter { bar: num as u32 * small, beat: if compound { small * 3 } else { small }, compound }
    }

    /// How strong a position is: 10 the barline, 9 the half bar, 8 a beat, then each halving.
    fn level(&self, p: u32) -> u32 {
        let beats = self.bar / self.beat;
        if p.is_multiple_of(self.bar) {
            return 10;
        }
        if beats >= 4 && beats.is_multiple_of(2) && p == self.bar / 2 {
            return 9;
        }
        if p.is_multiple_of(self.beat) {
            return 8;
        }
        let mut unit = if self.compound { self.beat / 3 } else { self.beat / 2 };
        let mut level = 7;
        while unit > 3 && level > 1 {
            if p.is_multiple_of(unit) {
                return level;
            }
            unit = unit.div_ceil(2);
            level -= 1;
        }
        1
    }

    fn unit(&self, level: u32) -> u32 {
        match level {
            10 => self.bar,
            9 => self.bar / 2,
            8 => self.beat,
            l => (if self.compound { self.beat / 3 } else { self.beat / 2 }) >> (7 - l),
        }
    }

    /// Whether one value from `a` to `b` leaves the meter readable.
    fn reads(&self, a: u32, b: u32, rest: bool) -> bool {
        let from = self.level(a);
        let mut hidden = 0;
        let mut p = a / 3 * 3 + 3;
        while p < b {
            hidden = hidden.max(self.level(p));
            p += 3;
        }
        if hidden == 0 {
            return true;
        }
        // a value over whole dotted beats must end on one
        if self.compound && hidden >= 8 && (from < 8 || !b.is_multiple_of(self.beat)) {
            return false;
        }
        if rest {
            // beats of silence are counted one by one in a bar of three
            let three = !self.compound && self.bar == 3 * self.beat;
            return from > hidden && !(three && hidden == 8);
        }
        if from >= hidden {
            return true;
        }
        // … or a dotted beat starting on a beat, which engravers read across the half bar
        hidden - from == 1 && (b - a == 2 * self.unit(from) || self.level(b) >= hidden || (from == 8 && self.level(b) == 7))
    }
}

/// Whether music in bars of `bar` units moves in dotted beats (6/8) rather than plain ones
/// (3/4): a pattern knows how long its bar is, not how it is counted. `notes` are (start, end).
/// Plain beats win unless the music clearly says otherwise.
pub fn dotted_beats(notes: &[(u32, u32)], bar: u32) -> bool {
    let (plain, dotted) = (Meter { bar, beat: 48, compound: false }, Meter { bar, beat: 72, compound: true });
    let mut votes = 0i32;
    for (i, &(a, b)) in notes.iter().enumerate() {
        if i > 0 && notes[i - 1] == (a, b) {
            continue; // a chord votes once
        }
        let (ties, ties_dotted) = (signs(a, b, &plain, false), signs(a, b, &dotted, false));
        votes += 2 * (ties as i32 - ties_dotted as i32);
        // a note on the dotted beat that lasts, against one on a plain beat inside it
        votes += match a % 144 {
            72 if b - a >= 24 => 2,
            48 | 96 if b - a >= 48 => -2,
            48 | 96 => -1,
            _ => 0,
        };
    }
    votes > 2
}

/// One written value: where it starts and ends, its note type (an index into
/// [`TYPE_UNITS`]), its dots and the tuplet it is under.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub start: u32,
    pub end: u32,
    pub type_ix: u8,
    pub dots: u8,
    pub tuplet: Option<(u8, u8)>,
    /// Written a little shorter or longer than it lasts: no value fits exactly.
    pub rough: bool,
}

/// A triplet group: three equal notes in the time of two, somewhere in the bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    pub start: u32,
    pub len: u32,
}

/// The triplet groups a voice's note boundaries need. `edges` are sorted, inside one bar.
pub fn triplets(edges: &[u32], meter: &Meter) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for &p in edges {
        if p % 3 == 0 || out.last().is_some_and(|g| p < g.start + g.len) {
            continue;
        }
        let fits = |len: u32, part: u32| {
            let start = p / len * len;
            start + len <= meter.bar
                && out.last().is_none_or(|g: &Group| g.start + g.len <= start)
                && edges.iter().filter(|&&e| e > start && e < start + len).all(|e| (e - start).is_multiple_of(part))
        };
        // the widest group its notes fill evenly, then the beat, then half of it
        let small = meter.beat / if meter.compound { 3 } else { 1 };
        let tries = [
            (small * 4, small * 4 / 3),
            (small * 2, small * 2 / 3),
            (small, small / 3),
            (small / 2, small / 6),
            (small, small / 6),
            (small, small / 12),
        ];
        let hit = tries.iter().find(|&&(len, part)| {
            len >= 6 && part >= 2 && len.is_multiple_of(3 * part) && (len <= small || !meter.compound) && fits(len, part)
        });
        if let Some(&(len, _)) = hit {
            out.push(Group { start: p / len * len, len });
        }
    }
    out
}

/// Writes the stretch `a..b` of a bar as values.
pub fn write(a: u32, b: u32, meter: &Meter, groups: &[Group], rest: bool, out: &mut Vec<Piece>) {
    let mut at = a;
    for g in groups {
        let end = g.start + g.len;
        if end <= at || g.start >= b {
            continue;
        }
        if g.start > at {
            straight(at, g.start, meter, rest, out);
            at = g.start;
        }
        let to = end.min(b);
        // inside the group time runs at 3:2, over three beats of its own
        let own = Meter { bar: g.len * 3 / 2, beat: g.len / 2, compound: false };
        let first = out.len();
        straight((at - g.start) * 3 / 2, (to - g.start) * 3 / 2, &own, rest, out);
        for p in &mut out[first..] {
            (p.start, p.end) = (g.start + p.start * 2 / 3, g.start + p.end * 2 / 3);
            p.tuplet = Some((3, 2));
        }
        at = to;
    }
    if at < b {
        straight(at, b, meter, rest, out);
    }
}

/// The fewest values that read well, the longer one first where that is a tie.
fn straight(a: u32, b: u32, meter: &Meter, rest: bool, out: &mut Vec<Piece>) {
    if !a.is_multiple_of(3) || !b.is_multiple_of(3) {
        return rough(a, b, out);
    }
    let n = ((b - a) / 3) as usize;
    let mut best: Vec<(f32, usize, u8, u8)> = vec![(f32::MAX, 0, 0, 0); n + 1];
    best[n].0 = 0.0;
    for i in (0..n).rev() {
        let s = a + i as u32 * 3;
        for (ix, &units) in TYPE_UNITS.iter().enumerate() {
            for (dots, len) in [(0u8, units), (1, units * 3 / 2), (2, units * 7 / 4)] {
                // smaller values than a 64th do not exist, so the dot has to land on one
                if (dots == 1 && units % 6 != 0) || (dots == 2 && units % 12 != 0) || s + len > b {
                    continue;
                }
                // two dots read only where everything halves: a 7/8 bar is a half and a dotted quarter
                if dots == 2 && !matches!(meter.bar / meter.beat, 1 | 2 | 4) {
                    continue;
                }
                if rest && dots > 0 && !(meter.compound && len.is_multiple_of(meter.beat)) {
                    continue;
                }
                let j = i + (len / 3) as usize;
                let cost = 1.0 + best[j].0 + if dots == 2 { 0.4 } else { 0.0 };
                if cost < best[i].0 - 1e-4 && meter.reads(s, s + len, rest) {
                    best[i] = (cost, j, ix as u8, dots);
                }
            }
        }
    }
    let mut i = 0;
    while i < n {
        let (_, j, type_ix, dots) = best[i];
        out.push(Piece { start: a + i as u32 * 3, end: a + j as u32 * 3, type_ix, dots, tuplet: None, rough: false });
        i = j;
    }
}

/// A stretch off every line: the nearest values, the last one carrying what is left over.
fn rough(a: u32, b: u32, out: &mut Vec<Piece>) {
    let mut at = a;
    while at < b {
        let left = b - at;
        let ix = TYPE_UNITS.iter().position(|&u| u <= left).unwrap_or(TYPE_UNITS.len() - 1);
        let units = TYPE_UNITS[ix];
        let end = if left <= units + 6 { b } else { at + units };
        out.push(Piece { start: at, end, type_ix: ix as u8, dots: 0, tuplet: None, rough: end - at != units });
        at = end;
    }
}

/// How many signs `a..b` takes, which is how hard it is to read.
pub fn signs(a: u32, b: u32, meter: &Meter, rest: bool) -> usize {
    let mut out = Vec::new();
    let mut at = a;
    while at < b {
        let bar = at / meter.bar * meter.bar;
        let to = b.min(bar + meter.bar);
        write(at - bar, to - bar, meter, &[], rest, &mut out);
        at = to;
    }
    out.len()
}

/// Five, six, seven … equal notes in the time of a straight value: runs no single value
/// spells. `spans` are a voice's attacks in one bar as (start, end, whole): `whole` is false
/// for pieces tied over the barline. Returns each run's member as (index, piece).
pub fn runs(spans: &[(u32, u32, bool)]) -> Vec<(usize, Piece)> {
    let plain = |u: u32| TYPE_UNITS.iter().any(|&t| u == t || (t % 2 == 0 && u == t * 3 / 2));
    let mut out = Vec::new();
    let mut a = 0;
    while a + 3 < spans.len() {
        let mut best: Option<(usize, u8, (u8, u8), f32)> = None;
        let start = spans[a].0;
        for j in a..spans.len() {
            if !spans[j].2 || (j > a && spans[j].0 != spans[j - 1].1) {
                break;
            }
            let (k, span) = ((j - a + 1) as u32, spans[j].1 - start);
            if k < 5 || !plain(span) || k > 15 {
                continue;
            }
            let share = span as f32 / k as f32;
            // written as the shortest straight value not shorter than the share
            let Some(ix) = TYPE_UNITS.iter().rposition(|&u| u as f32 >= share) else { break };
            if span % TYPE_UNITS[ix] != 0 {
                continue;
            }
            let normal = span / TYPE_UNITS[ix];
            if normal == k {
                break; // straight notes: nothing starts here
            }
            let off = (a..=j).map(|g| ((spans[g].1 - spans[g].0) as f32 - share).abs()).fold(0.0, f32::max);
            let needs = spans[a..=j].iter().any(|s| s.0 % 3 != 0 && s.0 % 4 != 0);
            if off <= 2.0 && needs && best.is_none_or(|b| off < b.3) {
                best = Some((j, ix as u8, (k as u8, normal as u8), off));
            }
        }
        if let Some((j, type_ix, ratio, _)) = best {
            for (i, s) in spans.iter().enumerate().take(j + 1).skip(a) {
                out.push((i, Piece { start: s.0, end: s.1, type_ix, dots: 0, tuplet: Some(ratio), rough: false }));
            }
            a = j + 1;
        } else {
            a += 1;
        }
    }
    out
}
