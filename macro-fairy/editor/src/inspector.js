// 检查器 + **唯一的节点编辑器**。
//
// 统一模型之后没有「步骤」和「节点」的区别了：每个节点 = 名称 + 动作 + 条件 + 转移。
// 动作可以是复合动作（一串子动作）；条件是一组条件项（识别 / 感知 / 触发 / 配对）。
//
// 两条更新策略：
//   live() —— 改文字/数字：不重建表单，输入框保持焦点，能连续打字
//   full() —— 改结构（下拉、勾选）：重建表单，字段跟着变
import { state, set, emit } from './state.js'
import { api } from './api.js'
import { setHits, setRegions } from './canvas.js'
import { confirmAsk } from './modal.js'
import { actionSummary, condSummary, nodeOrder } from './flowtable.js'

const root = document.getElementById('inspector')
const title = document.getElementById('inspector-title')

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

// --------------------------------------------------------------- 控件

function field(label, control, hint) {
  return h('div', { class: 'field' }, [
    h('label', { text: label }),
    control,
    hint ? h('div', { class: 'hint', text: hint }) : null,
  ])
}

function textInput(value, onchange, placeholder) {
  const i = h('input', { type: 'text', placeholder: placeholder || '' })
  i.value = value ?? ''
  i.addEventListener('change', () => onchange(i.value))
  i.addEventListener('input', () => onchange(i.value))
  return i
}

function numberInput(value, onchange, step = 1) {
  const i = h('input', { type: 'number', step })
  i.value = value ?? ''
  i.addEventListener('change', () => onchange(parseFloat(i.value)))
  i.addEventListener('input', () => {
    const v = parseFloat(i.value)
    if (Number.isFinite(v)) onchange(v)
  })
  return i
}

function select(value, options, onchange) {
  const s = h('select', {})
  for (const [v, label] of options) {
    const o = h('option', { value: v, text: label })
    if (v === value) o.selected = true
    s.appendChild(o)
  }
  s.addEventListener('change', () => onchange(s.value))
  return s
}

/** 勾选列表：入口候选 / 下一步都用它。 */
function checkList(names, checkedSet, onToggle) {
  const box = h('div', { class: 'check-list' })
  if (!names.length) box.appendChild(h('div', { class: 'hint', text: '（还没有其它节点）' }))
  for (const n of names) {
    const label = h('label', { class: 'check-item' })
    const cb = h('input', { type: 'checkbox' })
    cb.checked = checkedSet.has(n)
    cb.addEventListener('change', () => onToggle(n, cb.checked))
    label.appendChild(cb)
    label.appendChild(document.createTextNode(n))
    box.appendChild(label)
  }
  return box
}

function regionInputs(value, onchange) {
  const wrapEl = h('div', { class: 'row' })
  for (let i = 0; i < 4; i++) {
    const n = h('input', { type: 'number', step: 1, placeholder: 'l,t,r,b'.split(',')[i] })
    n.value = value ? value[i] : ''
    n.addEventListener('change', () => {
      const cur = [...wrapEl.querySelectorAll('input')].map((x) => parseInt(x.value || 0, 10))
      onchange(cur)
    })
    wrapEl.appendChild(n)
  }
  return wrapEl
}

/** 解析 "a,b,c" → 数字数组；有一项不是数字就返回 null（打字中途不写坏数据）。 */
function nums(text) {
  const parts = String(text).split(',').map((x) => Number(x.trim()))
  return parts.every((n) => Number.isFinite(n)) ? parts : null
}

// --------------------------------------------------------------- 更新策略

function live(mut) {
  mut()
  set({ dirty: true })
  emit('task-live')
}

function full(mut) {
  mut()
  set({ dirty: true })
  emit('task-changed')
}

// --------------------------------------------------------------- 条件项

const COND_ITEM_TYPES = [
  ['template', '模板出现（识别）'],
  ['gone', '模板消失（感知）'],
  ['ocr', '文字出现（识别）'],
  ['color', '色块出现（识别）'],
  ['stable', '画面稳定（感知）'],
  ['changed', '画面变化（感知）'],
  ['click', '先点一下（触发）'],
  ['click_gone', '点掉它 → 等它消失（配对）'],
  ['always', '恒真（永远成立）'],
]

const COND_ITEM_LABEL = {
  template: '模板', gone: '消失', ocr: '文字', color: '色块',
  stable: '稳定', changed: '变化', click: '点击', click_gone: '点→消失',
  always: '恒真',
}

