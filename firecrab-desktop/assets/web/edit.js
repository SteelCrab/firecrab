import { validName } from './sandbox.js'
import { act, attr, button, dialog, element, enabled, input, state, svg, text, visible, words } from './app.js'

const fields = ['cpu', 'ram', 'diskGb']

const paths = [
  'M4.5 5.5h7l8 8-6 6-9-9zM8.4 9.300h.01',
  '',
  'M7 7h10v10H7zM10.500 10.500h3v3h-3zM9.500 7V4M14.500 7V4M9.500 20v-3M14.500 20v-3M7 9.500H4M7 14.500H4M20 9.500h-3M20 14.500h-3',
  'M3.500 7.500h17V15h-17zM7.500 10v2.500M12 10v2.500M16.500 10v2.500M6 15v2.500M10 15v2.500M14 15v2.500M18 15v2.500',
  'M5 7c0-1.400 3.100-2.500 7-2.500s7 1.100 7 2.500-3.100 2.500-7 2.500S5 8.400 5 7zM5 7v10c0 1.400 3.100 2.500 7 2.500s7-1.100 7-2.500V7M5 12c0 1.400 3.100 2.500 7 2.500s7-1.100 7-2.500',
]

function drawing(i) {
  const picture = svg('svg', { width: 16, height: 16, viewBox: '0 0 24 24', 'aria-hidden': true })
  if (i === 1) {
    picture.classList.add('logo')
    picture.append(svg('path', { d: words.logos.linux.outline }))
  } else picture.append(svg('path', { d: paths[i], 'stroke-width': 1.5 }))
  return picture
}

export function controlWidth() {
  const ctx = document.createElement('canvas').getContext('2d')
  if (!ctx) return '72px'
  ctx.font = '500 12.5px ' + getComputedStyle(document.body).fontFamily
  const keys = ['edit.save', 'edit.open', 'net.remove', 'word.copy', 'word.open', 'folder.connect', 'apps.add', 'conflict.resolve']
  const widths = keys.map(key => Math.ceil(ctx.measureText(words.text[key]).width) + 12)
  return Math.max(72, ...widths) + 'px'
}

function options(field, change) {
  const row = element('div', 'edit-options')
  row.setAttribute('role', 'radiogroup')
  const buttons = [0, 1, 2, 3].map(index => {
    const node = button('', () => change(field, Number(node.value)))
    attr(node, 'role', 'radio')
    row.append(node)
    node.onkeydown = event => {
      const step = { ArrowLeft: -1, ArrowRight: 1, ArrowDown: 1, ArrowUp: -1 }[event.key]
      if (!step) return
      event.preventDefault()
      event.stopPropagation()
      for (let n = 1; n <= 4; n++) {
        const other = buttons[(index + step * n + 4) % 4]
        if (other.disabled) continue
        change(field, Number(other.value))
        other.focus()
        return
      }
    }
    return node
  })
  row.focusValue = () => buttons.find(node => node.tabIndex === 0)?.focus()
  row.update = (label, current, values) => {
    attr(row, 'aria-label', label)
    values.forEach(({ value, reason }, i) => {
      const node = buttons[i]
      node.value = value
      text(node, String(field === 'ram' ? value / 1024 : value))
      node.title = reason ? words.text[reason] : ''
      attr(node, 'aria-checked', value === current)
      node.tabIndex = value === current ? 0 : -1
      node.disabled = !!reason
    })
  }
  return row
}

