// The notes the browser mock's playback passes, for the instruments that show what they play.
import type { Id, Note, Project } from './types';

/** A note to play: channel, key, velocity, seconds. */
type Strike = (ch: Id, key: number, vel: number, seconds: number) => void;

export class MockNotes {
  private songAt: number | null = null;
  private patAt: { id: Id; beat: number } | null = null;

  /** `song`, `pat`: where playback is, null when it is not. `roots`: the channels asked about, and their root keys. */
  step(project: Project, roots: Map<Id, number>, song: number | null, pat: { id: Id; beat: number } | null, strike: Strike) {
    if (roots.size) this.pass(project, roots, song, pat, strike);
    this.songAt = song; this.patAt = pat;
  }

  private pass(project: Project, roots: Map<Id, number>, song: number | null, pat: { id: Id; beat: number } | null, strike: Strike) {
    const spb = 60 / project.bpm;
    const notes = (list: Note[], from: number, to: number) => {
      for (const n of list) {
        if (!roots.has(n.ch) || n.step / 4 < from || n.step / 4 >= to) continue;
        strike(n.ch, n.p ?? roots.get(n.ch)!, n.v ?? 0.8, (n.len / 4) * spb);
      }
    };
    if (song != null && this.songAt != null && song > this.songAt && song - this.songAt < 1) for (const c of project.clips) {
      if (c.kind !== 'pat' || c.muted || project.tracks[c.track]?.muted || song < c.start || this.songAt >= c.start + c.len) continue;
      const pt = project.patterns.find(x => x.id === c.ref); if (!pt) continue;
      const a = Math.max(this.songAt, c.start) - c.start + c.offset, len = song - Math.max(this.songAt, c.start), at = a % pt.len;
      notes(pt.notes, at, at + len);
      if (at + len > pt.len) notes(pt.notes, 0, at + len - pt.len);
    }
    if (pat && this.patAt?.id === pat.id) {
      const pt = project.patterns.find(x => x.id === pat.id);
      if (pt) { if (pat.beat >= this.patAt.beat) notes(pt.notes, this.patAt.beat, pat.beat); else notes(pt.notes, 0, pat.beat); }
    } else if (pat) notes(project.patterns.find(x => x.id === pat.id)?.notes ?? [], 0, pat.beat);
  }
}