function freshCondItem(type) {
  const item = { type }
  if (type === 'always') return item
  if (type === 'template' || type === 'gone' || type === 'click_gone') item.template = ''
  if (type === 'ocr') item.expected = ''
  if (type === 'color') {
    item.region = [0, 0, 400, 300]
    item.hsv_low = [0, 0, 0]; item.hsv_high = [179, 255, 255]; item.min_ratio = 0.5
  }
  if (type === 'stable' || type === 'changed') {
    item.region = [0, 0, 400, 300]; item.frames = 3
  }
  if (type === 'click') item.point = [0, 0]
  if (type === 'click_gone') item.point = [0, 0]
  return item
}

/** 条件编辑器：一组条件项 + all/any + 超时策略。 */
function buildConditionEditor(getCond, setCond, opts = {}) {
  const wrap = h('div')
  const paint = () => {
    wrap.innerHTML = ''
    const cond = getCond()
    const items = cond?.items || []

    const head = h('div', { class: 'cond-head' }, [
      h('span', { class: 'cond-label', text: '条件项' }),
      select(cond?.mode || 'all', [['all', '全部成立'], ['any', '任一成立']], (v) => {
        setCond({ ...(cond || {}), mode: v })
        paint()
      }),
      h('span', { class: 'cond-label', text: '超时' }),
      numberInput(cond?.timeout_ms ?? 8000, (v) => {
        setCond({ ...(cond || { items: [] }), timeout_ms: v })
      }, 500),
      h('span', { class: 'cond-label', text: '超时后' }),
      select(cond?.on_timeout || 'next', [
        ['next', '跳过这个节点'],
        ['fallback', '按兜底键回入口'],
        ['abort', '中止整个任务'],
      ], (v) => {
        setCond({ ...(cond || { items: [] }), on_timeout: v })
        paint()
      }),
    ])
    wrap.appendChild(head)

    const list = h('div', { class: 'cond-list' })
    if (!items.length) {
      list.appendChild(h('div', { class: 'hint', text: '没有条件项 = 无条件直接执行' }))
    }
    items.forEach((item, k) => list.appendChild(condItemRow(item, k, items, setCond, paint, opts)))
    wrap.appendChild(list)

    const add = h('div', { class: 'cond-add' })
    const sel = h('select')
    for (const [v, label] of COND_ITEM_TYPES) {
      sel.appendChild(h('option', { value: v, text: label }))
    }
    const addBtn = h('button', { class: 'mini', text: '＋ 添加条件项' })
    addBtn.addEventListener('click', () => {
      const cur = getCond() || { mode: 'all', timeout_ms: 8000, on_timeout: 'next' }
      setCond({ ...cur, items: [...(cur.items || []), freshCondItem(sel.value)] })
      paint()
    })
    add.appendChild(sel)
    add.appendChild(addBtn)
    wrap.appendChild(add)
  }
  paint()
  return wrap
}

