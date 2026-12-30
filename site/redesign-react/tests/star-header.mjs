// Run after npm run build, with the UI Playwright dependencies installed.
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { preview } from 'vite'

const { chromium } = createRequire(new URL('../../../ui/package.json', import.meta.url))('@playwright/test')
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH })
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } })
try {
  const page = await browser.newPage()
  const url = server.resolvedUrls.local[0]
  await page.route(/^https:\/\//, route => route.abort())
  const feed = '**/synkopa/stats/repo.csv'
  await page.route(feed, route => route.fulfill({ body: 'date,stars,forks\n2026-01-01,10,1\n2026-01-02,12345,2\n' }))
  await page.goto(url)
  const star = page.getByRole('link', {name: /Star Synkopa on GitHub/})
  const badge = star.locator('.star-count')
  await badge.waitFor()
  assert.equal(await badge.innerText(), '12K')
  assert.match(await star.getAttribute('aria-label'), /12,345 stars as of 2026-01-02/)
  assert.equal(await star.getAttribute('href'), 'https://github.com/miskibin/synkopa')
  await page.keyboard.press('Tab')
  assert.ok(await star.evaluate(el => el.matches(':focus-visible')))
  const sponsor = page.getByRole('link', {name: 'Sponsor Synkopa'})
  assert.equal(await sponsor.getAttribute('href'), 'https://github.com/sponsors/miskibin')
  assert.equal(await sponsor.count(), 1)
  await page.keyboard.press('Tab')
  assert.ok(await sponsor.evaluate(el => el.matches(':focus-visible')))
  for (const [width, height] of [[320,568],[375,812],[520,780],[521,780],[768,1024],[860,500],[861,500],[1024,768],[1240,768],[1241,768],[1440,900],[1920,1080]]) {
    await page.setViewportSize({width,height})
    assert.ok(await sponsor.isVisible(), 'Sponsor at ' + width)
    const sponsorBox = await sponsor.boundingBox()
    assert.ok(sponsorBox?.width >= 70 && sponsorBox.height >= 20, 'Sponsor bounds at ' + width)
    assert.ok(await sponsor.evaluate(el => getComputedStyle(el).pointerEvents === 'auto'))
    await sponsor.click({trial: true})
    const icon = await star.locator('svg').boundingBox()
    assert.ok(icon?.width >= 12 && icon.height >= 12, 'visible GitHub mark at ' + width)
    const boxes = await page.locator('header h1, header > span, header a, header button').evaluateAll(els =>
      els.map(el => el.getBoundingClientRect().toJSON()).filter(rect => rect.width && rect.height))
    for (const [i, a] of boxes.entries()) {
      assert.ok(a.left >= 0 && a.right <= width + 1, 'header bounds at ' + width)
      for (const b of boxes.slice(i+1)) {
        assert.ok(a.right <= b.left + 1 || b.right <= a.left + 1 || a.bottom <= b.top + 1 || b.bottom <= a.top + 1,
          'header overlap at ' + width)
      }
    }
  }
  await page.unroute(feed)
  // Blocked or malformed data must not display a fabricated count or hide the link.
  for (const malformed of [false,true]) {
    await page.route(feed, route => malformed ? route.fulfill({body:'bad,data'}) : route.abort())
    await page.reload({waitUntil:'networkidle'})
    assert.ok(await star.isVisible())
    assert.ok(await badge.isHidden(), 'fallback: ' + await star.innerText())
    assert.equal(await star.getAttribute('aria-label'), 'Star Synkopa on GitHub')
  }
  console.log('Star and Sponsor links, icon, keyboard focus, 12 layouts and both feed failure paths passed.')
} finally {
  await browser.close()
  await new Promise(resolve => server.httpServer.close(resolve))
}
