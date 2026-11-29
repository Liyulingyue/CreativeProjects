// 极简状态容器：一份数据 + 订阅者
const listeners = new Map()

export const state = {
  tasks: [],      // [{path, name, size}]
  assets: [],     // [{path, name, width, height}]
  shots: [],      // [{path, name, width, height}]
  taskName: null, // 当前任务相对路径
  task: null,     // 当前任务 JSON
  dirty: false,
  sel: null,      // {kind:'node', name} | {kind:'event', index} | null
  image: null,    // {path, img, w, h}
  hits: [],       // 模板匹配命中框
  regions: [],    // 叠加显示的 region 框
  dragMode: 'template', // 'template' = 拖框裁模板；'point' = 拖框配点击坐标
  recording: false,
  recTarget: null,   // 录制要配置的目标 {kind:'step'|'node', ...}
  pickCond: null,    // 正在给某个条件项配模板 {step, item}
}

export function on(event, fn) {
  if (!listeners.has(event)) listeners.set(event, new Set())
  listeners.get(event).add(fn)
  return () => listeners.get(event).delete(fn)
}

export function emit(event, payload) {
  ;(listeners.get(event) || []).forEach((fn) => fn(payload))
  if (event !== 'change') emit('change', payload)
}

export function set(patch) {
  Object.assign(state, patch)
  emit('change', patch)
}
