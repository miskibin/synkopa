import type { Page } from '@playwright/test';
import { expect, MOD, test } from './fixtures';

test.beforeEach(async ({ context }) => {
  // An old provider preference must not redirect the new action.
  await context.addInitScript(() => localStorage.setItem('wave.ask.service', 'deepwiki'));
  await context.route('https://chatgpt.com/**', route => route.fulfill({ body: 'ChatGPT destination' }));
});

async function destination(app: Page, act: () => Promise<void>): Promise<URL> {
  // a loaded runner can drop a single click (the same miss the transport journeys retry):
  // re-arm the popup wait and act again until the tab actually opens
  for (let attempt = 0; ; attempt++) {
    const opened = app.context().waitForEvent('page', { timeout: 20_000 }).catch(() => null);
    await act();
    const tab = await opened;
    if (!tab) {
      expect(attempt, 'no ChatGPT tab opened after three tries').toBeLessThan(3);
      continue;
    }
    try {
      await tab.waitForURL('https://chatgpt.com/**');
      await expect(app.getByRole('dialog')).toHaveCount(0);
      return new URL(tab.url());
    } finally {
      await tab.close();
    }
  }
}

test('the toolbar, Help menu and F1 each open ChatGPT with a Synkopa starter prompt', async ({ app }) => {
  // a laptop size where the toolbar's Ask button still shows: with the undo/redo/history
  // buttons the 1366×768 fit reaches f6, which hides it (lib/toolbarFit.ts)
  await app.setViewportSize({ width: 1440, height: 900 });
  const ask = app.getByRole('button', { name: 'Ask ChatGPT', exact: true });
  // a loaded runner can half-boot (the empty start project, no ask button at all — seen once
  // on CI while main's own run failed the same journey): one reload re-inits the app
  await expect(ask).toBeVisible({ timeout: 30_000 }).catch(async () => {
    await app.reload();
    await expect(ask).toBeVisible({ timeout: 30_000 });
  });
  const fromToolbar = await destination(app, () => ask.click());
  // On the narrowest toolbar, the same action stays reachable by menu and keyboard.
  await app.setViewportSize({ width: 760, height: 600 });
  await expect(app.getByRole('button', { name: 'Ask ChatGPT', exact: true })).toBeHidden();
  await app.getByRole('menuitem', { name: 'Help', exact: true }).click();
  const fromHelp = await destination(app, () => app.getByRole('menuitem', { name: /^Ask ChatGPT/ }).click());
  const fromF1 = await destination(app, () => app.keyboard.press('F1'));

  for (const url of [fromToolbar, fromHelp, fromF1]) {
    const prompt = url.searchParams.get('q');
    expect(prompt).toContain('I use Synkopa ');
    expect(prompt).toContain('https://miskibin.github.io/synkopa/docs/');
    expect(prompt).toContain('Read the official user guide and relevant linked pages before answering.');
    expect(prompt).toContain('Start by asking what I’m trying to do.');
  }
});

test('the Help menu opens the published user guide', async ({ app, context }) => {
  await context.route('https://miskibin.github.io/synkopa/docs/**', route => route.fulfill({ body: 'Synkopa user guide' }));
  await app.getByRole('menuitem', { name: 'Help', exact: true }).click();
  const tabOpened = context.waitForEvent('page');
  await app.getByRole('menuitem', { name: 'User guide', exact: true }).click();
  const tab = await tabOpened;
  try {
    await tab.waitForURL('https://miskibin.github.io/synkopa/docs/');
    expect(tab.url()).toBe('https://miskibin.github.io/synkopa/docs/');
  } finally {
    await tab.close();
  }
});

test('a question in the command palette goes straight to ChatGPT', async ({ app }) => {
  const question = 'Jak dodać efekt & przestawić go w mikserze?';
  await app.keyboard.press(`${MOD}+k`);
  const input = app.getByRole('searchbox', { name: 'Find a command' });
  await input.fill(question);
  await expect(app.getByRole('option', { name: /^Ask ChatGPT:/ })).toContainText(question);
  const url = await destination(app, () => input.press('Enter'));

  const prompt = url.searchParams.get('q');
  expect(prompt).toContain('Open in Synkopa right now: Playlist.');
  expect(prompt?.endsWith(`Question: ${question}`)).toBe(true);
});

test('a question beyond the link limit is copied and opens a blank ChatGPT chat', async ({ app, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  const question = 'ą'.repeat(400);
  await app.keyboard.press(`${MOD}+k`);
  await app.getByRole('searchbox', { name: 'Find a command' }).fill(question);
  const url = await destination(app, () => app.getByRole('option', { name: /^Ask ChatGPT:/ }).click());

  expect(url.href).toBe('https://chatgpt.com/');
  expect(await app.evaluate(() => navigator.clipboard.readText())).toContain(`Question: ${question}`);
  await expect(app.getByText('Prompt copied. Paste it into ChatGPT.')).toBeVisible();
});
