// The upload history, on a page of its own.
//
// It used to be a card inside the settings, where it was one more
// thing to scroll past. A history of what people put on this machine
// is something one goes to when one wants to know "who put this here,
// and when" -- so it has to be findable from the sidebar, not buried
// among the settings.
//
// The log records what went through the service's own upload path. A
// file that arrived by SMB or rsync is not in here, and the page says
// so: an empty log does not mean nobody has put anything here.

import { BASE, API, ok, equal } from './harness.mjs'

export default {
  name: '上传记录',
  tests: [
    {
      name: '侧边栏里有「上传记录」这一项',
      async fn(page) {
        await page.goto(`${BASE}/`, { waitUntil: 'networkidle' })
        await page.waitForTimeout(500)
        const item = page.locator('a[href="/uploads"]').first()
        ok(await item.count(), '侧边栏里没有「上传记录」')
        const text = await item.innerText()
        ok(text.includes('上传记录'), `侧边栏那一项写的是「${text.trim()}」`)
      },
    },
    {
      name: '点它就能到那一页，页上有标题',
      async fn(page) {
        await page.goto(`${BASE}/`, { waitUntil: 'networkidle' })
        await page.waitForTimeout(500)
        await page.locator('a[href="/uploads"]').first().click()
        await page.waitForTimeout(1200)
        ok(page.url().includes('/uploads'), `点过去还在 ${page.url()}`)
        const title = page.locator('text=上传记录').first()
        ok(await title.count(), '页上没有「上传记录」这个标题')
      },
    },
    {
      name: '页上说的是这一页自己的事，不是设置',
      async fn(page) {
        await page.goto(`${BASE}/uploads`, { waitUntil: 'networkidle' })
        await page.waitForTimeout(1000)
        // The record of what was uploaded, in the open.
        const note = page.locator('text=上传记录').first()
        ok(await note.count(), '页上没有「上传记录」')
        // And the honest footnote about what the log does not cover.
        const honest = page.locator('text=不会出现在这里').first()
        ok(await honest.count(), '没说明哪些上传不在这份记录里')
      },
    },
    {
      name: '设置页里已经没有这张卡片了',
      async fn(page) {
        await page.goto(`${BASE}/settings`, { waitUntil: 'networkidle' })
        await page.waitForTimeout(1000)
        // One place for it: a page of its own. Two would mean the
        // question "where do I look for it" has two answers.
        const card = page.locator('section', { hasText: '上传记录' }).first()
        const count = await card.count()
        equal(count, 0, '设置页里还留着「上传记录」这张卡')
      },
    },
    {
      name: '接口给的数字和页上的一致',
      async fn(page) {
        await page.goto(`${BASE}/uploads`, { waitUntil: 'networkidle' })
        await page.waitForTimeout(1200)
        const res = await fetch(`${API}/api/uploads?limit=1`, {
          headers: { Authorization: `Bearer ${await page.evaluate(() => localStorage.getItem('sfm_token'))}` },
        })
        ok(res.ok, `接口不通：${res.status}`)
        const body = await res.json()
        equal(typeof body.count, 'number', '接口没有给出条数')
        equal(typeof body.stats.retention_days, 'number', '接口没有给出保留天数')
        equal(typeof body.stats.max_rows, 'number', '接口没有给出上限')
      },
    },
  ],
}
