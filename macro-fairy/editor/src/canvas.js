// 画面面板：显示截图、拖框选区、叠加模板命中框
import { api } from './api.js'
import { state, set, emit } from './state.js'

const canvas = document.getElementById('canvas')
const wrap = document.getElementById('canvas-wrap')
const empty = document.getElementById('canvas-empty')
const ctx = canvas.getContext('2d')

let drag = null      // {x0,y0,x1,y1} 画布坐标
let onPick = null    // {onBox(rect), onClick(x,y)} 图像坐标回调

export function initCanvas({ onBox, onClick }) {
  onPick = { onBox, onClick }

  canvas.addEventListener('mousedown', (e) => {
    if (!state.image) return
    const p = canvasPos(e)
    drag = { x0: p.x, y0: p.y, x1: p.x, y1: p.y }
    draw()
  })

  window.addEventListener('mousemove', (e) => {
    if (!drag) return
    const p = canvasPos(e)
    drag.x1 = p.x
    drag.y1 = p.y
    draw()
  })

  window.addEventListener('mouseup', () => {
    if (!drag) return
    const d = drag
    drag = null
    const scale = state.image ? state.image.img.naturalWidth / canvas.width : 1
    const rect = [
      Math.round(Math.min(d.x0, d.x1) * scale),
      Math.round(Math.min(d.y0, d.y1) * scale),
      Math.round(Math.max(d.x0, d.x1) * scale),
      Math.round(Math.max(d.y0, d.y1) * scale),
    ]
    draw()
    if (rect[2] - rect[0] < 4 || rect[3] - rect[1] < 4) {
      // 几乎没拖动 = 单击：flow 编排里「点一下放一个点击步骤」
      const x = Math.round(((d.x0 + d.x1) / 2) * scale)
      const y = Math.round(((d.y0 + d.y1) / 2) * scale)
      if (onPick && onPick.onClick) onPick.onClick(x, y)
      return
    }
    if (onPick && onPick.onBox) onPick.onBox(rect)
  })
}

function canvasPos(e) {
  const r = canvas.getBoundingClientRect()
  return { x: e.clientX - r.left, y: e.clientY - r.top }
}

/** 显示图片。origin = 该截图对应输出的全局原点（抓屏时由后端给出），
 *  flow 里「点一下放步骤」要把帧内坐标换算成全局坐标。 */
export function showImage(path, origin = [0, 0]) {
  const img = new Image()
  img.onload = () => {
    set({ image: { path, img, w: img.naturalWidth, h: img.naturalHeight, origin } })
    empty.style.display = 'none'
    fit()
    draw()
  }
  img.onerror = () => {
    empty.style.display = 'block'
    empty.textContent = `图片加载失败：${path}`
  }
  img.src = api.imageUrl(path)
}

function fit() {
  if (!state.image) return
  const maxW = wrap.clientWidth - 16
  const maxH = wrap.clientHeight - 16
  const scale = Math.min(maxW / state.image.w, maxH / state.image.h, 1)
  canvas.width = Math.round(state.image.w * scale)
  canvas.height = Math.round(state.image.h * scale)
  canvas.style.width = canvas.width + 'px'
  canvas.style.height = canvas.height + 'px'
}

export function draw() {
  ctx.clearRect(0, 0, canvas.width, canvas.height)
  if (!state.image) {
    canvas.style.display = 'none'   // 没图时不留一块白板
    return
  }
  canvas.style.display = ''
  ctx.drawImage(state.image.img, 0, 0, canvas.width, canvas.height)

  const sx = canvas.width / state.image.w
  const sy = canvas.height / state.image.h

  // 识别区域（半透明黄框）
  ctx.lineWidth = 2
  ctx.strokeStyle = 'rgba(235,196,106,.9)'
  ctx.setLineDash([6, 4])
  for (const r of state.regions) {
    ctx.strokeRect(r[0] * sx, r[1] * sy, (r[2] - r[0]) * sx, (r[3] - r[1]) * sy)
  }
  ctx.setLineDash([])

  // 模板命中框（绿框 + 置信度）
  for (const h of state.hits) {
    const [l, t, r, b] = h.rect
    ctx.strokeStyle = 'rgba(126,214,143,.95)'
    ctx.strokeRect(l * sx, t * sy, (r - l) * sx, (b - t) * sy)
    ctx.fillStyle = 'rgba(126,214,143,.95)'
    ctx.font = '12px ui-monospace, monospace'
    ctx.fillText(h.confidence.toFixed(3), l * sx + 2, t * sy - 4)
  }

  // 当前拖拽框
  if (drag) {
    ctx.strokeStyle = '#61afef'
    ctx.lineWidth = 2
    const x = Math.min(drag.x0, drag.x1)
    const y = Math.min(drag.y0, drag.y1)
    ctx.strokeRect(x, y, Math.abs(drag.x1 - drag.x0), Math.abs(drag.y1 - drag.y0))
  } else if (state.dragMode === 'place' && state.image) {
    // flow「放步骤」模式：整幅画面高亮提示可点击
    ctx.strokeStyle = 'rgba(97,175,239,.35)'
    ctx.lineWidth = 2
    ctx.setLineDash([8, 6])
    ctx.strokeRect(1, 1, canvas.width - 2, canvas.height - 2)
    ctx.setLineDash([])
  }
}

export function setHits(hits) {
  set({ hits: hits || [] })
  draw()
}

export function setRegions(regions) {
  set({ regions: regions || [] })
  draw()
}

export function currentImagePath() {
  return state.image ? state.image.path : null
}

window.addEventListener('resize', () => {
  fit()
  draw()
})
