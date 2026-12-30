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
    if (/prelude-|luna\./.test(request.url())) requests.push(request.url())
  })
  await page.goto(server.resolvedUrls.local[0])
  const luna = page.locator('#luna')
  const effects = page.locator('#tools')
  const play = luna.locator('.listen')
  const seek = luna.locator('input[type=range]')
  await play.waitFor()
  assert.equal(requests.length, 0)
  assert.equal(await page.locator('#catalog a').count(), 34)

  // A failed request must be retryable with a single press.
  await page.route('**/luna.mp3', (route) => route.abort(), { times: 1 })
  await play.click()
  await luna.locator('[role=status]:not(:empty)').waitFor()
  assert.equal(await play.getAttribute('data-playing'), 'false')
  await play.click()
  await page.waitForFunction(
    () => document.querySelector('#luna input[type=range]').valueAsNumber > 0,
  )

  // Both pictures move with the sound.
  const picture = (name) =>
    luna.locator(name).evaluate((canvas) => canvas.toDataURL())
  const [grand, choir] = [await picture('.grand'), await picture('.choir')]
  await luna.getByRole('button', { name: 'Full choir' }).click()
  await page.waitForFunction(
    () => document.querySelector('#luna input[type=range]').valueAsNumber > 41,
  )
  assert.equal(
    await luna.locator('[aria-current=true]').textContent(),
    'Full choir',
  )
  assert.notEqual(await picture('.grand'), grand)
  assert.notEqual(await picture('.choir'), choir)

  await play.click()
  await luna.locator('[data-playing=false]').waitFor()
  await seek.press('Home')
  for (let i = 0; i < 2; i++) await seek.press('PageUp')
  assert.ok(Number(await seek.inputValue()) > 12)
  assert.equal(await play.getAttribute('data-playing'), 'false')

  // A moment starts the music by itself; an effect stops it.
  await luna.getByRole('button', { name: 'Piano solo' }).click()
  await luna.locator('[data-playing=true]').waitFor()

  await page.setViewportSize({ width: 390, height: 844 })
  const footer = page.locator('footer')
  const flags = footer.getByRole('img', { name: /Interface languages/ })
  const links = footer.getByRole('link').first()
  assert.ok(await flags.evaluate((img) => img.complete && img.naturalWidth > 0))
  const row = await flags.boundingBox()
  assert.ok(row.y + row.height <= (await links.boundingBox()).y)
  assert.ok(row.x + row.width <= page.viewportSize().width)

  await effects.locator('.listen').click()
  await luna.locator('[data-playing=false]').waitFor()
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
