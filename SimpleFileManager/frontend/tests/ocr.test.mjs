// The OCR: the switch in the settings, and the block on the index page.
//
// The recognition is a deliberate job -- it takes the machine's cores
// for a moment -- so it is off by default and the settings page is
// where somebody turns it on.

import { BASE, API, ok, equal } from './harness.mjs'

async function openSettings(page) {
  await page.goto(`${BASE}/settings`, { waitUntil: 'networkidle' })
  await page.waitForTimeout(800)
}

export default {
  name: '扫描件识别',
  tests: [
    {
      name: '设置页里有一张「扫描件识别」的卡片',
      async fn(page) {
        await openSettings(page)
        const card = page.locator('text=扫描件识别').first()
        ok(await card.count(), '设置页里没有「扫描件识别」这张卡')
      },
    },
    {
      name: '开关打开以后，时间窗口才出来',
      async fn(page) {
        await openSettings(page)
        // The card is a section; the switch is a button with a role,
        // not a checkbox.
        const card = page.locator('section', { hasText: '扫描件识别' }).first()
        const toggle = card.locator('button[role="switch"]').first()
        ok(await toggle.count(), '卡片里没有开关')

        // The window field only shows while the recognition is on.
        const windowField = card.locator('input[placeholder*="09:00"]').first()
        const wasVisible = await windowField.count() > 0 && await windowField.isVisible()

        const checked = (await toggle.getAttribute('aria-checked')) === 'true'
        await toggle.click()
        await page.waitForTimeout(1500)
        const nowVisible = await windowField.count() > 0 && await windowField.isVisible()
        ok(wasVisible !== nowVisible,
          `窗口输入框没有跟着开关变化（之前 ${wasVisible}，之后 ${nowVisible}）`)

        // Put it back the way it was.
        await toggle.click()
        await page.waitForTimeout(1500)
      },
    },
    {
      name: '索引页上有识别这一块',
      async fn(page) {
        await page.goto(`${BASE}/index`, { waitUntil: 'networkidle' })
        await page.waitForTimeout(1500)
        const block = page.locator('text=扫描件识别').first()
        ok(await block.count(), '索引页上没有识别这一块')
      },
    },
    {
      name: '后端说引擎没装时，界面上说清楚为什么',
      async fn(page) {
        // The status is what the page shows; the reason has to be in
        // it, otherwise the person is left with a switch that does
        // nothing and no explanation.
        const res = await fetch(`${API}/api/ocr/status`, {
          headers: { Authorization: `Bearer ${await page.evaluate(() => localStorage.getItem('sfm_token'))}` },
        })
        ok(res.ok, `状态接口不通：${res.status}`)
        const body = await res.json()
        equal(typeof body.engine_ready, 'boolean', 'engine_ready 不是布尔值')
        if (!body.engine_ready) {
          ok(typeof body.engine_error === 'string' && body.engine_error.length > 0,
            '引擎不能用，却没有说为什么')
        }
      },
    },
  ],
}
