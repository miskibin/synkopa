// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, waitFor } from '@solidjs/testing-library';
import { CleanupDialog } from './CleanupDialog';
import { openCleanup, closeCleanup, CLEANUP } from '../state/cleanup';
import { replaceState, S } from '../state/store';
import { getBackend } from '../api/backend';
import type { MockBackend } from '../api/mock';

afterEach(() => {
  closeCleanup();
  cleanup();
});

async function mountWithAudioClip(filePath = 'C:\\\\takes\\\\guitar-room.wav') {
  const mock = (await getBackend()) as MockBackend;
  await mock.projectNew();
  await mock.importAudio({ paths: [filePath], track: 0, beat: 0 });
  replaceState(await mock.getState());
  const clip = S.project.clips.find(c => c.kind === 'audio')!;
  const view = render(() => <CleanupDialog />);
  return { mock, clip, view };
}

describe('CleanupDialog', () => {
  it('opens with analysis results, toggles repairs, and applies cleanup', async () => {
    const { mock, clip, view } = await mountWithAudioClip();
    const applySpy = vi.spyOn(mock, 'cleanupApply');

    openCleanup(clip.id);
    await waitFor(() => expect(view.container.querySelector('[data-cleanup-dialog]')).toBeTruthy());
    await waitFor(() => expect(CLEANUP.analyzing).toBe(false));

    expect(view.container.textContent).toContain('Noise floor');
    expect(view.container.textContent).toContain('50 Hz');

    const applyBtn = view.container.querySelector('[data-cleanup-apply]') as HTMLButtonElement;
    expect(applyBtn).toBeTruthy();
    expect(applyBtn.disabled).toBe(false);

    fireEvent.click(applyBtn);
    await waitFor(() => expect(applySpy).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(CLEANUP.win).toBeNull());
  });

  it('shows the DeepFilterNet3 download notice when Speech mode is selected and model is not installed', async () => {
    const { clip, view } = await mountWithAudioClip();
    openCleanup(clip.id);
    await waitFor(() => expect(CLEANUP.analyzing).toBe(false));

    expect(view.container.querySelector('.clean-box')).toBeNull();

    const speechBtn = view.container.querySelector('[data-clean-mode="speech"]') as HTMLButtonElement;
    fireEvent.click(speechBtn);

    await waitFor(() => expect(view.container.querySelector('.clean-box')).toBeTruthy());
    const applyBtn = view.container.querySelector('[data-cleanup-apply]') as HTMLButtonElement;
    expect(applyBtn.textContent).toContain('Download');
  });

  it('previews original and cleaned audio from the dialog', async () => {
    const { mock, clip, view } = await mountWithAudioClip();
    const previewSpy = vi.spyOn(mock, 'cleanupPreview');
    openCleanup(clip.id);
    await waitFor(() => expect(CLEANUP.analyzing).toBe(false));

    const origBtn = view.container.querySelector('[data-clean-preview="original"]') as HTMLButtonElement;
    const cleanBtn = view.container.querySelector('[data-clean-preview="cleaned"]') as HTMLButtonElement;

    fireEvent.click(origBtn);
    await waitFor(() => expect(previewSpy).toHaveBeenCalledWith(clip.id, expect.any(Object), 'original'));

    fireEvent.click(cleanBtn);
    await waitFor(() => expect(previewSpy).toHaveBeenCalledWith(clip.id, expect.any(Object), 'cleaned'));
  });
});
