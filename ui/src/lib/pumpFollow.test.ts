// Follow picks how Pump hears a kick insert: by its notes when notes reach it, by its sound otherwise.
import { describe, expect, it } from 'vitest';
import type { Project } from '../api/types';
import { notesReach } from './pump';

const proj = (p: Partial<Project>) => ({ channels: [], clips: [], tracks: [], patterns: [], ...p }) as unknown as Project;

describe('notesReach', () => {
  it('a channel routed to the insert plays notes into it', () => {
    expect(notesReach(proj({ channels: [{ insert: 5 }] as Project['channels'] }), 5)).toBe(true);
  });
  it('a pattern clip plays into its track insert only through channels without their own', () => {
    const tracks = [{ insert: 2 }, { insert: 5 }] as Project['tracks'];
    const chans = [{ id: 1, insert: null }, { id: 2, insert: 9 }] as Project['channels'];
    const clips = [{ kind: 'pat', track: 1, ref: 7, muted: false }] as Project['clips'];
    const pat = (ch: number, muted = false) => [{ id: 7, notes: [{ ch, step: 0, len: 1, muted }] }] as Project['patterns'];
    expect(notesReach(proj({ tracks, channels: chans, clips, patterns: pat(1) }), 5)).toBe(true);
    expect(notesReach(proj({ tracks, channels: chans, clips, patterns: pat(1) }), 2)).toBe(false);
    // every note's channel has its own insert: the notes go around the track
    expect(notesReach(proj({ tracks, channels: chans, clips, patterns: pat(2) }), 5)).toBe(false);
    // muted notes and muted clips play nothing
    expect(notesReach(proj({ tracks, channels: chans, clips, patterns: pat(1, true) }), 5)).toBe(false);
    expect(notesReach(proj({ tracks, channels: chans, clips: [{ ...clips[0], muted: true }], patterns: pat(1) }), 5)).toBe(false);
  });
  it('audio clips alone mean the sound has to be heard', () => {
    const p = proj({ tracks: [{ insert: 5 }] as Project['tracks'], clips: [{ kind: 'audio', track: 0 }] as Project['clips'] });
    expect(notesReach(p, 5)).toBe(false);
  });
});
