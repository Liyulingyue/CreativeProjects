// 入口：多页面外壳（总览 / 编排 / 运行 / 帮助）+ 统一节点模型 + 取材
import './style.css'
import { api } from './api.js'
import { state, set, on, emit } from './state.js'
import { initCanvas, showImage, setHits, setRegions, currentImagePath } from './canvas.js'
import { renderFlowTable, h, actionSummary, condSummary, nodeOrder } from './flowtable.js'
import { renderInspector, buildNodeForm } from './inspector.js'
import { askText, confirmAsk, openDialog } from './modal.js'

const picker = document.getElementById('task-picker')
const shotsBox = document.getElementById('shots')
const logBox = document.getElementById('log')
const statusEl = document.getElementById('status')
const toastEl = document.getElementById('toast')
const recBanner = document.getElementById('record-banner')
const cardsBox = document.getElementById('task-cards')

let runId = null
let runSince = 0
let runTimer = null
let recTimer = null
let saveTimer = null

// ---------------------------------------------------------------- 基础工具

function toast(msg, kind = 'ok') {
  // 同一条消息 3 秒内不重复刷屏（边打字边校验时很吵）
  const now = Date.now()
  if (toast._last === msg && now - (toast._at || 0) < 3000) return
  toast._last = msg
  toast._at = now
  toastEl.textContent = msg
  toastEl.className = `toast show ${kind}`
  clearTimeout(toast._t)
  toast._t = setTimeout(() => (toastEl.className = 'toast'), 3600)
}

function setStatus(msg, kind = '') {
  statusEl.textContent = msg
  statusEl.className = 'status ' + kind
}

function fmtSize(n) {
  if (!n && n !== 0) return ''
  return n < 1024 ? `${n} B` : `${(n / 1024).toFixed(1)} KB`
}

// ---------------------------------------------------------------- 页面切换

const VIEWS = ['overview', 'editor', 'run', 'help']

function setView(name) {
  if (!VIEWS.includes(name)) name = 'overview'
  for (const v of VIEWS) {
    document.getElementById('view-' + v).classList.toggle('hidden', v !== name)
  }
  document.querySelectorAll('.rail-btn').forEach((b) => {
    b.classList.toggle('active', b.dataset.view === name)
  })
  if (location.hash.slice(1) !== name) location.hash = name
  if (name === 'overview') renderOverview()
}

document.querySelectorAll('.rail-btn').forEach((b) => {
  b.addEventListener('click', () => setView(b.dataset.view))
})
window.addEventListener('hashchange', () => setView(location.hash.slice(1)))

// ---------------------------------------------------------------- 自动保存

function scheduleSave() {
  clearTimeout(saveTimer)
  saveTimer = setTimeout(() => saveTask(true), 800)
}

async function saveTask(silent = false) {
  if (!state.task) return
  clearTimeout(saveTimer)
  try {
    const res = await api.saveTask(state.taskName, state.task)
    set({ dirty: false })
    if (!silent) toast('已保存 ✔')
    if (res.warnings && res.warnings.length) toast(res.warnings.join('；'), 'warn')
    renderOverview()
  } catch (e) {
    // 校验没过（条件还没配全）是常态，给个温和的提示
    if (!silent) toast(e.message, 'err')
    else toast('还没保存（条件没配完）：' + e.message, 'warn')
  }
}

// ---------------------------------------------------------------- 载入

async function refreshTree() {
  const tree = await api.tree()
  set({ tasks: tree.tasks, assets: tree.assets, shots: tree.shots })
  picker.innerHTML = ''
  if (!tree.tasks.length) picker.appendChild(h('option', { text: '（还没有任务）' }))
  for (const t of tree.tasks) {
    picker.appendChild(h('option', { value: t.path, text: t.name }))
  }
  if (state.taskName) picker.value = state.taskName   // 重建下拉后保持当前选择
  renderShots()
  renderOverview()
}

async function loadTask(name) {
  const res = await api.loadTask(name)
  set({ taskName: name, task: res.task, dirty: false, sel: null, hits: [], regions: [] })
  picker.value = name
  renderAll()
  draw()
  renderOverview()
  if (res.migrated) toast('旧格式任务已迁移成统一节点模型，下次保存即生效')
}

