// What a mermaid block in a markdown file really does on the page.
//
// The question is not "does the library work" -- it is "does a file
// with a diagram in it show the diagram, and does a file whose diagram
// is broken show its source instead of an empty box".
//
//   SFM_PASSWORD=... node scripts/audit-mermaid.mjs [baseUrl]

import { chromium } from 'playwright'

const BASE = process.argv[2] ?? 'http://127.0.0.1:15173'
const PASSWORD = process.env.SFM_PASSWORD
if (!PASSWORD) {
  console.error('set SFM_PASSWORD to the password of the box you are auditing')
  process.exit(2)
}

const DIR = '/tmp/mermaid-audit'

const cases = [
  {
    name: '一个能画的图',
    file: '好的.md',
    body: '# 好的\n\n```mermaid\nflowchart TB\n  A["甲"] --> B["乙"]\n```\n',
    want: 'drawn',
  },
  {
    name: '一个画不出来的图',
    file: '坏的.md',
    body: '# 坏的\n\n```mermaid\nthis is not a diagram at all\n```\n',
    want: 'source',
  },
]

const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 1280, height: 900 } })
const failures = []
const errors = []
page.on('pageerror', (e) => errors.push(String(e).slice(0, 200)))

await page.goto(BASE, { waitUntil: 'domcontentloaded' })
await page.waitForTimeout(1500)
const password = page.locator('input[type="password"]')
if (await password.count()) {
  await password.first().fill(PASSWORD)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(2500)
}

// Put the two files there.
const written = await page.evaluate(async ({ dir, cases }) => {
  const token = localStorage.getItem('sfm_token')
  const H = { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' }
  await fetch('/api/fs/create_folder', {
    method: 'POST',
    headers: H,
    body: JSON.stringify({ path: '/tmp', name: dir.split('/').pop() }),
  }).catch(() => {})
  const out = []
  for (const c of cases) {
    const r = await fetch('/api/fs/content?path=' + encodeURIComponent(`${dir}/${c.file}`), {
      method: 'PUT',
      headers: H,
      body: JSON.stringify({ text: c.body }),
    })
    out.push({ file: c.file, status: r.status })
  }
  return out
}, { dir: DIR, cases })
written.forEach((w) => {
  if (w.status !== 200) failures.push(`${w.file}: 写不进去 (${w.status})`)
})

for (const c of cases) {
  await page.goto(`${BASE}/`, { waitUntil: 'domcontentloaded' })
  await page.waitForTimeout(1200)

  // Walk to the folder by clicking, so the page does what a person does.
  const walked = await page.evaluate(async (dir) => {
    const token = localStorage.getItem('sfm_token')
    const H = { Authorization: 'Bearer ' + token }
    const parts = dir.split('/').filter(Boolean)
    let path = ''
    for (const part of parts) {
      path += '/' + part
      const els = Array.from(document.querySelectorAll('*')).filter(
        (e) => e.children.length === 0 && e.textContent.trim() === part,
      )
      const leaf = els.find((e) => e.className.includes('truncate')) || els[els.length - 1]
      if (!leaf) return { ok: false, at: path }
      leaf.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))
      await new Promise((r) => setTimeout(r, 1200))
    }
    return { ok: true }
  }, DIR)
  if (!walked.ok) {
    failures.push(`${c.name}: 进不去 ${DIR}`)
    continue
  }

  // Open the file.
  await page.evaluate((file) => {
    const els = Array.from(document.querySelectorAll('*')).filter(
      (e) => e.children.length === 0 && e.textContent.trim() === file,
    )
    const leaf = els.find((e) => e.className.includes('truncate')) || els[els.length - 1]
    leaf.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))
  }, c.file)
  await page.waitForTimeout(3000)

  const seen = await page.evaluate(() => {
    const modal = document.querySelector('.fixed.inset-0')
    if (!modal) return { open: false }
    const svgs = modal.querySelectorAll('.mermaid-diagram svg')
    const warns = Array.from(modal.querySelectorAll('*')).some((n) =>
      n.children.length === 0 && n.textContent.includes('画不出来'),
    )
    const scripts = Array.from(modal.querySelectorAll('.mermaid-diagram script, .mermaid-diagram [onload], .mermaid-diagram [onerror]'))
    return {
      open: true,
      svgCount: svgs.length,
      svgText: svgs[0] ? svgs[0].textContent.replace(/\s+/g, ' ').trim().slice(0, 60) : '',
      warned: warns,
      scriptish: scripts.length,
      hasSourceButton: Array.from(modal.querySelectorAll('button')).some((b) =>
        b.textContent.trim() === '看源码',
      ),
    }
  })

  if (!seen.open) {
    failures.push(`${c.name}: 预览没打开`)
    continue
  }
  if (c.want === 'drawn') {
    if (seen.svgCount !== 1) failures.push(`${c.name}: 没有画出图（svg ${seen.svgCount} 个）`)
    else if (!seen.svgText.includes('甲')) failures.push(`${c.name}: 图里没有「甲」`)
    if (seen.scriptish) failures.push(`${c.name}: 图里混进了脚本`)
    if (!seen.hasSourceButton) failures.push(`${c.name}: 没有「看源码」`)
    console.log(`${c.name}: 画出来了（${seen.svgText}）`)
  } else {
    if (!seen.warned) failures.push(`${c.name}: 画不出来的时候没有说明`)
    if (seen.svgCount) failures.push(`${c.name}: 画不出来却画出了东西`)
    console.log(`${c.name}: 退回源码了`)
  }
}

// Take the two files away again.
await page.evaluate(async (dir) => {
  const token = localStorage.getItem('sfm_token')
  const H = { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' }
  await fetch('/api/fs/delete', {
    method: 'POST',
    headers: H,
    body: JSON.stringify({ path: dir, permanent: true }),
  }).catch(() => {})
}, DIR)

await browser.close()

if (errors.length) {
  console.log('\n页面上有报错：')
  errors.forEach((e) => console.log('  ' + e))
  failures.push('页面上有 JS 报错')
}
if (failures.length) {
  console.log('\n没过：')
  failures.forEach((f) => console.log('  ' + f))
  process.exit(1)
}
console.log('\n好了')