function condItemRow(item, k, items, setCond, repaint, opts) {
  const row = h('div', { class: 'cond-item' })
  const upd = (patch) => {
    const next = items.slice()
    next[k] = { ...item, ...patch }
    setCond({ ...(opts.getCond() || {}), items: next })
  }
  const head = h('div', { class: 'cond-item-head' }, [
    h('span', { class: 'badge ' + (item.type === 'click' ? 'warn' : 'ok'), text: COND_ITEM_LABEL[item.type] || item.type }),
    select(item.type, COND_ITEM_TYPES, (v) => {
      const fresh = freshCondItem(v)
      if (v === item.type) return
      if (v === 'template' || v === 'gone' || v === 'click_gone') fresh.template = item.template || ''
      if (v === 'ocr') fresh.expected = item.expected || ''
      if (v === 'color') { fresh.region = item.region; fresh.hsv_low = item.hsv_low; fresh.hsv_high = item.hsv_high; fresh.min_ratio = item.min_ratio }
      if (v === 'stable' || v === 'changed') { fresh.region = item.region; fresh.frames = item.frames }
      if (v === 'click' || v === 'click_gone') fresh.point = item.point || [0, 0]
      const next = items.slice()
      next[k] = fresh
      setCond({ ...(opts.getCond() || {}), items: next })
      repaint()
    }),
    h('span', { class: 'spacer' }),
    h('span', { class: 'hint', text: `#${k + 1}` }),
    (() => {
      const b = h('button', { class: 'icon danger', text: '✕', title: '删除这个条件项' })
      b.addEventListener('click', () => {
        setCond({ ...(opts.getCond() || {}), items: items.filter((_, i) => i !== k) })
        repaint()
      })
      return b
    })(),
  ])
  row.appendChild(head)

  const body = h('div', { class: 'cond-item-body' })
  if (item.type === 'template' || item.type === 'gone') {
    body.appendChild(field('模板路径', textInput(item.template, (v) => upd({ template: v }))))
    body.appendChild(field('匹配阈值', numberInput(item.threshold ?? 0.9, (v) => upd({ threshold: v }), 0.05)))
    if (opts.onPickTemplate) {
      const b = h('button', { class: 'mini', text: '⚙ 用截图/图片来定这个模板' })
      b.addEventListener('click', () => opts.onPickTemplate(k))
      body.appendChild(b)
    }
  } else if (item.type === 'click_gone') {
    body.appendChild(field('点哪里 x,y（全局）', textInput((item.point || []).join(','), (v) => { const n = nums(v); if (n && n.length >= 2) upd({ point: n }) })))
    body.appendChild(field('等什么模板消失', textInput(item.template, (v) => upd({ template: v }))))
    body.appendChild(field('匹配阈值', numberInput(item.threshold ?? 0.9, (v) => upd({ threshold: v }), 0.05)))
    if (opts.onPickTemplate) {
      const b = h('button', { class: 'mini', text: '⚙ 用截图/图片来定这个模板' })
      b.addEventListener('click', () => opts.onPickTemplate(k))
      body.appendChild(b)
    }
  } else if (item.type === 'ocr') {
    body.appendChild(field('期望文字', textInput(item.expected, (v) => upd({ expected: v }), '确定')))
    body.appendChild(field('识别区域', regionInputs(item.region, (v) => upd({ region: v }))))
    body.appendChild(field('置信度', numberInput(item.threshold ?? 0.8, (v) => upd({ threshold: v }), 0.05)))
  } else if (item.type === 'color') {
    body.appendChild(field('区域', regionInputs(item.region, (v) => upd({ region: v }))))
    body.appendChild(field('HSV 下界', textInput((item.hsv_low || []).join(','), (v) => { const n = nums(v); if (n) upd({ hsv_low: n }) }, '0,0,0')))
    body.appendChild(field('HSV 上界', textInput((item.hsv_high || []).join(','), (v) => { const n = nums(v); if (n) upd({ hsv_high: n }) }, '179,255,255')))
    body.appendChild(field('最小占比', numberInput(item.min_ratio ?? 0.5, (v) => upd({ min_ratio: v }), 0.05)))
  } else if (item.type === 'stable' || item.type === 'changed') {
    body.appendChild(field('观察区域', regionInputs(item.region, (v) => upd({ region: v }))))
    body.appendChild(field('连续帧数', numberInput(item.frames ?? 3, (v) => upd({ frames: v }), 1)))
    body.appendChild(field('变化阈值', numberInput(item.tol ?? 12, (v) => upd({ tol: v }), 1)))
  } else if (item.type === 'click') {
    body.appendChild(field('坐标 x,y（全局）', textInput((item.point || []).join(','), (v) => { const n = nums(v); if (n && n.length >= 2) upd({ point: n }) })))
  }
  row.appendChild(body)
  return row
}

// --------------------------------------------------------------- 动作

const ACTION_TYPES = [
  ['click', '点击'],
  ['key', '按键'],
  ['wait', '等待'],
  ['scroll', '滚动'],
  ['swipe', '滑动'],
  ['screenshot', '截图'],
  ['sequence', '组合动作（一串子动作）'],
  ['stop', '结束任务'],
]

function freshAction(type) {
  if (type === 'click') return { type: 'click', x: 0, y: 0 }
  if (type === 'key') return { type: 'key', key: 'esc' }
  if (type === 'wait') return { type: 'wait', ms: 800 }
  if (type === 'scroll') return { type: 'scroll', dy: -3 }
  if (type === 'swipe') return { type: 'swipe', points: [0, 0, 200, 0], duration_ms: 300 }
  if (type === 'screenshot') return { type: 'screenshot' }
  if (type === 'sequence') return { type: 'sequence', steps: [] }
  return { type: 'stop' }
}