function renderShots() {
  shotsBox.innerHTML = ''
  const list = [...state.shots, ...state.assets]
  if (!list.length) {
    shotsBox.appendChild(h('div', { class: 'empty', text: '还没有素材：录制 / 抓屏后会出现在这里' }))
    return
  }
  for (const f of list) {
    const cell = h('div', { class: 'thumb' })
    const img = h('img', { src: api.imageUrl(f.path), loading: 'lazy', title: f.path })
    img.addEventListener('click', () => {
      showImage(f.path)
      document.getElementById('canvas-hint').textContent = `当前：${f.path}`
    })
    cell.appendChild(img)
    cell.appendChild(h('span', { class: 'thumb-name', text: f.name }))
    shotsBox.appendChild(cell)
  }
}

function renderAll() {
  renderFlowTable()
  renderInspector()
  renderTaskbar()
}

// ---------------------------------------------------------------- 总览页

function renderOverview() {
  if (!cardsBox) return
  cardsBox.innerHTML = ''
  if (!state.tasks.length) {
    cardsBox.appendChild(h('div', { class: 'empty' }, [
      h('div', { text: '还没有任务' }),
      h('div', { class: 'hint', text: '点右上角「＋ 新建任务」，或「● 录制新任务」直接录一段' }),
    ]))
    return
  }
  for (const t of state.tasks) {
    const card = h('div', { class: 'card' + (state.taskName === t.path ? ' current' : '') })
    card.appendChild(h('div', { class: 'card-title', text: t.name }))

    const meta = h('div', { class: 'card-meta' })
    meta.appendChild(h('span', { class: 'badge flow', text: '节点图' }))
    if (t.count !== undefined && t.count !== null) {
      meta.appendChild(h('span', { text: `${t.count} 个节点` }))
    }
    if (t.gates) meta.appendChild(h('span', { class: 'badge ok', text: `${t.gates} 个条件` }))
    if (t.size) meta.appendChild(h('span', { text: fmtSize(t.size) }))
    card.appendChild(meta)

    const foot = h('div', { class: 'card-foot' })
    const open = h('button', { class: 'primary', text: '打开编排' })
    open.addEventListener('click', async () => {
      await loadTask(t.path)
      setView('editor')
    })
    foot.appendChild(open)
    const del = h('button', { class: 'danger', text: '删除' })
    del.addEventListener('click', async () => {
      if (!(await confirmAsk(`删除任务 ${t.name}？（模板和截图不会删除）`))) return
      try {
        await api.taskDelete(t.path)
        if (state.taskName === t.path) {
          set({ task: null, taskName: null, sel: null })
          renderAll()
        }
        await refreshTree()
        toast('已删除')
      } catch (e) {
        toast(e.message, 'err')
      }
    })
    foot.appendChild(del)
    card.appendChild(foot)
    cardsBox.appendChild(card)
  }
}

// ---------------------------------------------------------------- 任务状态条

/** 统计当前任务的真实状态——不是一次性向导进度，而是随时可看的体检表。 */
function renderTaskbar() {
  const t = state.task
  const title = document.getElementById('tb-title')
  const kind = document.getElementById('tb-kind')
  const stats = document.getElementById('tb-stats')
  stats.innerHTML = ''

  if (!t) {
    title.textContent = '未加载任务'
    kind.textContent = ''
    stats.appendChild(h('span', { class: 'stat', text: '在「总览」挑一个任务，或新建一个' }))
    renderPickHint()
    return
  }

  title.textContent = t.name || state.taskName || '任务'
  kind.textContent = '节点图'
  kind.className = 'badge flow'

  const nodes = t.nodes || {}
  const order = nodeOrder(t)
  const add = (cls, text, onClick, tip) => {
    const s = h('span', { class: 'stat ' + cls, text })
    if (tip) s.title = tip
    if (onClick) s.addEventListener('click', onClick)
    stats.appendChild(s)
  }
  const realItems = (n) => ((nodes[n].condition || {}).items || [])
    .filter((i) => i.type !== 'always')
  const withCond = order.filter((n) => realItems(n).length)
  const bare = order.filter((n) => !realItems(n).length)

  add('info', `${order.length} 个节点`)
  add('info', `入口 ${(t.entry || []).length} 个`)
  add('ok', `${withCond.length} 个有条件`)
  if (bare.length) {
    add('warn', `${bare.length} 个无条件`, () => {
      set({ sel: { kind: 'node', name: bare[0] } })
      emit('task-changed')
    }, '点一下跳到第一个没有条件的节点')
  }

  const recBtn = document.getElementById('btn-record')
  recBtn.textContent = state.recording ? '■ 结束录制' : '● 录制追加'
  recBtn.title = t
    ? `录一段真实操作，录完追加进当前任务「${t.name || ''}」`
    : '录一段真实操作（会新建一个任务）'
  renderModeSwitch()
  renderPickHint()
}

