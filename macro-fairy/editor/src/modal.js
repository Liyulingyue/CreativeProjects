// 页面内模态框：askText(输入) / confirmAsk(确认) / openDialog(富内容表单)。
// 替代浏览器原生 prompt/confirm——不阻塞页面事件循环，自动化也友好。
const modal = document.getElementById('modal')
const modalInput = document.getElementById('modal-input')
const modalTitle = document.getElementById('modal-title')
const modalOk = document.getElementById('modal-ok')
const modalCancel = document.getElementById('modal-cancel')
const modalNote = document.getElementById('modal-note')

const dialog = document.getElementById('dialog')
const dialogTitle = document.getElementById('dialog-title')
const dialogBody = document.getElementById('dialog-body')
const dialogOk = document.getElementById('dialog-ok')
const dialogCancel = document.getElementById('dialog-cancel')

function open({ title, withInput, defaultValue, note }) {
  return new Promise((resolve) => {
    modalTitle.textContent = title
    modalInput.style.display = withInput ? '' : 'none'
    modalInput.value = defaultValue || ''
    modalNote.textContent = note || ''
    modalNote.style.display = note ? '' : 'none'
    modal.classList.remove('hidden')
    if (withInput) { modalInput.focus(); modalInput.select() }
    else modalOk.focus()

    const cleanup = () => {
      modalOk.removeEventListener('click', onOk)
      modalCancel.removeEventListener('click', onCancel)
      modal.removeEventListener('keydown', onKey, true)
      modalInput.removeEventListener('keydown', onKey)
      modal.classList.add('hidden')
    }
    const finish = (val) => { cleanup(); resolve(val) }
    const onOk = () => finish(withInput ? (modalInput.value.trim() || null) : true)
    const onCancel = () => finish(withInput ? null : false)
    function onKey(e) {
      if (e.key === 'Enter') onOk()
      else if (e.key === 'Escape') onCancel()
    }
    modalOk.addEventListener('click', onOk)
    modalCancel.addEventListener('click', onCancel)
    modalInput.addEventListener('keydown', onKey)
    modal.addEventListener('keydown', onKey, true)
  })
}

export const askText = (title, defaultValue = '', note = '') =>
  open({ title, withInput: true, defaultValue, note })

export const confirmAsk = (title, note = '') =>
  open({ title, withInput: false, note })

/**
 * 富内容对话框：body 是一个 DOM 节点（步骤编辑表单等）。
 * 返回 Promise<boolean>：点了「确定」为 true，取消/关闭为 false。
 */
export function openDialog({ title, body, okText = '确定', cancelText = '取消' }) {
  return new Promise((resolve) => {
    dialogTitle.textContent = title
    dialogBody.innerHTML = ''
    if (body) dialogBody.appendChild(body)
    dialogOk.textContent = okText
    dialogCancel.textContent = cancelText
    dialog.classList.remove('hidden')
    dialogOk.focus()

    const cleanup = () => {
      dialogOk.removeEventListener('click', onOk)
      dialogCancel.removeEventListener('click', onCancel)
      dialog.removeEventListener('keydown', onKey, true)
      dialog.classList.add('hidden')
      dialogBody.innerHTML = ''
    }
    const finish = (val) => { cleanup(); resolve(val) }
    const onOk = () => finish(true)
    const onCancel = () => finish(false)
    function onKey(e) {
      if (e.key === 'Enter' && e.target.tagName !== 'TEXTAREA') onOk()
      else if (e.key === 'Escape') onCancel()
    }
    dialogOk.addEventListener('click', onOk)
    dialogCancel.addEventListener('click', onCancel)
    dialog.addEventListener('keydown', onKey, true)
  })
}
