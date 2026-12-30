import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { preview } from 'vite'

const { chromium } = createRequire(new URL('../../../ui/package.json', import.meta.url))('@playwright/test')
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH })
const server = await preview({ preview: { host: '127.0.0.1', port: 0 } })
const releases = 'https://github.com/miskibin/synkopa/releases/latest'
const coffee = 'https://buymeacoffee.com/miskibin'
try {
  for (const [platform, suffix, width] of [
    ['Win32', '_x64-setup.exe', 1280],
    ['MacIntel', '_aarch64.dmg', 1024],
    ['Win32', null, 1024], // release API unavailable
    ['Linux', null, 320],
  ]) {
    const context = await browser.newContext({ viewport: { width, height: 640 }, reducedMotion: 'reduce' })
    const page = await context.newPage()
    page.setDefaultTimeout(5000)
    await page.addInitScript(p => {
      Object.defineProperty(navigator, 'userAgentData', { value: { platform: p } })
    }, platform)
    // Includes blocked analytics. No installer or checkout request leaves the test.
    await context.route('https://**', route => route.abort())
    await context.route(coffee, route => route.fulfill({ contentType: 'text/html', body: 'Support' }))
    const name = 'Synkopa' + suffix
    const asset = releases + '/download/' + name
    if (suffix) {
      await page.route('https://api.github.com/**', route => route.fulfill({ json: {
        assets: [{ name, state: 'uploaded', browser_download_url: asset }],
      } }))
      await page.route(asset, route => route.fulfill({
        headers: { 'Content-Disposition': 'attachment; filename=' + name }, body: 'test',
      }))
    }
    await page.goto(server.resolvedUrls.local[0])
    const dialog = page.locator('#download-options')
    const support = dialog.locator('[data-goatcounter-click="download-support"]')
    if (suffix) await page.locator('header .download[href$="' + suffix + '"]').waitFor()
    for (const position of ['header', 'footer']) {
      const button = page.locator(position + ' .download')
      assert.equal(await button.getAttribute('data-goatcounter-click'), 'download')
      assert.equal(await button.getAttribute('href'), suffix ? asset : releases)
      const download = suffix && page.waitForEvent('download')
      await button.press('Enter')
      if (download) assert.equal((await download).suggestedFilename(), name)
      assert.ok(await dialog.isVisible())
      assert.equal(await dialog.evaluate(el => el.classList.contains('direct')), Boolean(suffix))
      assert.equal(await dialog.locator('.packages').getAttribute('href'), releases)
      assert.equal(await support.getAttribute('target'), '_blank')
      assert.ok(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth))
      const popup = context.waitForEvent('page', { timeout: 5000 })
      await support.click()
      const tab = await popup
      await tab.waitForURL(coffee, { timeout: 5000 })
      assert.equal(await tab.evaluate(() => window.opener), null)
      await tab.close()
      assert.ok(await dialog.isVisible())
      await page.keyboard.press('Escape')
      await dialog.waitFor({ state: 'hidden' })
      assert.ok(await button.evaluate(el => el === document.activeElement))
    }
    await page.locator('footer a[href="#instruments"]').click()
    for (const target of ['#piano', '#numbers']) {
      await page.locator('#instruments a[href="' + target + '"]').click()
      assert.equal(new URL(page.url()).hash, target)
    }
    await context.close()
  }
  console.log('Installer downloads, support links, release fallback, keyboard, mobile and instrument links passed.')
} finally {
  await browser.close()
  await server.close()
}
