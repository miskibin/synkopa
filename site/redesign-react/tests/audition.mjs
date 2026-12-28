// Run with the UI's Playwright installation against the production build.
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { preview } from 'vite'

const { chromium } = createRequire(
  new URL('../../../ui/package.json', import.meta.url),
)('@playwright/test')
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM_PATH,
})
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } })
try {
  const page = await browser.newPage({ reducedMotion: 'reduce' })
  await page.route('https://**', (route) => route.abort())
  const requests = []
  page.on('request', (request) => {
    if (request.url().includes('prelude-')) requests.push(request.url())
  })
  await page.goto(server.resolvedUrls.local[0])
  const instruments = page.locator('#numbers')
  const effects = page.locator('#tools')
  const play = instruments.locator('.listen')
  const seek = instruments.locator('input[type=range]')
  const ensemble = instruments.getByRole('switch', { name: 'Ensemble' })
  const midi = instruments.locator('a[download]')
  await play.waitFor()
  assert.equal(requests.length, 0)
  assert.equal(await page.locator('#catalog a').count(), 32)

  // A failed request must be retryable with a single press.
  await page.route('**/prelude-ensemble-harp.mp3', (route) => route.abort(), {
    times: 1,
  })
  await play.click()
  await instruments.locator('[role=status]:not(:empty)').waitFor()
  assert.equal(await play.getAttribute('data-playing'), 'false')
  await play.click()
  await page.waitForFunction(
    () =>
      document.querySelector('#numbers input[type=range]').valueAsNumber > 0,
  )

  assert.ok(await ensemble.isChecked())
  assert.equal(
    await midi.getAttribute('href'),
    'studio/prelude-ensemble-harp.mid',
  )
  await seek.press('Home')
  for (let i = 0; i < 4; i++) await seek.press('PageUp')
  assert.ok(Number(await seek.inputValue()) > 12)

  // A take starting over at zero cannot reach the expected phrase in 3 s.
  async function switchTake(file, change) {
    const at = Number(await seek.inputValue())
    await Promise.all([
      page.waitForRequest('**/' + file, { timeout: 3000 }),
      change(),
    ])
    await page.waitForFunction(
      (pos) => {
        const playhead = document.querySelector(
          '#numbers input[type=range]',
        ).valueAsNumber
        return playhead > pos + 0.4 && playhead < pos + 3
      },
      at,
      { timeout: 3000 },
    )
  }
  await switchTake('prelude-harp.mp3', () => ensemble.press('Space'))
  assert.equal(await midi.getAttribute('href'), 'studio/prelude.mid')
  await switchTake('prelude-grand-piano.mp3', () =>
    instruments
      .getByRole('button', { name: 'Grand Piano', exact: true })
      .click(),
  )
  await switchTake('prelude-ensemble-grand-piano.mp3', () => ensemble.click())
  await play.click()
  await page.locator('#numbers [data-playing=false]').waitFor()
  const paused = await seek.inputValue()
  await instruments.getByText('Celesta', { exact: true }).click()
  assert.equal(await seek.inputValue(), paused)
  assert.equal(
    await midi.getAttribute('href'),
    'studio/prelude-ensemble-celesta.mid',
  )
  await ensemble.click()
  assert.equal(await seek.inputValue(), paused)
  assert.equal(await play.getAttribute('data-playing'), 'false')

  await page.setViewportSize({ width: 390, height: 844 })
  const languages = page.locator('#languages')
  const previewText = languages.locator('[aria-live]')
  await languages.getByRole('button', { name: 'Polski' }).press('Enter')
  assert.equal(await previewText.getAttribute('lang'), 'pl')
  assert.equal(
    await previewText.locator('p').textContent(),
    'Plik → Ustawienia → Ogólne → Język',
  )
  await languages.getByRole('button', { name: 'Français' }).click()
  assert.equal(await previewText.getAttribute('lang'), 'fr')
  assert.equal(await languages.locator('[aria-pressed=true]').count(), 1)
  assert.equal(await languages.locator('[aria-pressed=true]').textContent(), 'Français')

  await effects.locator('.listen').click()
  await page.waitForFunction(
    () => document.querySelector('#tools input').valueAsNumber > 0,
  )
  await effects.getByText('Original', { exact: true }).first().click()
  await effects.locator('input').press('End')
  await page.waitForFunction(
    () => document.querySelector('#tools input').valueAsNumber === 0,
  )
  assert.equal(
    await effects.locator('.listen').getAttribute('data-playing'),
    'false',
  )
} finally {
  await browser.close()
  await server.close()
}
