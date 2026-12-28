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
  const seek = instruments.locator('input')
  await play.waitFor()
  assert.equal(requests.length, 0)
  assert.equal(await page.locator('#catalog a').count(), 32)

  // A failed request must be retryable with a single press.
  await page.route('**/prelude-grand-piano.mp3', (route) => route.abort(), {
    times: 1,
  })
  await play.click()
  await instruments.locator('[role=status]:not(:empty)').waitFor()
  assert.equal(await play.getAttribute('data-playing'), 'false')
  await play.click()
  await page.waitForFunction(
    () => document.querySelector('#numbers input').valueAsNumber > 0,
  )

  await seek.press('Home')
  await seek.press('PageUp')
  const at = Number(await seek.inputValue())
  assert.ok(at > 0)
  await instruments.getByText('Concert Harp', { exact: true }).click()
  await page.waitForFunction(
    (pos) => document.querySelector('#numbers input').valueAsNumber > pos,
    at,
  )
  assert.ok(requests.some((url) => url.endsWith('prelude-harp.mp3')))
  await play.click()
  await page.locator('#numbers [data-playing=false]').waitFor()
  const paused = await seek.inputValue()
  await instruments.getByText('Celesta', { exact: true }).click()
  assert.equal(await seek.inputValue(), paused)

  await page.setViewportSize({ width: 390, height: 844 })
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
