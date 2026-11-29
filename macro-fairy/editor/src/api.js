// 与 Python 后端的一层薄封装
const BASE = '/api'

async function req(path, opts = {}) {
  const res = await fetch(BASE + path, {
    headers: { 'Content-Type': 'application/json' },
    ...opts,
  })
  const data = await res.json().catch(() => ({}))
  if (!res.ok) {
    const detail = data.problems && data.problems.length
      ? data.problems.join('；')
      : (data.error || `请求失败 ${res.status}`)
    throw new Error(detail)
  }
  return data
}

export const api = {
  health: () => req('/health'),
  tree: () => req('/tree'),

  loadTask: (name) => req(`/task?name=${encodeURIComponent(name)}`),
  saveTask: (name, task) =>
    req(`/task?name=${encodeURIComponent(name)}`, {
      method: 'PUT',
      body: JSON.stringify(task),
    }),
  validate: (name, task) =>
    req('/validate', { method: 'POST', body: JSON.stringify({ name, task }) }),
  taskNew: (name) =>
    req('/task/new', { method: 'POST', body: JSON.stringify({ name }) }),
  taskDelete: (name) =>
    req('/task/delete', { method: 'POST', body: JSON.stringify({ name }) }),

  draft: (task) => req('/draft', { method: 'POST', body: JSON.stringify({ task }) }),

  // 把另一个任务的节点追加进来
  append: (task, source) =>
    req('/append', { method: 'POST', body: JSON.stringify({ task, source }) }),

  // 取材：导入图片 / 用一段录制重新配置某个节点
  asset: (name, dataB64, task) =>
    req('/asset', { method: 'POST', body: JSON.stringify({ name, data: dataB64, task }) }),
  applyRecording: (task, node, source) =>
    req('/apply-recording', { method: 'POST', body: JSON.stringify({ task, node, source }) }),

  crop: (payload) => req('/crop', { method: 'POST', body: JSON.stringify(payload) }),
  match: (payload) => req('/match', { method: 'POST', body: JSON.stringify(payload) }),
  live: (outputIdx) =>
    req('/screen', { method: 'POST', body: JSON.stringify({ output_idx: outputIdx ?? null }) }),

  run: (task) => req('/run', { method: 'POST', body: JSON.stringify({ task }) }),
  runStatus: (id, since) => req(`/run/status?id=${id}&since=${since}`),
  runStop: (id) => req('/run/stop', { method: 'POST', body: JSON.stringify({ id }) }),

  recordStart: (name, appendTo, keepReplay) =>
    req('/record/start', { method: 'POST',
      body: JSON.stringify({
        name, append_to: appendTo || null, keep_replay: !!keepReplay,
      }) }),
  recordStop: () => req('/record/stop', { method: 'POST', body: '{}' }),
  recordStatus: () => req('/record/status'),

  imageUrl: (path) => `${BASE}/image?path=${encodeURIComponent(path)}`,
}
