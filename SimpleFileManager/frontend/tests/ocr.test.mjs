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
      name: '照片要不要认，是一个开关',
      async fn(page) {
        await openSettings(page)
        const card = page.locator('section', { hasText: '扫描件识别' }).first()
        const hint = card.locator('text=照片也认').first()
        ok(await hint.count(), '卡片里没有「照片也认」这个开关')

        const toggles = card.locator('button[role="switch"]')
        const count = await toggles.count()
        ok(count >= 2, `卡片里只有 ${count} 个开关，照片那个不在`)
      },
    },
    {
      name: '认过的文件能看看它读成了什么',
      async fn(page) {
        await page.goto(`${BASE}/index`, { waitUntil: 'networkidle' })
        await page.waitForTimeout(1500)
        // The block only lists what has been read when there is
        // something to list; this checks the shape of the status the
        // block is built from.
        const res = await fetch(`${API}/api/ocr/status`, {
          headers: { Authorization: `Bearer ${await page.evaluate(() => localStorage.getItem('sfm_token'))}` },
        })
        ok(res.ok, `状态接口不通：${res.status}`)
        const body = await res.json()
        ok(Array.isArray(body.recognised), 'recognised 不是个清单')
        ok(typeof body.documents_known === 'number', '没有「认过几个文件」')

        // The page shows what the recognition read. The file it is
        // asked about has to exist, so one is put there first.
        const token = await page.evaluate(() => localStorage.getItem('sfm_token'))
        const name = '看看认到了什么.pdf'
        const form = new FormData()
        form.append('files', new Blob([new Uint8Array([37, 80, 68, 70, 45, 49, 46, 52])]),
                    name)
        const up = await fetch(`${API}/api/fs/upload?path=&overwrite=always`, {
          method: 'POST',
          headers: { Authorization: `Bearer ${token}` },
          body: form,
        })
        ok(up.ok, `上传测试文件失败：${up.status}`)

        // Whether the engine can read this file is not the point: the
        // point is that the interface can be asked about a file and
        // gives an answer either way.
        await fetch(`${API}/api/ocr/recognise`, {
          method: 'POST',
          headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
          body: JSON.stringify({ path: name }),
        })

        const docRes = await fetch(`${API}/api/ocr/document?path=${encodeURIComponent(name)}`, {
          headers: { Authorization: `Bearer ${token}` },
        })
        ok(docRes.ok, `取识别结果不通：${docRes.status}`)
        const docBody = await docRes.json()
        ok(typeof docBody.text === 'string', '没有认出来的字')
        ok(typeof docBody.status === 'string', '没有说是什么状态')

        // The file has served its purpose.
        await fetch(`${API}/api/fs/batch`, {
          method: 'POST',
          headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
          body: JSON.stringify({ paths: [name], action: 'delete' }),
        })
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
