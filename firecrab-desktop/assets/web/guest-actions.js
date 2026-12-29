import { kernelButton } from './kernels.js'
import { act, announce, attr, button, copy, dialog, element, failure, iconButton, newSandbox, request,
  samePage, state, text, words } from './app.js'
import { podbagMark } from './icons.js'
import { openTerminal } from './terminal.js'

export function t(key, fields = {}) {
  return words.text[key].replace(/\{(\w+)\}/g, (all, name) => fields[name] ?? all)
}

export function size(bytes) {
  if (bytes == null) return ''
  const index = Math.min(4, Math.floor(Math.log10(Math.max(bytes, 1)) / 3))
  const formatter = new Intl.NumberFormat(words.lang, {
    style: 'unit', unit: ['byte', 'kilobyte', 'megabyte', 'gigabyte', 'terabyte'][index],
    maximumFractionDigits: 1,
  })
  const value = bytes / 1000 ** index
  if (words.lang !== 'ko') return formatter.format(value)
  return formatter.formatToParts(value).map(part => (part.type === 'unit' ? ' ' : '') + part.value).join('')
}

export function twoLines() {
  const name = element('bdi')
  const detail = element('small')
  const node = element('span', 'guest-name', name, detail)
  node.update = (title, description = '') => {
    text(name, title)
    text(detail, description)
    node.title = [title, description].filter(Boolean).join('\n')
  }
  return node
}

export function toggle(label, show, run) {
  let pressed
  const node = button(element('i'), (byKey, control, clicks) => {
    if (clicks < 2 && (byKey || pressed === control.getAttribute('aria-checked'))) run()
  }, 'guest-toggle')
  node.addEventListener('pointerdown', () => { pressed = node.getAttribute('aria-checked') })
  attr(node, 'role', 'switch')
  attr(node, 'aria-label', label)
  node.title = label
  if (show) node.append(label)
  return node
}

export function panel(node, kind, create) {
  if (node.firstChild?.kind !== kind) {
    const next = create()
    next.kind = kind
    node.replaceChildren(next)
  }
  return node.firstChild
}

export function info(line, value) {
  text(line, value || '')
  line.title = value || ''
}

export function named(label, value) {
  return element('label', 'field', element('span', '', t(label)), value)
}

// What a program printed stays folded under its one sentence.
function details(lines) {
  if (!lines?.length) return []
  return [element('details', 'guest-details', element('summary', '', t('word.details')),
    element('pre', '', lines.join('\n')))]
}

export function issue(vm, entry) {
  const node = element('div', 'guest-issue')
  attr(node, 'role', 'alert')
  node.append(element('p', '', entry.text), ...details(entry.details), iconButton('close', words.CLOSE, () =>
    task(vm, { kind: 'dismiss', id: entry.id })))
  return node
}

// The state cell opens the same details and remedies as a page notice.
export function rowIssue(vm, normal, describe = issue) {
  const more = element('div', 'guest-row-error')
  const show = button(t('cell.failed'), () => {
    more.hidden = !more.hidden
    attr(show, 'aria-expanded', !more.hidden)
  }, 'row-state row-failed')
  let current
  function update(entry) {
    show.issueId = entry?.id
    normal.hidden = Boolean(entry)
    show.hidden = !entry
    if (!entry || entry.id !== current) {
      more.hidden = true
      attr(show, 'aria-expanded', false)
      current = entry?.id
      more.replaceChildren()
      if (entry) {
        show.title = entry.text
        attr(show, 'aria-label', entry.text)
        more.append(describe(vm, entry))
      }
    }
  }
  return { show, more, update }
}

export function events(vm) {
  return state.inside?.events.filter(e => e.vm === vm) ?? []
}

export function busy(vm, name) {
  return events(vm).find(e => e.busyName === name && e.type === 'busy')
}

// A reply can arrive before or after the matching state revision. Only the tab
// that requested a change can act on the question or open the returned address.
const waiting = new Map()
let asking = null
let checking = null

function dismissCheck(vm, id) {
  waiting.delete(id)
  // A revision may have retired the event before its request returned.
  return request('action', { action: 'guest', vm, task: { kind: 'cancel', id } }).catch(() => {})
}

export function checkingPackages(entry) {
  return entry != null && entry.id === checking?.id
}