/** 状态条右侧提示：取材按钮现在作用于谁。 */
function renderPickHint() {
  const hint = document.getElementById('tb-target-hint')
  if (!hint) return
  const target = currentTarget()
  hint.textContent = target
    ? `取材（配到节点「${target.label}」）：`
    : '取材（先选中一个节点，就能配它）：'
}

// ---------------------------------------------------------------- 拖框模式

// 画面上的两种配法：配成条件的模板 / 配成点击的坐标
const MODES = [
  ['template', '配模板', '拖框 = 裁一块模板，配给选中节点的条件'],
  ['point', '配坐标', '点/拖 = 配给选中节点的点击坐标'],
]

function renderModeSwitch() {
  const box = document.getElementById('mode-switch')
  box.innerHTML = ''
  if (!MODES.some(([m]) => m === state.dragMode)) set({ dragMode: MODES[0][0] })
  for (const [mode, label] of MODES) {
    const b = document.createElement('button')
    b.className = 'mini' + (state.dragMode === mode ? ' active' : '')
    b.textContent = label
    b.addEventListener('click', () => {
      setDragMode(mode)
      const def = MODES.find(([m]) => m === mode)
      if (def) document.getElementById('canvas-hint').textContent = def[2]
    })
    box.appendChild(b)
  }
}

function setDragMode(mode) {
  set({ dragMode: mode, hits: [], regions: [] })
  renderModeSwitch()
}

// ---------------------------------------------------------------- 画布

/** 当前选中的节点（可配置对象）。 */
function currentTarget() {
  const t = state.task
  const sel = state.sel
  if (!t || !sel || sel.kind !== 'node') return null
  const node = (t.nodes || {})[sel.name]
  if (!node) return null
  return { id: sel.name, label: node.name || sel.name }
}