/** 一个动作的参数表单（节点的动作、组合动作的子动作共用）。 */
function actionFields(act, upd, opts = {}) {
  const box = h('div')
  const t = act.type
  if (t === 'click') {
    box.appendChild(field('坐标 x,y（全局）', textInput(
      act.point ? act.point.join(',') : (act.x !== undefined ? `${act.x},${act.y}` : ''),
      (v) => {
        if (!v) { upd({ point: undefined, x: undefined, y: undefined }); return }
        const n = nums(v)
        if (!n || n.length < 2) return
        upd({ point: n, x: undefined, y: undefined })
      },
      '留空 = 点条件命中的框中心')))
    box.appendChild(field('鼠标键', select(act.button || 'left',
      [['left', '左键'], ['right', '右键'], ['middle', '中键']],
      (v) => upd({ button: v }))))
  } else if (t === 'key') {
    box.appendChild(field('按键名', textInput(act.key, (v) => upd({ key: v }), 'esc')))
    box.appendChild(field('次数', numberInput(act.presses ?? 1, (v) => upd({ presses: v }))))
  } else if (t === 'wait') {
    box.appendChild(field('毫秒', numberInput(act.ms ?? 800, (v) => upd({ ms: v }), 100)))
  } else if (t === 'scroll') {
    box.appendChild(field('滚动量（负=向下）', numberInput(act.dy ?? -3, (v) => upd({ dy: v }))))
  } else if (t === 'swipe') {
    box.appendChild(field('起点→终点 x1,y1,x2,y2', textInput(
      (act.points || []).join(','), (v) => { const n = nums(v); if (n) upd({ points: n }) })))
    box.appendChild(field('时长 ms', numberInput(act.duration_ms ?? 300, (v) => upd({ duration_ms: v }), 50)))
  }
  return box
}

/** 动作编辑器：类型 + 参数；组合动作再列子动作。 */
function buildActionEditor(getAct, setAct, opts = {}) {
  const wrap = h('div')
  const paint = () => {
    wrap.innerHTML = ''
    const act = getAct() || { type: 'wait', ms: 0 }
    const upd = (patch) => setAct({ ...act, ...patch })

    const head = h('div', { class: 'cond-head' }, [
      h('span', { class: 'cond-label', text: '动作' }),
      select(act.type, ACTION_TYPES, (v) => {
        setAct(freshAction(v))
        paint()
      }),
      h('span', { class: 'hint', text: actionSummary(act) }),
    ])
    wrap.appendChild(head)
    wrap.appendChild(actionFields(act, upd, opts))

    if (act.type === 'sequence') {
      const subs = act.steps || []
      const list = h('div', { class: 'cond-list' })
      if (!subs.length) {
        list.appendChild(h('div', { class: 'hint', text: '还没有子动作——「录一段」可以一次把整段录进来' }))
      }
      subs.forEach((sub, i) => {
        const item = h('div', { class: 'cond-item' })
        const updSub = (patch) => {
          const next = subs.slice()
          next[i] = { ...sub, ...patch }
          setAct({ ...act, steps: next })
        }
        item.appendChild(h('div', { class: 'cond-item-head' }, [
          h('span', { class: 'badge flow', text: `#${i + 1}` }),
          select(sub.type, ACTION_TYPES, (v) => {
            const next = subs.slice()
            next[i] = freshAction(v)
            setAct({ ...act, steps: next })
            paint()
          }),
          h('span', { class: 'spacer' }),
          h('span', { class: 'hint', text: actionSummary(sub) }),
          (() => {
            const b = h('button', { class: 'icon danger', text: '✕', title: '删掉这个子动作' })
            b.addEventListener('click', () => {
              setAct({ ...act, steps: subs.filter((_, k) => k !== i) })
              paint()
            })
            return b
          })(),
        ]))
        item.appendChild(actionFields(sub, updSub, opts))
        list.appendChild(item)
      })
      wrap.appendChild(list)

      const add = h('div', { class: 'cond-add' })
      const sel = h('select')
      for (const [v, label] of ACTION_TYPES) {
        if (v === 'sequence') continue
        sel.appendChild(h('option', { value: v, text: label }))
      }
      const addBtn = h('button', { class: 'mini', text: '＋ 加一个子动作' })
      addBtn.addEventListener('click', () => {
        setAct({ ...act, steps: [...subs, freshAction(sel.value)] })
        paint()
      })
      add.appendChild(sel)
      add.appendChild(addBtn)
      wrap.appendChild(add)
    }
  }
  paint()
  return wrap
}