export function cancelCheck() {
  const previous = checking
  checking = null
  if (previous?.id != null) return dismissCheck(previous.vm, previous.id)
}

document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && checking && !document.querySelector('dialog[open]')) cancelCheck()
}, true)

export async function task(vm, command, done) {
  const here = ['terminal', 'launch'].includes(command.kind) ? samePage() : null
  let check
  if (['install', 'shelf', 'uninstall', 'upgrade', 'prepareWindows', 'repair'].includes(command.kind)) {
    const prior = cancelCheck()
    check = checking = { vm }
    if (prior) await prior
    if (checking !== check) return
  }
  let answer
  try {
    answer = await request('action', { action: 'guest', vm, task: command })
  } catch (error) {
    if (check && checking !== check) return
    if (check) checking = null
    failure(error.status === 503 ? words.busy : words.changed)
    return
  }
  if (check) {
    if (checking !== check) {
      if (answer?.id != null) await dismissCheck(vm, answer.id)
      return
    }
    check.id = answer?.id
  }
  if (answer?.terminal && here?.()) {
    const target = answer.terminal
    if (target.container) target.outside = () => task(vm, { kind: 'terminalWindow', name: target.container })
    openTerminal(target)
  }
  if (answer?.id != null) {
    waiting.set(answer.id, { vm, done, here, ticket: command.ticket, file: command.file })
    hear()
  }
  return answer
}

function forget(id) {
  if (checking?.id === id) checking = null
  waiting.delete(id)
}

export function hear() {
  const changes = state?.inside?.events ?? []
  for (const [id, job] of waiting) {
    if (!state.vms?.some(v => v.id === job.vm)) {
      forget(id)
      continue
    }
    const entry = changes.find(e => e.id === id && e.vm === job.vm)
    if (!entry && id <= state.inside?.serial) {
      forget(id)
      job.done?.({})
      continue
    }
    if (!entry || entry.type === 'busy') continue
    if (entry.type === 'plan') {
      if (entry.ticket === job.ticket || asking || document.querySelector('dialog[open]')) continue
      forget(id)
      confirm(entry, job)
      continue
    }
    forget(id)
    if (entry.installed) announce(entry.notice)
    if (entry.type === 'terminal' && job.here?.()) openTerminal({ vm: job.vm, id: entry.terminal })
    if (entry.type === 'address') {
      if (entry.browser && /^http:\/\/127\.0\.0\.1:\d+$/.test(entry.address)) {
        window.open(entry.address, '_blank', 'noopener')
      } else if (!entry.browser) copy(entry.address, null, true)
    }
    job.done?.(entry)
  }
}

document.addEventListener('close', () => setTimeout(hear, 0), true)

function list(title, items) {
  const rows = element('ul', 'guest-changes')
  for (const item of items) {
    const name = [item.kind, item.name || item.id, item.version].filter(Boolean).join(' ')
    rows.append(element('li', '', element('bdi', '', name), element('span', '', size(item.bytes))))
  }
  return element('div', '', element('b', '', title), rows)
}

export function installDetails(view) {
  const details = element('div', 'guest-plan')
  const items = list => element('ul', 'guest-changes',
    ...list.map(name => element('li', '', element('bdi', '', name))))
  for (const line of (view.summary || '').split('\n')) {
    if (line) details.append(element('p', view.short ? 'problem' : '', line))
  }
  if (view.short) details.append(element('p', 'problem', view.short))
  if (view.gone.length) {
    details.append(element('div', 'guest-removals', element('b', '', view.removed), items(view.gone)))
  }
  if (view.extra.length) {
    details.append(element('details', '', element('summary', '', view.more), items(view.extra)))
  }
  return details
}