initCanvas({
  // 单击画面 = 配一个点击坐标给选中的节点
  onClick: (x, y) => {
    const t = state.task
    if (!t) return toast('先新建一个任务', 'warn')
    const target = currentTarget()
    if (!target) return toast('先在左边的表里选中一个节点', 'warn')
    if (state.dragMode !== 'point') return
    const [ox, oy] = (state.image && state.image.origin) || [0, 0]
    const node = t.nodes[target.id]
    const act = node.action || (node.action = { type: 'click', x: 0, y: 0 })
    if (act.type !== 'click') return toast('这个节点的动作不是点击，先在弹窗里改成「点击」', 'warn')
    act.x = x + ox
    act.y = y + oy
    delete act.point
    set({ dirty: true })
    emit('task-changed')
    toast(`已把点击坐标配给「${target.label}」`)
  },

  // 拖框 = 裁模板（配条件）或配坐标
  onBox: async (rect) => {
    const image = currentImagePath()
    if (!image) return
    const t = state.task
    if (!t) return toast('先新建一个任务', 'warn')
    const target = currentTarget()
    if (!target) return toast('先在左边的表里选中一个节点', 'warn')
    const [ox, oy] = (state.image && state.image.origin) || [0, 0]

    if (state.dragMode === 'point') {
      const node = t.nodes[target.id]
      const act = node.action || (node.action = { type: 'click', x: 0, y: 0 })
      if (act.type !== 'click') return toast('这个节点的动作不是点击', 'warn')
      act.x = rect[0] + ox
      act.y = rect[1] + oy
      delete act.point
      set({ dirty: true })
      emit('task-changed')
      toast(`已把点击坐标配给「${target.label}」`)
      return
    }

    // 裁模板 → 配成这个节点的条件
    const stem = state.taskName.replace(/^tasks\//, '').replace(/\.json$/, '')
    const safe = String(t.nodes[target.id].name || target.id).replace(/[\\/:*?"<>|]/g, '_')
    const out = `assets/templates/${stem}/${safe}.png`
    try {
      await api.crop({ image, rect, out })
      const node = t.nodes[target.id]
      const cond = node.condition
        || { mode: 'all', timeout_ms: 8000, on_timeout: 'next', items: [] }
      const items = (cond.items || []).filter((i) => i.type !== 'template')
      cond.items = [...items, { type: 'template', template: out, threshold: 0.9 }]
      node.condition = cond
      set({ dirty: true })
      emit('task-changed')
      await saveTask(true)
      toast(`模板已配给「${target.label}」的条件 ✔`)
      const m = await api.match({ image, template: out, threshold: 0.9 })
      setHits(m.hits)
      refreshTree()
    } catch (e) {
      toast(e.message, 'err')
    }
  },
})

// ---------------------------------------------------------------- 取材：配置节点

/**
 * 抓屏 / 导入图片 / 录一段 —— 都是**配置节点**的手段。
 * 有选中节点就作用于它；没选中就是任务级（追加节点）。
 */
async function pickSource(kind) {
  const t = state.task
  if (!t) return toast('先选一个任务', 'warn')
  const target = currentTarget()

  if (kind === 'record') {
    if (!target) return emit('start-record')
    return recordForTarget(target)
  }
  if (kind === 'import') return importForTarget(target)
  if (kind === 'shot') return captureForTarget(target)
}

/** 抓屏：抓当前屏幕 → 放到「画面」上 → 拖框 → 作为选中节点的条件模板。 */
async function captureForTarget(target) {
  try {
    const res = await api.live(null)
    await refreshTree()
    showImage(res.path, res.origin)
    document.getElementById('canvas-hint').textContent = `当前：${res.path}`
    if (target) {
      setDragMode('template')
      toast(`已抓屏 ✔ 在画面上拖框 → 配成「${target.label}」的条件模板`)
    } else {
      toast('已抓取当前屏幕 ✔（选中一个节点后，抓屏就会变成「配置它」的手段）')
    }
  } catch (e) {
    toast(e.message, 'err')
  }
}

/** 导入图片：上传 → 直接作为选中节点的条件模板。 */
function importForTarget(target) {
  const input = document.createElement('input')
  input.type = 'file'
  input.accept = 'image/*'
  input.addEventListener('change', async () => {
    const file = input.files && input.files[0]
    if (!file) return
    try {
      const bytes = new Uint8Array(await file.arrayBuffer())
      let bin = ''
      for (let i = 0; i < bytes.length; i += 0x8000) {
        bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000))
      }
      const res = await api.asset(file.name, btoa(bin), state.taskName)
      await refreshTree()
      if (target) {
        applyTemplateToTarget(target, res.path)
        toast(`已导入并配给「${target.label}」✔`)
      } else {
        toast(`已导入素材 ${res.path}`)
      }
    } catch (e) {
      toast(e.message, 'err')
    }
  })
  input.click()
}

/** 把一个模板路径配到目标节点的条件上。 */
function applyTemplateToTarget(target, templatePath) {
  const t = state.task
  const node = t.nodes[target.id]
  // 正在给某个条件项配模板 → 直接换掉那一条
  if (state.pickCond && state.pickCond.node === target.id) {
    const cond = node.condition
      || { mode: 'all', timeout_ms: 8000, on_timeout: 'next', items: [] }
    const items = (cond.items || []).slice()
    const k = state.pickCond.item
    if (items[k]) items[k] = { ...items[k], template: templatePath }
    cond.items = items
    node.condition = cond
    set({ dirty: true, pickCond: null })
    emit('task-changed')
    return
  }
  const cond = node.condition
    || { mode: 'all', timeout_ms: 8000, on_timeout: 'next', items: [] }
  const items = (cond.items || []).filter((i) => i.type !== 'template')
  cond.items = [...items, { type: 'template', template: templatePath, threshold: 0.9 }]
  node.condition = cond
  set({ dirty: true })
  emit('task-changed')
}

/** 录一小段 → 用它重新配置选中的节点（动作 = 录到的完整一段）。 */
async function recordForTarget(target) {
  try {
    const name = 'rec_' + Date.now()
    await api.recordStart(name, null, true)   // keep_replay：录完保持录制产物形态
    set({ recording: true, recTarget: target })
    recBanner.classList.remove('hidden')
    pollRecord()
    toast(`录一段给「${target.label}」！录完整段会变成它的动作`)
  } catch (e) {
    toast(e.message, 'err')
  }
}

/** 录制结束后：把这段录制应用回目标节点。 */
async function applyRecordingToTarget(target, sourceRel) {
  try {
    const res = await api.applyRecording(state.taskName, target.id, sourceRel)
    await refreshTree()
    await loadTask(state.taskName)
    toast(`已用这段录制重新配置「${target.label}」✔（${res.steps} 个子动作）`)
    return res
  } catch (e) {
    toast(e.message, 'err')
  } finally {
    try { await api.taskDelete(sourceRel) } catch { /* 忽略 */ }
    await refreshTree()
  }
}

// ---------------------------------------------------------------- 节点事件

on('node-edit', async (nodeId) => {
  const task = state.task
  if (!task) return
  set({ sel: { kind: 'node', name: nodeId } })
  renderTaskbar()
  const body = buildNodeForm(task, nodeId)
  await openDialog({
    title: `编辑节点 · ${(task.nodes[nodeId] || {}).name || nodeId}`,
    body, okText: '完成',
  })
  emit('task-changed')
  scheduleSave()
})

on('pick-condition-template', ({ node, item }) => {
  set({ pickCond: { node, item } })
  toast('现在用「📷 抓屏」或「🖼 导入图片」给这个条件项配模板')
})

on('node-select', (nodeId) => {
  set({ sel: { kind: 'node', name: nodeId } })
  emit('task-changed')
})

on('node-add', () => {
  const task = state.task
  if (!task) return
  const nodes = task.nodes || (task.nodes = {})
  let id = 'n1'
  let i = Object.keys(nodes).length + 1
  while (nodes[id]) id = 'n' + (++i)
  nodes[id] = {
    name: `节点${Object.keys(nodes).length + 1}`,
    action: { type: 'click', x: 0, y: 0 },
    next: [],
  }
  if (!(task.entry || []).length) task.entry = [id]
  set({ dirty: true, sel: { kind: 'node', name: id } })
  emit('task-changed')
  emit('autosave')
})

on('node-delete', async (nodeId) => {
  const task = state.task
  if (!task || !task.nodes?.[nodeId]) return
  const name = task.nodes[nodeId].name || nodeId
  if (!(await confirmAsk(`删除节点「${name}」？`))) return
  delete task.nodes[nodeId]
  task.entry = (task.entry || []).filter((n) => n !== nodeId)
  Object.values(task.nodes).forEach((n) => {
    n.next = (n.next || []).filter((x) => x !== nodeId)
  })
  set({ dirty: true, sel: null })
  emit('task-changed')
  emit('autosave')
})

on('node-move', ({ id, dir }) => {
  const task = state.task
  const order = nodeOrder(task)
  const i = order.indexOf(id)
  const j = i + dir
  if (i < 0 || j < 0 || j >= order.length) return
  // 重排入口链：把节点在链上的位置前后调换
  const ids = order.slice()
  ;[ids[i], ids[j]] = [ids[j], ids[i]]
  relink(task, ids)
  set({ dirty: true })
  emit('task-changed')
})

/** 按给定顺序重排节点链（next 依次串起来）。 */
function relink(task, ids) {
  const nodes = task.nodes || {}
  ids.forEach((nid, i) => {
    nodes[nid].next = i + 1 < ids.length ? [ids[i + 1]] : []
  })
}

// ---------------------------------------------------------------- 任务事件

on('new-task', newTask)
on('start-record', startRecord)
on('autosave', () => scheduleSave())

async function newTask() {
  const body = h('div')
  body.appendChild(h('div', { class: 'hint', style: 'margin-bottom:6px', text: '任务名（中文/英文/数字都行）' }))
  const nameInput = h('input', { type: 'text', value: '我的任务', autocomplete: 'off' })
  body.appendChild(nameInput)
  body.appendChild(h('div', {
    class: 'hint', style: 'margin-top:10px',
    text: '新任务 = 一张空的节点表。之后往里填节点：手写、拖框裁模板、导入图片，或者直接录一段。',
  }))

  const ok = await openDialog({ title: '新建任务', body, okText: '创建' })
  if (!ok) return
  const name = (nameInput.value || '').trim()
  if (!name) return toast('任务名不能为空', 'warn')
  try {
    const res = await api.taskNew(name)
    await refreshTree()
    await loadTask(res.path)
    setView('editor')
    toast('已创建 ✔ 现在往里加节点吧')
  } catch (e) {
    toast(e.message, 'err')
  }
}

// ---- 录制（任务级：追加节点） ----

async function startRecord() {
  try {
    let target = state.taskName
    let created = false
    if (!target) {
      const name = await askText('录制到哪个新任务？', '我的任务')
      if (!name) return
      const res = await api.taskNew(name)
      target = res.path
      created = true
      await refreshTree()
    }
    await api.recordStart('rec_' + Date.now(), target)
    set({ recording: true })
    recBanner.classList.remove('hidden')
    pollRecord()
    toast(created
      ? '录制开始！去目标窗口操作，结束后会追加进这个新任务'
      : `录制开始！结束后自动追加进「${state.task?.name || '当前任务'}」`)
  } catch (e) {
    toast(e.message, 'err')
  }
}

function pollRecord() {
  clearTimeout(recTimer)
  recTimer = setTimeout(async () => {
    if (!state.recording) return
    try {
      const s = await api.recordStatus()
      if (!s.recording) {
        set({ recording: false })
        recBanner.classList.add('hidden')
        return
      }
      document.getElementById('rec-time').textContent = fmtTime(s.elapsed)
      document.getElementById('rec-count').textContent = s.events
      document.getElementById('rec-clicks').textContent = s.clicks
      pollRecord()
    } catch { pollRecord() }
  }, 500)
}

function fmtTime(sec) {
  const m = Math.floor(sec / 60)
  const s = Math.floor(sec % 60)
  return `${m}:${String(s).padStart(2, '0')}`
}

async function stopRecord() {
  try {
    const res = await api.recordStop()
    const target = state.recTarget
    set({ recording: false, recTarget: null })
    recBanner.classList.add('hidden')
    await refreshTree()
    if (!res.task) return

    if (target) {
      await applyRecordingToTarget(target, res.task)
      return
    }
    await loadTask(res.task)
    const t = state.task
    const n = Object.keys(t?.nodes || {}).length
    toast(`录制完成 ✔ 已追加进「${t?.name || res.task}」，现在共 ${n} 个节点`)
  } catch (e) {
    toast(e.message, 'err')
  }
}

// ---- 追加 / 转换：都是往节点表里填料，可反复来 ----

on('append-from-recording', appendFromRecording)
on('append-to-other', appendToOther)

/** 从另一个任务里挑，把它的节点追加到当前任务末尾。 */
async function appendFromRecording() {
  const task = state.task
  if (!task) return toast('先选一个任务', 'warn')
  const sources = state.tasks.filter((t) => t.path !== state.taskName)
  if (!sources.length) return toast('没有别的任务可以追加进来', 'warn')

  const body = h('div')
  body.appendChild(h('div', {
    class: 'hint', style: 'margin-bottom:8px',
    text: `把哪个任务的节点追加到「${task.name || ''}」末尾？`,
  }))
  const sel = h('select')
  for (const s of sources) {
    sel.appendChild(h('option', { value: s.path, text: `${s.name}（${s.count || 0} 个节点）` }))
  }
  body.appendChild(sel)

  const ok = await openDialog({ title: '从其它任务追加', body, okText: '追加' })
  if (!ok) return
  try {
    const res = await api.append(task.name, sel.value)
    await refreshTree()
    await loadTask(task.name)
    toast(`已追加 ${res.added} 个节点 ✔`)
  } catch (e) {
    toast(e.message, 'err')
  }
}

/** 把当前任务的内容追加进另一个任务。 */
async function appendToOther() {
  const task = state.task
  if (!task) return
  const targets = state.tasks.filter((t) => t.path !== state.taskName)
  if (!targets.length) return toast('没有别的任务可以追加进去', 'warn')

  const body = h('div')
  body.appendChild(h('div', {
    class: 'hint', style: 'margin-bottom:8px',
    text: `把「${task.name}」的节点追加进哪个任务？`,
  }))
  const sel = h('select')
  for (const t of targets) {
    sel.appendChild(h('option', { value: t.path, text: t.name }))
  }
  body.appendChild(sel)

  const ok = await openDialog({ title: '追加到其它任务', body, okText: '追加' })
  if (!ok) return
  try {
    const res = await api.append(sel.value, state.taskName)
    await refreshTree()
    toast(`已追加 ${res.added} 个节点到「${sel.value.split('/').pop()}」✔`)
  } catch (e) {
    toast(e.message, 'err')
  }
}

// ---------------------------------------------------------------- 顶栏按钮

document.getElementById('btn-new')?.addEventListener('click', () => emit('new-task'))
document.getElementById('btn-new-2')?.addEventListener('click', () => emit('new-task'))
document.getElementById('btn-record-2')?.addEventListener('click', () => emit('start-record'))
document.getElementById('btn-record')?.addEventListener('click', () => {
  if (state.recording) stopRecord()
  else emit('start-record')
})
document.getElementById('btn-rec-stop')?.addEventListener('click', stopRecord)
document.getElementById('btn-append')?.addEventListener('click', () => emit('append-from-recording'))
document.getElementById('btn-shot')?.addEventListener('click', () => pickSource('shot'))
document.getElementById('btn-import')?.addEventListener('click', () => pickSource('import'))
document.getElementById('btn-rec-node')?.addEventListener('click', () => pickSource('record'))
document.getElementById('btn-save')?.addEventListener('click', () => saveTask(false))
document.getElementById('btn-live')?.addEventListener('click', async () => {
  await captureForTarget(null)
})

document.getElementById('btn-delete')?.addEventListener('click', async () => {
  if (!state.taskName) return
  if (!(await confirmAsk(`删除任务 ${state.taskName}？（模板和截图不会删除）`))) return
  try {
    await api.taskDelete(state.taskName)
    set({ task: null, taskName: null, sel: null })
    await refreshTree()
    if (state.tasks.length) await loadTask(state.tasks[0].path)
    else renderAll()
    toast('已删除')
  } catch (e) {
    toast(e.message, 'err')
  }
})

document.getElementById('btn-validate')?.addEventListener('click', async () => {
  if (!state.task) return
  await saveTask(true)
  const res = await api.validate(state.taskName, state.task)
  const errs = res.problems || []
  const warns = res.warnings || []
  if (!errs.length && !warns.length) return toast('校验通过 ✔')
  toast([...errs.map((p) => '✗ ' + p), ...warns.map((w) => '⚠ ' + w)].join(' / '), errs.length ? 'err' : 'warn')
})

async function runTask() {
  if (!state.taskName) return toast('没有任务', 'warn')
  await saveTask(true)
  try {
    const res = await api.run(state.taskName)
    runId = res.id
    runSince = 0
    logBox.textContent = ''
    document.getElementById('btn-stop').disabled = false
    document.getElementById('btn-stop-2').disabled = false
    setStatus('运行中…（F12 急停 / F11 暂停）')
    setView('run')
    poll()
  } catch (e) {
    toast(e.message, 'err')
  }
}

document.getElementById('btn-run')?.addEventListener('click', runTask)
document.getElementById('btn-run-2')?.addEventListener('click', runTask)

async function stopRun() {
  if (!runId) return
  await api.runStop(runId)
}

document.getElementById('btn-stop')?.addEventListener('click', stopRun)
document.getElementById('btn-stop-2')?.addEventListener('click', stopRun)

picker.addEventListener('change', () => {
  if (picker.value) loadTask(picker.value)
})

on('task-changed', () => {
  renderAll()
  scheduleSave()
})

// 改值（文字/数字）时的轻量刷新：只更新表格和状态条，
// 正在输入的那个输入框不重建，焦点不丢。
on('task-live', () => {
  renderFlowTable()
  renderTaskbar()
  scheduleSave()
})

// ---------------------------------------------------------------- 运行轮询

function poll() {
  clearTimeout(runTimer)
  runTimer = setTimeout(async () => {
    if (!runId) return
    const res = await api.runStatus(runId, runSince)
    if (res.lines && res.lines.length) {
      logBox.textContent += res.lines.join('\n') + '\n'
      logBox.scrollTop = logBox.scrollHeight
      runSince += res.lines.length
    }
    if (res.state === 'running') return poll()
    document.getElementById('btn-stop').disabled = true
    document.getElementById('btn-stop-2').disabled = true
    const okRun = res.state === 'finished'
    setStatus(okRun ? '运行完成 ✔' : '运行失败 ✗', okRun ? 'run-ok' : 'run-err')
    toast(okRun ? '任务完成 ✔' : '任务失败，看日志定位', okRun ? 'ok' : 'err')
  }, 700)
}

// ---------------------------------------------------------------- 启动

function draw() {
  setHits([]); setRegions([])
}

;(async () => {
  try {
    await refreshTree()
    if (state.tasks.length) await loadTask(state.tasks[0].path)
    else renderAll()
    setView(location.hash.slice(1) || 'overview')
  } catch (e) {
    toast('后端连接失败：' + e.message, 'err')
  }
})()