// --------------------------------------------------------------- 节点编辑器

/** 节点编辑表单（弹窗用）。自绘：结构变了会重画，文字输入不重画。 */
export function buildNodeForm(task, nodeId) {
  const wrap = h('div')
  const paint = () => {
    wrap.innerHTML = ''
    paintNode(task, nodeId, wrap, paint)
  }
  paint()
  return wrap
}

function paintNode(task, nodeId, wrap, repaint) {
  const nodes = task.nodes || {}
  const node = nodes[nodeId]
  if (!node) return

  // ---- 名称 ----
  const nameBox = h('div', { class: 'box' }, [h('h3', { text: '这个节点叫什么' })])
  nameBox.appendChild(field('名称', textInput(node.name || nodeId, (v) => {
    live(() => { node.name = v })
  })))
  wrap.appendChild(nameBox)

  // ---- 动作 ----
  const actBox = h('div', { class: 'box' }, [h('h3', { text: '动作（就绪后做什么）' })])
  const getAct = () => node.action || { type: 'wait', ms: 0 }
  const setAct = (a) => live(() => { node.action = a })
  actBox.appendChild(buildActionEditor(getAct, setAct))
  wrap.appendChild(actBox)

  // ---- 条件 ----
  const condBox = h('div', { class: 'box' }, [h('h3', { text: '条件（执行前先等它成立）' })])
  const getCond = () => node.condition || null
  const setCond = (c) => live(() => {
    if (c) node.condition = c
    else delete node.condition
  })
  condBox.appendChild(buildConditionEditor(getCond, setCond, {
    getCond,
    onPickTemplate: (item) => emit('pick-condition-template', { node: nodeId, item }),
  }))
  condBox.appendChild(h('div', {
    class: 'hint',
    text: '条件项分四类：识别（模板/文字/色块出现）、感知（模板消失、画面稳定、画面变化）、'
      + '触发（先点一下）、配对（点掉它→等它消失）。多项之间「全部成立」或「任一成立」。',
  }))
  const rm = h('button', { class: 'danger mini', text: '移除整个条件', style: 'margin-top:6px' })
  rm.addEventListener('click', () => {
    live(() => { delete node.condition })
    repaint()
  })
  condBox.appendChild(rm)
  wrap.appendChild(condBox)

  // ---- 转移 ----
  const flowBox = h('div', { class: 'box' }, [h('h3', { text: '接下来（做完这个节点去哪）' })])
  const others = Object.keys(nodes).filter((n) => n !== nodeId)
  flowBox.appendChild(h('label', { class: 'field-label', text: '下一步候选（可勾多个）' }))
  flowBox.appendChild(checkList(others.map((n) => `${nodes[n].name || n}`), new Set(node.next || []), (label, on) => {
    const target = others.find((n) => (nodes[n].name || n) === label)
    if (!target) return
    full(() => {
      const s = new Set(node.next || [])
      on ? s.add(target) : s.delete(target)
      node.next = [...s]
    })
  }))
  flowBox.appendChild(h('div', { class: 'hint', text: '不勾 = 任务到此结束。勾多个 = 又一组「候选列表」' }))
  flowBox.appendChild(field('本节点等待超时 ms', numberInput(node.timeout_ms ?? '', (v) => {
    live(() => { node.timeout_ms = v || undefined })
  }, 500)))
  flowBox.appendChild(field('动作后等待 ms', numberInput(node.post_action_ms ?? '', (v) => {
    live(() => { node.post_action_ms = v || undefined })
  }, 100)))
  wrap.appendChild(flowBox)
}

// --------------------------------------------------------------- 渲染入口

export function renderInspector() {
  root.innerHTML = ''
  const task = state.task
  if (!task) {
    title.textContent = '开始'
    root.appendChild(h('div', { class: 'empty' }, [
      h('div', { text: '还没有任务' }),
      h('button', { class: 'primary', text: '＋ 新建任务', onclick: () => emit('new-task') }),
      ' 或 ',
      h('button', { class: 'record', text: '● 录制', onclick: () => emit('start-record') }),
    ]))
    return
  }

  const nodeId = state.sel && state.sel.kind === 'node' ? state.sel.name : null
  if (nodeId && (task.nodes || {})[nodeId]) {
    renderNodeSummary(task, nodeId)
  } else {
    renderTaskPanel(task)
  }
}

