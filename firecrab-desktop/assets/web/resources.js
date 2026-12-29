import { act, attr, button, copyButton, element, failure, request, state, text, visible, words } from './app.js'
import { demonstration } from './film.js'
import { sizeFields } from './numbers.js'

export function resourcePage(detail, path, current) {
  const heading = detail.firstChild
  const film = demonstration(path, heading)
  const t = key => words.text[key]
  const row = (title, control) => element('div', 'number-row', element('span', '', t(title)), control)
  const editor = sizeFields(change, true)
  const shared = element('p', 'muted', t('sizes.shared'))
  const modes = element('div', 'network-modes')
  const network = row('option.service resorce:--network.label', modes)
  const devices = element('select')
  attr(devices, 'aria-label', t('option.--interface.label'))
  const device = row('option.--interface.label', devices)
  const note = element('span')
  attr(note, 'role', 'status')
  const save = button(t('sizes.save'), () => submit(false), 'button')
  const apply = button('', () => submit(true), 'button strong')
  const actions = element('div', 'resource-actions', note, save, apply)
  const toggle = button('', (_, node) => act('commandLine', { open: !state.commandLine }, node), 'line-toggle')
  const typed = element('p')
  typed.dir = 'ltr'
  const line = element('div', 'screen typed preview', typed, copyButton(words.COPY, () => typed.textContent))
  const issue = element('p', 'problem')
  attr(issue, 'role', 'alert')
  const retry = button(t('word.try_again'), () => read(true), 'button')
  const readError = element('div', 'read-error', element('p', 'problem', t('sizes.failed')), retry)
  const form = element('section', 'resource-page', row('sandbox.size', editor.group),
    ...editor.fields.map((f,i) => row(['field.cpu','field.memory','field.disk'][i], f.row)),
    shared, network, device, actions, issue, toggle, line)
  detail.append(film.node, readError, form)
  let data, draft, preview, requestId = 0, submitted, timer, revision = state.around
  let sending = false, keep = false, failed = false, refreshing = false
  let values = {}, invalid = false, dirty = false, previewApply = false
  const active = () => state.runs[path]
  const busy = () => sending || active()?.running || active()?.waiting || data?.applying
  devices.onchange = () => { draft.device = devices.value; change() }
  for (const event of ['focus','pointerenter']) apply.addEventListener(event, () => { previewApply = true; drawLine() })
  for (const event of ['blur','pointerleave']) apply.addEventListener(event, () => { previewApply = false; drawLine() })

  function drawLine() {
    text(toggle, t(state.commandLine ? 'command.hide_line' : 'command.show_line'))
    attr(toggle, 'aria-expanded', state.commandLine)
    visible(line, state.commandLine)
    text(typed, (previewApply || !dirty && data?.pending ? preview?.restart : preview?.line) || '')
  }

  function install(next) {
    data = next
    if (!draft || !keep) {
      draft = { ...data.network }
      editor.reset(data.rules, data.values)
    }
    modes.replaceChildren(...data.modes.map(mode => button(t('sizes.' + mode), () => {
      draft.mode = mode
      if (mode === 'bridged' && !data.devices.includes(draft.device)) draft.device = data.devices[0] || ''
      change()
    }, 'button')))
    devices.replaceChildren(...data.devices.map(value => new Option(value, value)))
  }

  function draw() {
    visible(readError, failed)
    visible(form, !failed)
    const locked = !!busy() || !data || refreshing
    const nums = editor.update(data?.rules, '', locked)
    visible(shared, data?.shared)
    visible(network, data?.modes.length)
    visible(device, draft?.mode === 'bridged' && data?.devices.length)
    visible(toggle, data && !failed)
    if (data) {
      for (const [i, node] of [...modes.children].entries()) {
        attr(node, 'aria-pressed', data.modes[i] === draft.mode)
        node.disabled = locked
      }
      devices.value = draft.device
      devices.disabled = locked
      invalid = nums.includes(null)
      values = {}
      ;['--cpu','--ram','--disk'].forEach((flag,i) => {
        if (nums[i] != null && nums[i] !== data.values[i]) values[flag] = String(nums[i])
      })
      if (draft.mode !== data.network.mode) values['--network'] = draft.mode
      if (draft.mode === 'bridged' && (draft.device !== data.network.device || values['--network'])) {
        values['--interface'] = draft.device
        invalid ||= !data.devices.includes(draft.device)
      }
      dirty = Object.keys(values).length > 0
    }
    save.disabled = locked || invalid || !dirty
    apply.disabled = locked || invalid || !(dirty || data?.pending)
    for (const node of [save, apply]) {
      node.title = node.disabled && !locked ? t(invalid ? 'sizes.invalid' : 'sizes.unchanged') : ''
      visible(node, !busy())
    }
    text(apply, t(!dirty && data?.pending ? 'containers.restart' : 'sizes.apply'))
    const message = busy() ? t(data?.applying || active()?.running ? 'sizes.applying' : 'edit.saving')
      : dirty && !invalid && preview?.stops || (data?.pending ? t('sizes.pending') : dirty && !invalid ? t('edit.pending') : '')
    note.classList.toggle('warn', !busy() && !!preview?.stops && dirty && !invalid)
    text(note, message)
    const error = !busy() && (data?.error || (active()?.failed && (active().issue?.text || active().status)))
    visible(issue, error)
    text(issue, error || '')
    drawLine()
  }

  function change() {
    keep = true
    draw()
    read(false)
  }

  async function read(load) {
    const id = ++requestId
    clearTimeout(timer)
    timer = undefined
    if (load && failed) { failed = false; draw() }
    try {
      const answer = await request('form', { path, load, values })
      if (!current() || id !== requestId) return
      preview = answer
      if (answer.read) {
        failed = !answer.resource && !busy()
        refreshing = false
        if (data?.applying && answer.resource && !answer.resource.applying) act('editLimits')
        if (answer.resource && (!data || !keep || JSON.stringify(data) !== JSON.stringify(answer.resource))) install(answer.resource)
      }
      draw()
      if (!answer.read) timer = setTimeout(() => read(false), 400)
      else if (busy()) timer = setTimeout(() => read(true), 900)
    } catch {
      if (id !== requestId || !current()) return
      if (busy()) {
        timer = setTimeout(() => read(true), 900)
        return
      }
      failed = true
      draw()
    }
  }

  async function submit(restart) {
    if ((restart ? apply : save).disabled || busy()) return
    const args = { ...values }
    if (restart) args['--apply'] = 'true'
    sending = true
    keep = true
    draw()
    try {
      const result = await request('run', {path, values:args})
      submitted = result.id
    } catch (error) {
      failure(error)
    } finally {
      sending = false
      if (current()) update()
    }
  }

  function update() {
    const run = active()
    if (submitted && run?.id === submitted && !run.running && !run.waiting) {
      submitted = null
      keep = !!run.failed
      refreshing = true
      if (!keep) values = {}
      read(true)
    } else if (revision !== state.around) {
      revision = state.around
      read(false)
    } else if (busy() && !timer) read(true)
    draw()
  }
  draw()
  read(true)
  return {
    heading, path, get values() { return values }, update, run: () => submit(false),
    refresh: () => read(true), showing: name => path === name,
    dispose() { ++requestId; clearTimeout(timer); film.dispose() },
  }
}