function confirm(plan, job) {
  const { vm, id, ticket, data, packages, goes } = plan
  const details = plan.install ? installDetails(plan.install) : element('div', 'guest-plan')
  const title = state.vms.find(v => v.id === vm).name
  if (!plan.setup && !plan.install) details.append(element('p', 'path', [title, plan.deleting || plan.name.startsWith('@') ? '' : plan.name].filter(Boolean).join(' · ')))
  if (plan.changed) {
    details.append(element('p', 'problem', t(packages ? 'apps_changed' : 'guest.podbag_changed')))
  }
  if (plan.text) for (const line of plan.text.split('\n')) details.append(element('p', '', line))
  if (plan.comes?.length) details.append(list(t('containers.comes'), plan.comes))
  if (plan.kept?.length) details.append(list(t('containers.reuse'), plan.kept))
  if (plan.rebuild?.length) details.append(list(t('containers.rebuild'), plan.rebuild))
  if (!plan.install && packages?.length) details.append(list(t('apps.added'), packages))
  if (!plan.install && goes?.length) details.append(list(t('apps.removed'), goes))
  if (job.file) details.append(element('p', 'path', job.file))
  function amount(key, bytes) {
    if (!plan.install && bytes != null) details.append(element('p', '', t(key, { size: size(bytes) })))
  }
  amount('containers.download', plan.download)
  if (plan.bytes > 0) amount('containers.freed', plan.bytes)
  if (plan.disk < 0) amount('containers.freed', -plan.disk)
  if (plan.disk > 0) amount('apps.space', plan.disk)
  amount('cimages.free', plan.free)
  if (plan.losesData || data != null) {
    details.append(element('p', '', t(plan.losesData ? 'guest.loses_data' : 'containers.keeps_data')))
  }

  let committed = false
  if (data != null) {
    const check = element('input')
    check.type = 'checkbox'
    check.checked = data
    check.addEventListener('change', () => {
      committed = true
      details.closest('dialog').close()
      task(vm, { kind: 'data', id, ticket, on: check.checked }, job.done)
    })
    details.append(element('label', 'check', check, t('containers.also_data')))
  }
  asking = id
  const valid = () => events(vm).some(e => e.id === id && e.ticket === ticket)
  const danger = plan.deleting || (goes?.length && !plan.comes?.length) || plan.losesData
  dialog(false, danger ? 'delete guest-question' : 'guest-question', plan.title,
    [details], plan.confirm, node => {
      if (committed || plan.install?.short || !valid()) return
      committed = true
      node.close()
      task(vm, { kind: 'go', id, ticket }, job.done)
    }, ok => {
      ok.disabled = Boolean(plan.install?.short)
      if (!valid()) details.closest('dialog')?.close()
    })
  if (plan.setup) details.closest('dialog').querySelector('h2').prepend(podbagMark(28))
  details.closest('dialog').addEventListener('close', () => {
    asking = null
    if (!committed && valid()) task(vm, { kind: 'cancel', id })
  })
}

export function unavailable(vm, change) {
  const line = element('div', 'guest-unavailable')
  if (!change || change.state === 'reading') {
    line.classList.add('guest-reading')
    attr(line, 'aria-label', words.LOADING)
    line.append(element('i'), element('i'), element('i'))
    return line
  }
  const { action } = change
  const doing = busy(vm.id, action === 'prepareWindows' ? 'app:@packages' : '@engine')
  const pending = action === 'new' && vm.kernel?.containerPending
  const kernel = pending || (action === 'new' && vm.kernel?.containers)
  line.append(element('p', '', doing?.text || (kernel ? t('kernels.need') : change.text)))
  if (doing) return line
  line.append(...details(change.details))
  if (action === 'start') {
    const start = button(words.TURN_ON, (_, control) => act('start', { vm: vm.id }, control), 'button')
    start.disabled = !vm.can.start
    line.append(start)
  } else if (action === 'new') {
    if (change.detail) line.append(element('small', 'muted', change.detail))
    if (pending) line.append(element('small', 'muted', pending))
    else line.append(kernel ? kernelButton(t('kernels.update'), () => ({ kind:'offer', id:vm.id })) : button(words.NEW, byKey => newSandbox(byKey), 'button'))
  } else if (action === 'prepare' || action === 'prepareWindows') {
    line.append(button(change.button ?? t('guest.prepare'), () => task(vm.id, { kind: action }), 'button'))
  } else if (change.text === t('apps.repair_needed')) {
    line.append(button(t('guest.repair'), () => task(vm.id, { kind: 'repair' }), 'button'))
  } else if (action === 'retry' || change.state === 'failed') {
    line.append(button(words.TRY_AGAIN, () => task(vm.id, { kind: 'refresh' }), 'button'))
  }
  return line
}