export function card(more, start, stop, terminal, logo, shell, log) {
  const t = key => words.text[key]
  let current, draft
  const facts = element('dl', 'card-facts')
  const about = element('div', 'card-top', logo, facts)
  const message = element('p')
  attr(message, 'role', 'status')
  const name = input('')
  name.dir = 'ltr'
  attr(name, 'aria-label', words.NAME)
  name.oninput = () => change('name', name.value.trim())
  const rows = Array.from({ length: 5 }, (_, i) => {
    const label = element('span')
    const key = element('dt', '', drawing(i), label)
    const value = element('bdi')
    const cell = element('dd', '', value)
    const field = fields[i - 2]
    const control = i === 0 ? name : field ? options(field, change) : null
    if (control) cell.append(control)
    if (field && field !== 'cpu') cell.append(element('span', 'size-unit', t('unit.gb').replace('{count}', '').trim()))
    facts.append(key, cell)
    return { label, value, control, field }
  })
  const undo = button(t('edit.undo'), (_, control, clicks) => {
    if (clicks < 2) act('undoEdit', { vm: current.id }, control)
  }, 'edit-undo')
  const open = button(t('edit.open'), (_, node, clicks) => {
    if (clicks > 1) return
    draft = { ...current.edit.draft }
    name.value = draft.name
    section.update(current)
    if (current.edit.stack) rows[2].control.focusValue()
    else {
      name.focus()
      name.select()
    }
    act('editLimits')
  }, 'button')
  const restart = button(t('containers.restart'), (byKey, control, clicks) => {
    if (clicks > 1) return
    const vm = current
    const send = confirmed => act('restartEdit', { vm: vm.id, confirmed }, control)
    if (!vm.edit.confirm) return send(false)
    const ready = () => current.id === vm.id && current.edit.pending && current.edit.ready
    dialog(byKey, 'restart', t('containers.restart'), [element('p', '', vm.edit.confirm)], t('containers.restart'), node => {
      node.close()
      if (ready()) send(true)
    }, ready)
  }, 'button')
  const cancel = button(t('word.cancel'), close, 'button')
  const save = button(t('edit.save'), async (_, node, clicks) => {
    if (clicks > 1) return
    const form = draft
    const answer = await act('saveEdit', { draft: form }, save)
    if (answer !== undefined && form === draft) close()
  }, 'button strong')
  const bar = element('div', 'prompt', message, shell, log, undo, open, start, stop, restart, terminal, cancel, save)
  const section = element('section', 'screen sandbox-card', more, about, bar)
  function close() {
    draft = null
    section.update(current)
    open.focus()
  }
  function change(key, value) {
    draft[key] = value
    section.show(current)
  }
  section.onkeydown = event => {
    if (!draft) return
    if (event.key === 'Escape') close()
    else if (event.target === name && event.key === 'Enter') save.click()
    else return
    event.preventDefault()
    event.stopPropagation()
  }
  section.show = vm => {
    if (draft && draft.id !== vm.id) draft = null
    current = vm
    const edit = vm.edit
    const editing = section.editing = !!draft
    attr(section, 'aria-label', vm.name)
    section.classList.toggle('editing', editing)
    const data = [[words.NAME, vm.name], ...vm.facts]
    rows.forEach(({ label, control, value, field }, i) => {
      const [key, actual] = data[i]
      const pending = !!field && edit.now[i - 2] !== edit.draft[field]
      text(label, key)
      text(value, pending ? edit.wish[i - 2] : actual)
      value.classList.toggle('pending', pending)
      const locked = edit.stack && (i === 0 || field === 'diskGb')
      value.title = locked ? edit.stack : actual
      if (control) {
        const editable = editing && !locked
        visible(value, !editable)
        visible(control, editable)
        if (editable && field) control.update(key, draft[field], edit.options[i - 2])
      }
    })
    const renamed = editing && draft.name !== draft.opened.name
    const taken = renamed && state.vms.some(other => other.id !== vm.id && other.name === draft.name)
    const problem = !renamed ? '' : taken ? words.taken : validName(draft.name) ? '' : words.invalid
    attr(name, 'aria-invalid', !!problem)
    visible(cancel, editing)
    visible(save, editing)
    visible(open, !editing && !vm.moving && !vm.progress)
    visible(undo, !editing && edit.pending && !vm.busy)
    visible(restart, !editing && edit.pending && !vm.moving && !vm.progress)
    text(restart, vm.off ? t('edit.save') : t('containers.restart'))
    enabled(open, edit.ready)
    enabled(restart, edit.ready)
    const blocked = editing && edit.stack && (renamed || draft.diskGb !== draft.opened.diskGb)
    enabled(save, editing && edit.ready && !problem && !blocked && (renamed || fields.some(k => draft[k] !== draft.opened[k])))
    const progress = vm.progress || vm.moving ? [vm.progress ?? vm.state, vm.step].filter(Boolean).join(' · ') : ''
    const note = editing ? problem : progress || edit.error || edit.working || (edit.pending ? t('edit.pending') : vm.running ? '' : vm.state)
    visible(message, !vm.prompt || editing || !!note)
    message.classList.toggle('pending', !editing && edit.pending && !edit.error && !edit.working)
    message.classList.toggle('failed', !!(editing ? problem : edit.error))
    text(message, note)
    message.title = note
  }
  return section
}
