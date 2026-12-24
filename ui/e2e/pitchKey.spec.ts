import { engine, expect, test } from './fixtures';

type Mock = import('../src/api/mock').MockBackend;

test('the Pitch editor starts in the song key and follows it, showing the note and the scale', async ({ app }) => {
  const mock = (key: number, scale: number) => app.evaluate(([k, s]) => (window as unknown as { __waveMock: Mock }).__waveMock.applyOps([{ op: 'setKey', key: k, scale: s }]), [key, scale]);
  await mock(9, 2);
  const id = await app.evaluate(async () => {
    const mock = (window as unknown as { __waveMock: Mock }).__waveMock;
    await mock.importAudio({ paths: ['C:/Music/Vocal take.wav'], track: 0, beat: 0 });
    const st = await mock.getState();
    return st.project.clips.find(c => c.kind === 'audio')?.id ?? null;
  });
  expect(id).not.toBeNull();
  await app.evaluate(async clip => { const A = await import('/src/state/actions.ts' as string); A.openPitchEditor(clip); }, id);
  const win = app.locator('.pitchwin');
  const key = win.locator('select').nth(0), scale = win.locator('select').nth(1);
  await expect(key).toHaveValue('9');
  await expect(scale).toHaveValue('2');
  await mock(4, 1);
  await expect(key).toHaveValue('4');
  await expect(scale).toHaveValue('1');
  // a pick here is the editor's own, and "Song key" goes back
  await key.selectOption('7');
  await expect(key).toHaveValue('7');
  await win.getByRole('button', { name: 'Song key' }).click();
  await expect(key).toHaveValue('4');
});

test('a Pitch Correct added to an insert starts in the song key, and a preset keeps it', async ({ app }) => {
  const made = await app.evaluate(async () => {
    await (window as unknown as { __waveMock: Mock }).__waveMock.applyOps([{ op: 'setKey', key: 9, scale: 2 }]);
    const A = await import('/src/state/actions.ts' as string), { S } = await import('/src/state/store.ts' as string);
    while (S.project.key !== 9) await new Promise(r => setTimeout(r, 20));
    A.addFx(1, 'tune');
    return S.project.inserts.find((m: { id: number }) => m.id === 1).fx.at(-1).id as number;
  });
  const params = async () => (await engine(app)).project.inserts.flatMap(m => m.fx).find(f => f.id === made)?.params;
  await expect.poll(params).toMatchObject({ key: 9, scale: 2 });
  await app.evaluate(async id => { const A = await import('/src/state/actions.ts' as string); A.loadPreset(id, 1); }, made);
  await expect.poll(params).toMatchObject({ key: 9, scale: 2, flex: 30 });
});

test('Pitch Correct uses the clip insert even when its track feeds Master', async ({ app }) => {
  const id = await app.evaluate(async () => {
    const mock = (window as unknown as { __waveMock: Mock }).__waveMock;
    const take = await mock.importAudio({ paths: ['C:/Music/Vocal take.wav'], track: 0, beat: 0 });
    const { project } = await mock.getState();
    const clip = project.clips.find(c => c.kind === 'audio' && c.ref === take.sourceIds[0])!;
    await mock.applyOps([
      { op: 'putTrack', track: { ...project.tracks[0], insert: 0 } },
      { op: 'putClips', clips: [{ ...clip, insert: 2 }] },
    ]);
    return clip.id;
  });
  await app.evaluate(async clip => { const A = await import('/src/state/actions.ts' as string); A.openPitchEditor(clip); }, id);
  await app.locator('.pitchwin .pcbtn').click();
  const tuned = async () => (await engine(app)).project.inserts.filter(m => m.fx.some(f => f.type === 'tune')).map(m => m.id);
  await expect.poll(tuned).toEqual([2]);
});
