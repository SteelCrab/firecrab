import { bootLog, act, attr, button, copy, deleteSandbox, editResources, element, input, menuButton, state, stopSandbox, svg, text, words } from './app.js'
import { choose } from './icons.js'
import { validName } from './sandbox.js'

const marks = {
  terminal: 'M5 7l5 5-5 5M13 17h6',
  start: 'M12 3v9M6.5 6.5a8 8 0 1 0 11 0',
  stop: 'M12 3v9M6.5 6.5a8 8 0 1 0 11 0',
  log: 'M6 3h12v18H6zM9 8h6M9 12h6M9 16h4',
  restart: 'M20 11a8 8 0 1 0-2.3 6M20 5v6h-6',
  rename: 'M4 20l1-4L16 5l3 3L8 19z',
  icon: 'M4 4h16v16H4zM8 9h2M5 18l5-5 3 3 3-3 3 3',
  resources: 'M7 7h10v10H7zM10 3v4M14 3v4M10 17v4M14 17v4M3 10h4M3 14h4M17 10h4M17 14h4',
  copy: 'M8 8h12v12H8zM16 8V4H4v12h4',
  delete: 'M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13M10 11v5M14 11v5',
}

export function entries(vm) {
  if (!vm) return []
  return vm.menu.map(({name, key, enabled, separate}) => {
    const drawing = svg('svg', { width: 16, height: 16, viewBox: '0 0 24 24', 'stroke-width': 1.7, 'aria-hidden': true })
    drawing.append(svg('path', { d: marks[name] }))
    const mark = element('span', 'control-' + name, drawing)
    return { id: name, label: words.text[key], run: byKey => run(name, vm, byKey), disabled: !enabled, separate, mark }
  })
}

function run(name, vm, byKey) {
  const id = vm.id
  const row = [...document.querySelectorAll('.vm-row, .tab')].find(n => n.key === id && n.getClientRects().length)
  if (!row && (name === 'rename' || name === 'icon')) return
  switch (name) {
    case 'rename': return rename(row, vm)
    case 'icon': return choose(row, vm)
    case 'resources': return editResources(id)
    case 'copy': return copy(state.ssh.vms.find(s => s.id === id).command)
    case 'delete': return deleteSandbox(vm, byKey)
    case 'log': return bootLog(id)
    case 'restart': return act('restartSandbox', { vm: id })
    case 'stop': if (vm.stopQuestion) return stopSandbox(vm, byKey)
  }
  return act(name, { vm: id })
}

export function flip(vm, byKey, clicks) {
  if (!vm.switch.enabled || clicks > 1) return
  if (vm.switch.on && vm.stopQuestion) return stopSandbox(vm, byKey)
  return act(vm.switch.on ? 'stop' : 'start', { vm: vm.id })
}

export function attachMenu(row, id, tab = false) {
  const vm = () => state.vms.find(v => v.id === id)
  const more = menuButton(false, () => entries(vm()), undefined, true)
  if (!tab) row.append(more)
  const opener = tab ? row : more.firstChild
  row.updateMenu = name => {
    const label = words.text['controls.menu'].replace('{name}',name)
    if (!tab) {
      attr(opener, 'aria-label', label)
      opener.title = label
    }
    attr(opener, 'aria-haspopup', 'menu')
  }
  let timer, start, held = false
  const cancel = () => { clearTimeout(timer); start = null }
  const show = point => {
    cancel()
    if (row.isConnected) more.context(opener, point)
  }
  row.addEventListener('mousedown', e => {
    if (e.button === 2 || e.ctrlKey && e.button === 0) e.preventDefault()
  })
  row.addEventListener('contextmenu', e => {
    e.preventDefault()
    if (!held) show(e.clientX || e.clientY ? { x:e.clientX, y:e.clientY } : null)
  })
  row.addEventListener('keydown', e => {
    if (e.key !== 'ContextMenu' && !(e.shiftKey && e.key === 'F10')) return
    e.preventDefault()
    show(null)
  })
  row.addEventListener('pointerdown', e => {
    cancel()
    held = false
    if (e.pointerType !== 'touch') return
    start = { x:e.clientX, y:e.clientY }
    timer = setTimeout(() => { held = true; show(start) }, 500)
  })
  row.addEventListener('pointermove', e => {
    if (start && Math.hypot(start.x-e.clientX, start.y-e.clientY) > 8) cancel()
  })
  for (const type of ['pointerup','pointercancel','pointerleave']) row.addEventListener(type, cancel)
  row.addEventListener('click', e => {
    if (held && e.detail) { e.stopImmediatePropagation(); e.preventDefault(); held = false }
  }, true)
}

let editing
export function refreshRename() {
  editing?.position()
}

function rename(row, vm) {
  editing?.close()
  const ids = state.vms.map(v => v.id)
  const field = input(vm.name)
  const alert = element('div', 'problem')
  const box = element('div', 'row-rename', field, alert)
  attr(field, 'aria-label', words.text['controls.rename'])
  attr(alert, 'role', 'alert')
  field.dir = 'ltr'
  const name = row.querySelector('.side-label, span')
  function close(focus) {
    if (editing?.close !== close) return
    editing = null
    window.removeEventListener('scroll', position, true)
    window.removeEventListener('resize', position)
    row.classList.remove('renaming')
    box.remove()
    if (focus) (row.querySelector('button') ?? row).focus({ preventScroll:true })
  }
  function position() {
    if (!row.getClientRects().length || state.vms?.length !== ids.length ||
        ids.some((id, i) => id !== state.vms[i].id) ||
        state.vms.find(s => s.id === vm.id)?.name !== vm.name) return close()
    const at = name.getBoundingClientRect()
    const rect = row.getBoundingClientRect()
    box.style.top = rect.top + (rect.height - 26) / 2 + 'px'
    box.style.left = Math.max(4, words.dir === 'rtl' ? rect.left+5 : at.left-6) + 'px'
    box.style.width = Math.max(64, words.dir === 'rtl' ? at.right-rect.left : rect.right-at.left) + 'px'
  }
  function save(focus) {
    if (editing?.close !== close) return
    const name = field.value.trim()
    if (vm.name === name) return close(focus)
    const message = !validName(name) ? words.invalid : state.vms.some(v => v.name === name) ? words.taken : ''
    text(alert, message)
    attr(field, 'aria-invalid', Boolean(message))
    if (message) {
      field.focus({preventScroll:true})
      return
    }
    close(focus)
    act('rename', { vm:vm.id, ids, original:vm.name, name })
  }
  field.oninput = () => { text(alert, ''); attr(field, 'aria-invalid', false) }
  field.onblur = () => save(false)
  field.onkeydown = e => {
    if (e.isComposing || !['Escape','Enter'].includes(e.key)) return
    e.preventDefault()
    e.stopPropagation()
    if (e.key === 'Escape') close(true)
    else save(true)
  }
  row.classList.add('renaming')
  document.body.append(box)
  editing = { close, position }
  window.addEventListener('scroll', position, true)
  window.addEventListener('resize', position)
  position()
  field.focus({preventScroll:true})
  field.select()
}
