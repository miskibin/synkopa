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
  assert.equal(await page.locator('header a[href*="/sponsors/"]').count(), 0)
  const modes = page.locator('#mode button')
  await page.keyboard.press('Tab')
  assert.ok(await modes.first().evaluate(el => el.matches(':focus-visible')))
  const widths = [320, 359, 360, 375, 390, 430, 520, 540, 639, 640, 768, 860, 861, 1024, 1240, 1241, 1440, 1920]
  for (const width of widths) {
    await page.setViewportSize({width, height: 800})
    const controls = page.locator('header a, #mode button')
    const targets = await controls.evaluateAll(els => els.map(el => {
      const {x, y, width, height} = el.getBoundingClientRect()
      return {width, height, center: Math.round(y + height / 2),
        reachable: el.contains(document.elementFromPoint(x + width / 2, y + height / 2))}
    }))
    assert.equal(targets.length, 5)
    assert.ok(targets.every(t => t.reachable), 'clickable header at ' + width)
    if (width <= 860) {
      assert.ok(targets.every(t => t.width >= 44 && t.height >= 44), 'touch targets at ' + width)
      assert.equal(new Set(targets.map(t => t.center)).size, width < 640 ? 2 : 1, 'rows at ' + width)
      assert.equal(targets[0].center, targets.at(-1).center, 'Star and Download at ' + width)
    }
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
  await page.setViewportSize({width: 320, height: 568})
  const features = page.locator('#mobile button:visible')
  const basics = await features.allTextContents()
  await modes.last().click()
  assert.notDeepEqual(await features.allTextContents(), basics)
  await modes.first().click()
  assert.deepEqual(await features.allTextContents(), basics)
  await page.unroute(feed)
  // Blocked or malformed data must not display a fabricated count or hide the link.
  for (const malformed of [false,true]) {
    await page.route(feed, route => malformed ? route.fulfill({body:'bad,data'}) : route.abort())
    await page.reload({waitUntil:'networkidle'})
    assert.ok(await star.isVisible())
    assert.ok(await badge.isHidden(), 'fallback: ' + await star.innerText())
    assert.equal(await star.getAttribute('aria-label'), 'Star Synkopa on GitHub')
  }
  console.log('Star, navigation, touch targets, mode switching, keyboard and both feed failure paths passed.')
} finally {
  await browser.close()
  await new Promise(resolve => server.httpServer.close(resolve))
}
