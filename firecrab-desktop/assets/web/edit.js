import { kernelCard, kernelIcon } from './kernels.js'
import { usageDetail } from './usage.js'
import { sizeFields } from './numbers.js'
import { validName } from './sandbox.js'
import { act, attr, button, element, enabled, input, state, svg, text, visible, words } from './app.js'

const fields = ['cpu', 'ram', 'diskGb']

const paths = [
  'M4.5 5.5h7l8 8-6 6-9-9zM8.4 9.300h.01',
  '',
  'M7 7h10v10H7zM10.500 10.500h3v3h-3zM9.500 7V4M14.500 7V4M9.500 20v-3M14.500 20v-3M7 9.500H4M7 14.500H4M20 9.500h-3M20 14.500h-3',
  'M3.500 7.500h17V15h-17zM7.500 10v2.500M12 10v2.500M16.500 10v2.500M6 15v2.500M10 15v2.500M14 15v2.500M18 15v2.500',
  'M5 7c0-1.400 3.100-2.500 7-2.500s7 1.100 7 2.500-3.100 2.500-7 2.500S5 8.400 5 7zM5 7v10c0 1.400 3.100 2.500 7 2.500s7-1.100 7-2.500V7M5 12c0 1.400 3.100 2.500 7 2.500s7-1.100 7-2.500',
  kernelIcon,
]

function drawing(i) {
  const picture = svg('svg', { width: 16, height: 16, viewBox: '0 0 24 24', 'aria-hidden': true })
  if (i === 1) {
    picture.classList.add('logo')
    picture.append(svg('path', { d: words.logos.linux.outline }))
  } else picture.append(svg('path', { d: paths[i], 'stroke-width': 1.5 }))
  return picture
}

export function controlWidth(keys = ['edit.save', 'edit.open', 'net.remove', 'word.copy', 'word.open', 'folder.connect', 'apps.add', 'conflict.resolve'], padding = 12) {
  const ctx = document.createElement('canvas').getContext('2d')
  if (!ctx) return '72px'
  ctx.font = '500 12.5px ' + getComputedStyle(document.body).fontFamily
  const widths = keys.map(key => Math.ceil(ctx.measureText(words.text[key]).width) + padding)
  return Math.max(72, ...widths) + 'px'
}

