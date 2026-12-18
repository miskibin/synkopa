// Last tweaked (issue #360): a tweak of any automatable control — here a Channel Rack header
// knob, the way a musician's hand does it — is remembered by the top bar's item, which names
// the control; one click on it (or Ctrl+Shift+E) makes the automation clip, and one undo
// removes it while the item stays. Canvas-free: the clip is asserted through the engine state.
import { centre, drag, engine, expect, MOD, pollEngine, test } from './fixtures';

test('last tweaked: tweak a knob, the top bar names it, one click or shortcut makes the clip', async ({ app }) => {
  // nothing tweaked yet: no item at all, never a dead control
  await expect(app.locator('.toolbar .lastTwd')).toHaveCount(0);

  await app.keyboard.press('F6');
  await app.locator('.rackwin').getByText('Kick', { exact: true }).first().click();
  const head = app.locator('.chanwin').last().locator('.winhd').first();
  const knobs = head.locator('.winstrip .knob.hd');
  await expect(knobs).toHaveCount(3);
  const ch = (await engine(app)).project.channels!.find(c => c.name === 'Kick')!.id;
  const volOf = () => engine(app).then(s => s.project.channels!.find(c => c.id === ch)!.vol);

  // the volume knob, turned by hand (either direction: the tracker records the touch, not the sign)
  const vol0 = await volOf();
  const dial = knobs.nth(1).locator('.dial');
  const from = await centre(dial);
  await drag(app, from, { x: from.x, y: from.y + 65 });
  await pollEngine(app, volOf).not.toBe(vol0);

  // the top bar's item names the control (criterion 3: never a surprise)
  const chip = app.locator('.toolbar .lastTwd');
  await expect(chip).toBeVisible();
  await expect(chip).toContainText('Kick');

  // one click: the menu's Create automation clip makes the clip the control's own menu would
  const vol = await volOf();
  await chip.click();
  await app.locator('.menu').getByText('Create automation clip').click();
  await pollEngine(app, s => s.project.clips.filter(c => c.kind === 'auto').length).toBe(1);
  const { project } = await engine(app);
  const clip = project.clips.find(c => c.kind === 'auto')!;
  const auto = project.automations!.find(a => a.id === clip.ref)!;
  expect(auto.target).toEqual({ kind: 'chanVol', id: ch });
  expect(auto.points[0].v, 'the envelope starts from the fader where it stands').toBeCloseTo(vol, 5);

  // the status line is one slot: the tweak shows in it until the next message (here: the clip made)
  await expect(chip).toHaveCount(0);
  await expect(app.locator('.toolbar .readout')).toBeVisible();

  // one undo removes it; the record stays (session state, only the clip is project state)
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.clips.filter(c => c.kind === 'auto').length).toBe(0);

  // the shortcut, without the menu: the pan knob (the header strip is pan then volume), Ctrl+Shift+E
  const panOf = () => engine(app).then(s => s.project.channels!.find(c => c.id === ch)!.pan);
  const pan0 = await panOf();
  const dial2 = knobs.nth(0).locator('.dial');
  const from2 = await centre(dial2);
  await drag(app, from2, { x: from2.x, y: from2.y + 40 });
  await pollEngine(app, panOf).not.toBe(pan0);
  await expect(chip, 'a new tweak takes the slot back from the message').toBeVisible();
  await app.keyboard.press(`${MOD}+Shift+E`);
  await pollEngine(app, s => s.project.clips.filter(c => c.kind === 'auto').length).toBe(1);
  const auto2 = (await engine(app)).project.automations!.at(-1)!;
  expect(auto2.target).toEqual({ kind: 'chanPan', id: ch });
});