/** 右侧：当前节点的摘要 + 打开弹窗编辑。 */
function renderNodeSummary(task, nodeId) {
  const node = task.nodes[nodeId]
  title.textContent = `节点 · ${node.name || nodeId}`
  const box = h('div', { class: 'box' }, [h('h3', { text: '当前节点' })])
  box.appendChild(h('div', { style: 'font-weight:600;margin-bottom:4px', text: actionSummary(node.action) }))
  const cs = condSummary(node.condition)
  box.appendChild(h('div', {
    class: 'hint',
    text: cs
      ? `条件：${cs}（超时 ${node.condition.timeout_ms ?? 8000}ms，超时后${
          node.condition.on_timeout === 'abort' ? '中止'
            : node.condition.on_timeout === 'fallback' ? '回入口' : '跳过'}）`
      : '没有条件：就绪后直接执行',
  }))
  const edit = h('button', { class: 'primary', text: '✎ 在弹窗中编辑这个节点' })
  edit.addEventListener('click', () => emit('node-edit', nodeId))
  box.appendChild(edit)
  root.appendChild(box)

  const nexts = (node.next || []).map((n) => (task.nodes[n] ? (task.nodes[n].name || n) : n))
  const nbox = h('div', { class: 'box' }, [h('h3', { text: '接下来' })])
  nbox.appendChild(h('div', { class: 'hint', text: nexts.length ? nexts.join(' / ') : '（结束）' }))
  root.appendChild(nbox)
}

/** 右侧：任务级面板（设置 / 入口 / 节点清单）。 */
function renderTaskPanel(task) {
  title.textContent = `任务 · ${task.name || ''}`
  const touch = () => { set({ dirty: true }) }

  const s = task.settings || (task.settings = {})
  const setBox = h('div', { class: 'box' }, [h('h3', { text: '任务设置' })])
  setBox.appendChild(field('轮询间隔 ms', numberInput(s.poll_interval_ms ?? 250, (v) => { s.poll_interval_ms = v; touch() }, 50)))
  setBox.appendChild(field('条件等待超时 ms', numberInput(s.timeout_ms ?? 10000, (v) => { s.timeout_ms = v; touch() }, 500)))
  setBox.appendChild(field('兜底键', textInput(s.fallback_key ?? 'esc', (v) => { s.fallback_key = v; touch() })))
  root.appendChild(setBox)

  const nodes = task.nodes || {}
  const names = Object.keys(nodes)
  const entryBox = h('div', { class: 'box' }, [h('h3', { text: '入口候选（勾选）' })])
  entryBox.appendChild(h('div', { class: 'hint', text: '从这些节点里挑一个就绪的执行。勾多个 = 「有弹窗先关、没弹窗直接找入口」。' }))
  entryBox.appendChild(checkList(names.map((n) => nodes[n].name || n), new Set(task.entry || []), (label, on) => {
    const id = names.find((n) => (nodes[n].name || n) === label)
    if (!id) return
    const e = new Set(task.entry || [])
    on ? e.add(id) : e.delete(id)
    task.entry = [...e]
    touch()
    emit('task-changed')
  }))
  root.appendChild(entryBox)

  const listBox = h('div', { class: 'box' }, [h('h3', { text: `节点（${names.length}）` })])
  for (const n of nodeOrder(task)) {
    const node = nodes[n]
    const row = h('div', { class: 'node-row' }, [
      h('span', { text: node.name || n }),
      h('span', { class: 'hint', text: actionSummary(node.action) }),
    ])
    row.addEventListener('click', () => {
      set({ sel: { kind: 'node', name: n } })
      emit('task-changed')
    })
    listBox.appendChild(row)
  }
  const add = h('button', { text: '＋ 新节点' })
  add.addEventListener('click', () => emit('node-add'))
  listBox.appendChild(add)
  listBox.appendChild(h('div', { class: 'hint', text: '💡 拖框 / 录一段 / 导入图片，都比手填快' }))
  root.appendChild(listBox)
}

// --------------------------------------------------------------- 匹配预览

export async function previewMatch(rec) {
  const image = state.image
  if (!image) return alert('先在左侧点一张截图')
  if (!rec.template) return alert('这个条件还没有模板：先在画面上拖框裁一个')
  const res = await api.match({
    image: image.path,
    template: rec.template,
    mask: rec.mask || null,
    threshold: rec.threshold ?? 0.8,
  })
  setHits(res.hits)
  setRegions(rec.region ? [rec.region] : [])
}
