// 流程顺序表：**一张表**。任务 = 一串节点，行 = 节点。
// 以前 flow 的「步骤」和 pipeline 的「节点」是两种东西，现在统一成一种。
import { state, set, emit } from './state.js'

const root = document.getElementById('flow-table')
const foot = document.getElementById('flow-table-foot')
const hint = document.getElementById('flow-table-hint')

export function h(tag, attrs = {}, children = []) {
  const e = document.createElement(tag)
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') e.className = v
    else if (k === 'text') e.textContent = v
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v)
    else if (v !== null && v !== undefined) e.setAttribute(k, v)
  }
  for (const c of [].concat(children)) {
    if (c === null || c === undefined) continue
    e.appendChild(typeof c === 'string' ? document.createTextNode(c) : c)
  }
  return e
}

// ---------------------------------------------------------------- 摘要

export const ACTION_LABEL = {
  click: '点击', key: '按键', wait: '等待', scroll: '滚动',
  swipe: '滑动', screenshot: '截图', stop: '结束', sequence: '组合动作',
}

/** 动作的一句话摘要。 */
export function actionSummary(act) {
  if (!act) return '—'
  const t = act.type
  if (t === 'click') {
    if (act.point) return `点击 ${act.point.join(',')}`
    if (act.x !== undefined) return `点击 ${act.x},${act.y}`
    return '点击命中框中心'
  }
  if (t === 'key') return `按键 ${act.key || '?'}${act.presses > 1 ? ` ×${act.presses}` : ''}`
  if (t === 'wait') return `等待 ${act.ms ?? 0}ms`
  if (t === 'scroll') return `滚动 ${act.dy ?? 0}`
  if (t === 'swipe') return `滑动 ${(act.points || []).join('→')}`
  if (t === 'screenshot') return '截图'
  if (t === 'stop') return '结束任务'
  if (t === 'sequence') return `${(act.steps || []).length} 步组合`
  return t || '—'
}

/** 条件的一句话摘要（表格、状态条、检查器共用）。 */
export function condSummary(cond) {
  if (!cond) return ''
  const names = (cond.items || []).map((it) => {
    if (it.type === 'template') return '模板出现'
    if (it.type === 'gone') return '模板消失'
    if (it.type === 'ocr') return `文字「${it.expected || ''}」`
    if (it.type === 'color') return '色块'
    if (it.type === 'stable') return '画面稳定'
    if (it.type === 'changed') return '画面变化'
    if (it.type === 'click') return '先点一下'
    if (it.type === 'click_gone') return '点掉→等消失'
    if (it.type === 'always') return '恒真'
    return it.type
  })
  if (!names.length) return ''
  return names.join(cond.mode === 'any' ? ' 或 ' : ' 且 ')
}

/** 从 entry 顺着 next 走出的节点顺序（没被走到的节点排在后面）。 */
export function nodeOrder(task) {
  const nodes = task.nodes || {}
  const order = []
  const seen = new Set()
  const walk = (name) => {
    if (!name || seen.has(name) || !nodes[name]) return
    seen.add(name)
    order.push(name)
    for (const n of nodes[name].next || []) walk(n)
  }
  for (const e of task.entry || []) walk(e)
  for (const n of Object.keys(nodes)) walk(n)
  return order
}

// ---------------------------------------------------------------- 表格

function opButton(label, title, cls, onClick) {
  const b = h('button', { class: 'icon ' + (cls || ''), text: label, title })
  b.addEventListener('click', (e) => {
    e.stopPropagation()
    onClick()
  })
  return b
}

export function renderFlowTable() {
  const task = state.task
  foot.innerHTML = ''
  if (!task) {
    hint.textContent = ''
    root.innerHTML = ''
    root.appendChild(h('div', { class: 'empty', text: '未加载任务' }))
    return
  }

  const nodes = task.nodes || {}
  const order = nodeOrder(task)
  hint.textContent = `${order.length} 个节点`
  if (!order.length) {
    root.innerHTML = ''
    root.appendChild(h('div', { class: 'empty' }, [
      h('div', { text: '还没有节点' }),
      h('div', { class: 'hint', text: '在下面「＋ 新节点」建一个，或者直接「● 录一段」让它自己长出来' }),
    ]))
    return
  }

  const tbl = h('table', { class: 'tbl' })
  const thead = h('thead')
  const htr = h('tr')
  for (const c of ['#', '名称', '动作', '条件', '下一步', '']) {
    htr.appendChild(h('th', { text: c }))
  }
  thead.appendChild(htr)
  tbl.appendChild(thead)
  const tbody = h('tbody')

  const entry = new Set(task.entry || [])
  order.forEach((nid, i) => {
    const node = nodes[nid]
    const sel = state.sel && state.sel.kind === 'node' && state.sel.name === nid
    const tr = h('tr', { class: 'row-click' + (sel ? ' active' : '') })

    tr.appendChild(h('td', { class: 't-idx', text: String(i + 1) }))

    const nameCell = h('td', { class: 't-ellipsis cell-click', title: '点击编辑这个节点' }, [
      h('b', { text: node.name || nid }),
      entry.has(nid) ? h('span', { class: 'badge ok', text: '入口', style: 'margin-left:6px' }) : null,
    ])
    nameCell.addEventListener('click', (e) => {
      e.stopPropagation()
      emit('node-edit', nid)
    })
    tr.appendChild(nameCell)

    const act = node.action || {}
    tr.appendChild(h('td', { class: 't-ellipsis', text: actionSummary(act), title: actionSummary(act) }))

    const cs = condSummary(node.condition)
    tr.appendChild(h('td', { class: 't-gate' }, [
      cs ? h('span', { class: 'badge ok', text: cs, title: node.condition.timeout_ms ? '超时 ' + node.condition.timeout_ms + 'ms' : '' })
         : h('span', { class: 'hint', text: '无条件' }),
    ]))

    const nexts = (node.next || []).map((n) => (nodes[n] ? (nodes[n].name || n) : n))
    tr.appendChild(h('td', {
      class: 't-ellipsis',
      text: nexts.length ? nexts.join(' / ') : '—',
      title: nexts.join(' / '),
    }))

    tr.appendChild(h('td', { class: 't-ops' }, [
      opButton('✎', '编辑节点', '', () => emit('node-edit', nid)),
      opButton('↑', '上移', '', () => emit('node-move', { id: nid, dir: -1 })),
      opButton('↓', '下移', '', () => emit('node-move', { id: nid, dir: 1 })),
      opButton('✕', '删除节点', 'danger', () => emit('node-delete', nid)),
    ]))

    tr.addEventListener('click', () => emit('node-select', nid))
    tbody.appendChild(tr)
  })

  tbl.appendChild(tbody)
  root.innerHTML = ''
  root.appendChild(tbl)

  // ---- 表尾：加节点 / 取材 ----
  const add = h('button', { class: 'primary mini', text: '＋ 新节点' })
  add.addEventListener('click', () => emit('node-add'))
  foot.appendChild(add)
  const rec = h('button', { class: 'mini', text: '● 录一段（配给选中的节点）' })
  rec.addEventListener('click', () => emit('start-record'))
  foot.appendChild(rec)
  foot.appendChild(h('span', { class: 'hint', text: '点节点名即可编辑：动作 / 条件 / 转移' }))
}
