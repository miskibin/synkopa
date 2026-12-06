// Follow picks how Pump hears a kick insert: by its notes when notes reach it, by its sound otherwise.
import { describe, expect, it } from 'vitest';
import type { Project } from '../api/types';
import { notesReach } from './pump';

const proj = (p: Partial<Project>) => ({ channels: [], clips: [], tracks: [], ...p }) as unknown as Project;

describe('notesReach', () => {
  it('a channel routed to the insert plays notes into it', () => {
    expect(notesReach(proj({ channels: [{ insert: 5 }] as Project['channels'] }), 5)).toBe(true);
  });
  it('a pattern clip on a track that plays into the insert does too', () => {
    const p = proj({ tracks: [{ insert: 2 }, { insert: 5 }] as Project['tracks'], clips: [{ kind: 'pat', track: 1 }] as Project['clips'] });
    expect(notesReach(p, 5)).toBe(true);
    expect(notesReach(p, 2)).toBe(false);
  });
  it('audio clips alone mean the sound has to be heard', () => {
    const p = proj({ tracks: [{ insert: 5 }] as Project['tracks'], clips: [{ kind: 'audio', track: 0 }] as Project['clips'] });
    expect(notesReach(p, 5)).toBe(false);
  });
});