export function card(more, terminal, logo, shell, log) {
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
  const numbers = sizeFields(() => section.show(current))
  const rows = Array.from({ length: 5 }, (_, i) => {
    const label = element('span')
    const key = element('dt', '', drawing(i), label)
    const value = element('bdi')
    const cell = element('dd', '', value)
    const field = fields[i - 2]
    const control = i === 0 ? name : i === 1 ? numbers.group : numbers.fields[i - 2].row
    const detail = field && element('div', 'usage-detail')
    if (control) cell.append(control)
    if (detail) cell.append(detail)
    facts.append(key, cell)
    return { label, value, control, field, detail }
  })
  const undo = button(t('edit.undo'), (_, control, clicks) => {
    if (clicks < 2) act('undoEdit', { vm: current.id }, control)
  }, 'edit-undo')
  const open = button(t('edit.open'), (_, node, clicks) => {
    if (clicks < 2) section.openEdit(false)
  }, 'button')
  const restart = button(t('containers.restart'), (_, control, clicks) => {
    if (clicks > 1) return
    act('restartEdit', { vm: current.id }, control)
  }, 'button')
  const cancel = button(t('word.cancel'), close, 'button')
  const save = button(t('edit.save'), async (_, node, clicks) => {
    if (clicks > 1) return
    const form = draft
    const answer = await act('saveEdit', { draft: form }, save)
    if (answer !== undefined && form === draft) close()
  }, 'button strong')
  const bar = element('div', 'prompt', message, shell, log, undo, open, restart, terminal, cancel, save)
  const kernel = kernelCard(facts, drawing(5), terminal)
  const section = element('section', 'screen sandbox-card', more, about, kernel.foot, bar)
  function startEditing() {
    draft = { ...current.edit.draft }
    name.value = draft.name
    numbers.reset(current.edit.rules, fields.map(k => draft[k]))
  }
  section.openEdit = (cpu = true) => {
    if (!current.edit.ready) return
    if (!draft) startEditing()
    section.update(current)
    const target = cpu || current.edit.stack ? numbers.fields[0].field : name
    target.focus()
    target.select()
    act('editLimits')
  }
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
    else if (event.key === 'Enter' && event.target?.tagName !== 'BUTTON' && !save.disabled) save.click()
    else return
    event.preventDefault()
    event.stopPropagation()
  }
  section.show = vm => {
    if (draft && draft.id !== vm.id) draft = null
    const edit = vm.edit
    const refused = !draft && edit.ready && edit.memoryError && current?.id === vm.id &&
      (current.edit.memoryError !== edit.memoryError || !current.edit.ready)
    current = vm
    if (refused) startEditing()
    const editing = section.editing = !!draft
    kernel.show(vm, editing)
    visible(bar, editing || !(vm.kernel?.foot?.accept || vm.kernel?.foot?.meter))
    attr(section, 'aria-label', vm.name)
    section.classList.toggle('editing', editing)
    const data = [[words.NAME, vm.name], ...vm.facts]
    const memoryError = editing && numbers.fields[1].value() === draft.opened.ram && edit.memoryError
    let valid = !memoryError
    if (editing) {
      const values = numbers.update(edit.rules, memoryError)
      valid &&= values.every(n => n != null)
      fields.forEach((key, i) => { draft[key] = values[i] })
    }
    rows.forEach(({ label, control, value, field, detail }, i) => {
      if (detail) {
        visible(detail, !editing)
        if (!editing && (state.usage || detail.updateUsage)) usageDetail(detail, state.usage?.vms[vm.id]?.[i - 2], i === 2)
      }
      const [key, actual] = data[i]
      const pending = !!field && edit.now[i - 2] !== edit.draft[field]
      text(label, editing && i === 1 ? t('sandbox.size') : key)
      text(value, pending ? edit.wish[i - 2] : actual)
      value.classList.toggle('pending', pending)
      const locked = edit.stack && (i === 0 || field === 'diskGb')
      value.title = locked ? edit.stack : actual
      if (control) {
        const editable = editing && !locked
        visible(value, !editable)
        visible(control, editable)

      }
    })
    const renamed = editing && draft.name !== draft.opened.name
    const taken = renamed && state.vms.some(other => other.id !== vm.id && other.name === draft.name)
    const problem = !renamed ? '' : taken ? words.taken : validName(draft.name) ? '' : words.invalid
    attr(name, 'aria-invalid', !!problem)
    visible(cancel, editing)
    visible(save, editing)
    visible(open, !editing)
    visible(undo, !editing && edit.pending && !vm.busy)
    visible(restart, !editing && edit.pending && !vm.moving && !vm.progress)
    text(restart, vm.off ? t('edit.save') : t('containers.restart'))
    enabled(open, edit.ready)
    enabled(restart, edit.ready)
    const blocked = editing && edit.stack && (renamed || draft.diskGb !== draft.opened.diskGb)
    const dirty = editing && (renamed || fields.some(k => draft[k] !== draft.opened[k]))
    enabled(save, dirty && valid && edit.ready && !problem && !blocked)
    save.title = !dirty ? t('sizes.unchanged') : save.disabled ? problem || t('sizes.invalid') : ''
    const note = editing ? problem || (dirty && valid && vm.running ? t('edit.pending') : '') : edit.error || edit.working || (edit.pending ? t('edit.pending') : '')
    visible(message, !vm.prompt || editing || !!note)
    message.classList.toggle('pending', !editing && edit.pending && !edit.error && !edit.working)
    message.classList.toggle('failed', !!(editing ? problem : edit.error))
    text(message, note)
    message.title = note
    if (refused) {
      numbers.fields[1].field.focus()
      numbers.fields[1].field.select()
    }
  }
  return section
}
