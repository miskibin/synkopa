import { describe, expect, it } from 'vitest';
import { notePreview } from './importTidy';

// the same cases as app/src/import_tidy.rs
describe('notePreview', () => {
  it('shows repeats apart and stays short', () => {
    expect(notePreview([[60, 0, 4], [60, 4, 4], [67, 2, 1], [36, 8, 0]], 8)).toEqual([[199, 200, 36], [0, 99, 60], [100, 199, 60], [50, 74, 67]]);
    expect(notePreview([], 0)).toEqual([]);
    expect(notePreview(Array.from({ length: 60000 }, (_, i) => [60, i * 0.25, 0.25]), 15000)).toEqual([[0, 200, 60]]);
  });
});
