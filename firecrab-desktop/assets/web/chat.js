import { attr, button, element, icon, iconButton, mark, move, rows, state, svg, text, visible, words } from './app.js'
import { action, label, modelMark, providerMark } from './ai.js'
import { message, question, updateMessage } from './chat-prose.js'
import { stepIcon, stepDetail } from './work.js'
import { chatContainer } from './sidebar.js'

export { question }

const drafts = new Map()

function draftText(key) {
  try { return sessionStorage.getItem('draft:' + key) ?? '' } catch { return '' }
}

function saveDraft(key, text) {
  try {
    if (text) sessionStorage.setItem('draft:' + key, text)
    else sessionStorage.removeItem('draft:' + key)
  } catch {}
}

function sign(d, size = 14) {
  const node = svg('svg', { width: size, height: size, viewBox: '0 0 24 24', 'aria-hidden': true })
  node.append(svg('path', { d, 'stroke-width': 1.7 }))
  return node
}

function chip(content, title, run) {
  const node = button(content, run, 'chat-chip')
  node.title = title
  attr(node, 'aria-label', title)
  return node
}

export function showPicker(anchor, popup) {
  attr(anchor, 'aria-expanded', true)
  popup.popover = 'auto'
  popup.addEventListener('keydown', event => {
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      popup.hidePopover()
      anchor.focus({ preventScroll: true })
      return
    }
    if (popup.moveModel?.(event)) return
    const choices = Array.from(popup.querySelectorAll('button:enabled')).filter(b => !b.closest('[hidden]'))
    const next = move(event, choices, 'ArrowUp', 'ArrowDown')
    if (next) next.focus()
  })
  popup.addEventListener('toggle', () => {
    if (popup.matches(':popover-open')) return
    attr(anchor, 'aria-expanded', false)
    popup.remove()
    if (document.activeElement === document.body) anchor.focus({ preventScroll: true })
  })
  popup.showPopover()
  const rect = anchor.getBoundingClientRect()
  const left = anchor.matches(':dir(rtl)') ? rect.right - popup.offsetWidth : rect.left
  popup.style.left = Math.max(8, Math.min(left, innerWidth - popup.offsetWidth - 8)) + 'px'
  if (rect.top >= popup.offsetHeight + 12 || rect.top >= innerHeight - rect.bottom) {
    popup.style.maxHeight = Math.max(60, rect.top - 12) + 'px'
    popup.style.bottom = innerHeight - rect.top + 5 + 'px'
  } else {
    popup.style.maxHeight = Math.max(60, innerHeight - rect.bottom - 12) + 'px'
    popup.style.top = rect.bottom + 5 + 'px'
  }
  popup.tabIndex = -1
  if (popup.focusModel?.()) return
  const first = popup.querySelector('button[aria-pressed=true]:enabled') ?? popup.querySelector('button:enabled')
  const focus = first ?? popup
  focus.focus({ preventScroll: true })
}

function models(context, vm, draft, update) {
  const node = element('div', 'chat-models')
  attr(node, 'role', 'dialog')
  attr(node, 'aria-label', label('ai.agent'))
  const search = element('input', 'model-search')
  search.type = 'search'
  search.placeholder = label('word.find')
  attr(search, 'aria-label', search.placeholder)
  const list = element('div', 'model-viewport')
  const content = element('div')
  const busy = element('div', 'chat-note', label('ai.model.busy'))
  const levels = element('div', 'chat-efforts')
  attr(levels, 'role', 'group')
  attr(levels, 'aria-label', label('ai.effort'))
  const levelRow = element('div', 'model-levels', levels)
  const expanded = new Set()
  const add = button(element('span', '', label('ai.add_provider')), () => {
    node.hidePopover()
    context.setup(vm.id, null)
  }, 'chat-model-row')
  add.prepend(icon('plus'))
  list.append(content)
  node.append(search, busy, list, add)
  let head, shown, groups, items, selected, model, effort
  const height = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--row-height'))

  async function choose(provider, id, level) {
    node.hidePopover()
    if (head?.provider === provider) {
      if (!head.running) await action({ op: 'selectModel', chat: head.id, model: id, effort: level })
      return
    }
    action({ op: 'previewModel', vm: vm.id, provider, model: id })
    const choice = { provider, model: id, effort: level }
    if (head) {
      const next = JSON.stringify([vm.id, null])
      const target = drafts.get(next) ?? { text: draftText(next) }
      target.text = [target.text, draft.text].filter(Boolean).join('\n\n')
      drafts.set(next, Object.assign(target, choice))
      saveDraft(next, target.text)
      draft.text = ''
      saveDraft(JSON.stringify([vm.id, head.id]), '')
      context.selectProvider(provider, vm.id)
      context.newChat(vm.id)
    } else {
      Object.assign(draft, choice)
      context.selectProvider(provider, vm.id)
      update()
    }
  }

  function row({ group, item, more, retry, efforts }) {
    if (efforts) return levelRow
    if (retry) {
      const option = button(element('span', '', group.modelsFailed), () =>
        action({ op: 'refreshModels', vm: vm.id, provider: group.provider }), 'chat-model-row retry')
      option.append(element('b', '', label('word.try_again')))
      option.title = group.modelsFailed
      return option
    }
    if (more) return button(element('span', '', label('window.show_all')), () => {
      expanded.add(group.provider)
      filter()
      node.focusModel()
    }, 'chat-model-row')
    if (!item) {
      const duplicate = groups.some(a => a !== group && a.id === group.id)
      const name = duplicate ? group.name + ' · ' + (group.email || group.number) : group.name
      const heading = element('strong', 'chat-model-row', providerMark(group.mark, 14), element('span', '', name))
      heading.title = name
      return heading
    }
    const active = group.provider === selected && (model ? item.id === model : item.standard)
    const display = active && item.standard ? label('ai.default') + ' · ' + item.name : item.name
    const option = button(element('span', '', display),
      () => choose(group.provider, item.id, active ? effort : null), 'chat-model-row')
    option.append(icon('check', 14))
    attr(option, 'aria-pressed', active)
    if (head && head.provider !== group.provider) option.title = label('ai.opens_new')
    else {
      option.title = item.name
      if (head?.running) option.disabled = true
    }
    return option
  }

  let first, last
  function draw(force = false) {
    const start = Math.max(0, Math.floor(list.scrollTop / height) - 2)
    const end = start + Math.ceil((list.clientHeight || 340) / height) + 4
    if (!force && start === first && end === last) return
    first = start
    last = end
    const active = document.activeElement?.modelIndex
    const visible = items.slice(first, last).map((item, offset) => {
      const el = row(item)
      el.modelIndex = first + offset
      return el
    })
    content.style.paddingTop = first * height + 'px'
    content.style.paddingBottom = Math.max(0, items.length - last) * height + 'px'
    content.replaceChildren(...visible)
    if (active != null) visible[active - first]?.focus({ preventScroll: true })
  }

  function selectable(entry) {
    return entry.more || entry.retry || (entry.item && !(head?.running && head.provider === entry.group.provider))
  }

  function reveal(index) {
    if (index < 0) return false
    const y = index * height
    const view = list.clientHeight || 340
    if (y < list.scrollTop) list.scrollTop = y
    if (y + height > list.scrollTop + view) list.scrollTop = y + height - view
    draw()
    content.children[index - first]?.focus({ preventScroll: true })
    return true
  }

  node.focusModel = () => {
    const current = items.findIndex(entry => entry.item && entry.group.provider === selected &&
      entry.item.id === model && selectable(entry))
    return reveal(current < 0 ? items.findIndex(selectable) : current)
  }

  node.moveModel = event => {
    const { key, target } = event
    if (target === search && !['ArrowUp', 'ArrowDown'].includes(key)) return true
    if (target !== search && target.modelIndex == null) return false
    if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(key)) return false
    const step = key === 'ArrowUp' || key === 'End' ? -1 : 1
    let index = key === 'Home' || key === 'End' || target === search
      ? (step < 0 ? items.length - 1 : 0)
      : target.modelIndex + step
    while (items[index] && !selectable(items[index])) index += step
    if (!items[index]) return false
    event.preventDefault()
    return reveal(index)
  }

  function filter() {
    const query = search.value.toLowerCase().trim()
    items = []
    for (const group of groups) {
      if (group.modelsFailed && group.name.toLowerCase().includes(query)) {
        items.push({ group }, { group, retry: true })
        continue
      }
      const matches = group.models.filter(m => [group.name, group.email, m.id, m.name]
        .some(s => s?.toLowerCase().includes(query)))
      if (!matches.length) continue
      items.push({ group })
      const limit = query || expanded.has(group.provider) ? matches.length : 8
      const visible = matches.slice(0, limit)
      if (matches.length > limit && group.provider === selected) {
        const chosen = matches.find(item => item.id === model)
        if (chosen && !visible.includes(chosen)) visible[limit - 1] = chosen
      }
      for (const item of visible) {
        items.push({ group, item })
        if (group.provider === selected && item.id === model && item.efforts?.length) items.push({ group, efforts: true })
      }
      if (matches.length > limit) items.push({ group, more: true })
    }
    draw(true)
  }

  list.addEventListener('scroll', () => draw())
  search.addEventListener('input', () => { list.scrollTop = 0; filter() })
  node.refresh = chat => {
    head = chat
    selected = head?.provider ?? context.provider(vm.id)
    groups = (state.ai.vms[vm.id]?.agents ?? []).filter(a => !a.rejected && (a.models?.length || a.modelsFailed))
    const choices = groups.find(a => a.provider === selected)?.models ?? []
    const current = choices.find(m => m.id === (head ? head.model : draft.model)) ?? choices.find(m => m.standard)
    model = current?.id
    effort = head ? head.effort : draft.effort
    const next = JSON.stringify([selected, groups.map(a => [a.provider, a.models, a.modelsFailed]), model, effort, head?.running])
    if (next === shown) return
    shown = next
    search.hidden = groups.reduce((count, a) => count + a.models.length, 0) <= 8
    busy.hidden = !head?.running
    levels.replaceChildren()
    for (const value of current?.efforts ?? []) {
      const option = button(value, () => choose(selected, model, value === effort ? null : value))
      option.disabled = Boolean(head?.running)
      attr(option, 'aria-pressed', value === effort)
      levels.append(option)
    }
    filter()
  }
  return node
}

export function composer(context) {
  let vm, head, draft, key, menu, pressed, sending = false, composing = false
  const field = element('textarea')
  field.autocomplete = 'off'
  field.rows = 2
  field.dir = 'auto'
  field.placeholder = label('ai.chat_prompt')
  attr(field, 'aria-label', field.placeholder)
  const permissions = chip(sign('M12 2 3.5 6v6c0 5 4 8 8.5 10 4.5-2 8.5-5 8.5-10V6zM8 12l3 3 5-6'),
    label('scene.ctl.title'), (_, node) => context.rights(vm.id, node))
  const preset = element('span')
  permissions.append(preset)
  attr(permissions, 'aria-haspopup', 'dialog')
  attr(permissions, 'aria-expanded', false)
  const agent = chip('', label('ai.agent'), open)
  attr(agent, 'aria-haspopup', 'dialog')
  attr(agent, 'aria-expanded', false)
  const send = button('', (_, node, clicks) => {
    if (clicks > 1 || (clicks && pressed !== key)) return
    focus()
    submit()
  }, 'chat-round')
  const stop = button(element('i'), (_, node, clicks) => {
    if (clicks > 1 || (clicks && pressed !== key)) return
    if (head?.running) action({ op: 'stop', chat: head.id }, node)
  }, 'chat-round')
  stop.title = label('ai.stop')
  attr(stop, 'aria-label', stop.title)
  const bar = element('div', 'chat-buttons', permissions, agent, send, stop)
  bar.addEventListener('pointerdown', () => { pressed = key })
  const box = element('div', 'chat-box', field, bar)
  const info = element('span')
  const setup = button('', () => context.setup(vm.id, provider()), 'button')
  const alert = element('div', 'chat-setup', info, setup)
  const node = element('div', 'chat-compose', alert, box)

  function provider() { return head?.provider ?? context.provider(vm.id) }

  function open() {
    if (menu) return menu.hidePopover()
    const popup = menu = models(context, vm, draft, refresh)
    node.append(popup)
    popup.refresh(head)
    popup.addEventListener('toggle', () => {
      if (!popup.matches(':popover-open') && popup === menu) menu = null
    })
    showPicker(agent, popup)
  }
  function focus() { field.focus({ preventScroll: true }) }
  function resize() {
    field.style.height = ''
    field.style.height = field.scrollHeight + 'px'
  }
  function typed() {
    draft.text = field.value
    saveDraft(key, draft.text)
    resize()
    send.disabled = sending || !field.value.trim() || Boolean(head?.following)
  }
  function set(value) {
    field.value = value
    typed()
    focus()
  }
  function refresh() {
    const name = provider()
    if (draft.provider !== name) {
      draft.provider = name
      draft.model = draft.effort = null
    }
    const data = context.agent(vm.id, name)
    if (!head && data?.modelsReady && (draft.model || draft.effort)) {
      const choice = data.models.find(m => draft.model ? m.id === draft.model : m.standard)
      if (!choice) draft.model = null
      if (!choice?.efforts.includes(draft.effort)) draft.effort = null
    }
    const rights = state.ai.vms[vm.id]?.rights
    const model = head ? head.model : draft.model
    const effort = head ? head.effort : draft.effort
    const maker = head?.runningModel ?? data?.models?.find(m => model ? m.id === model : m.standard)?.name
      ?? head?.modelName ?? model ?? data?.defaultModel
    const display = maker || data?.name || name
    const title = [data?.name ?? name, maker, effort].filter(Boolean).join(' · ')
    if (agent.title !== title || agent.markName !== maker) {
      agent.markName = maker
      agent.replaceChildren(modelMark(name, maker), element('span', '', display))
      agent.title = title
      attr(agent, 'aria-label', title)
    }
    text(preset, rights?.label || label('scene.ctl.title'))
    attr(permissions, 'aria-label', [label('scene.ctl.title'), rights?.label].filter(Boolean).join(' · '))
    menu?.refresh(head)
    const need = { Missing: 'ai.install', Old: 'ai.update', NoLogin: 'ai.login', Unchecked: 'ai.login' }[data?.state]
    visible(alert, vm.on && need && !head?.running && !head?.end?.help)
    if (need) {
      text(info, data.state === 'Missing' ? label('ai.install_here', { agent: name }) : data.label)
      text(setup, label(need))
    }
    field.readOnly = Boolean(head?.following)
    send.disabled = sending || !field.value.trim() || field.readOnly
    visible(send, !head?.running)
    visible(stop, head?.running && !head.following)
    const titleSend = label(vm.on ? 'ai.send' : 'ai.turn_on_send')
    if (send.title !== titleSend) {
      send.title = titleSend
      attr(send, 'aria-label', titleSend)
      send.className = vm.on ? 'chat-round' : 'button strong'
      send.replaceChildren(vm.on ? sign('M12 20V4M5 11l7-7 7 7', 17) : titleSend)
    }
  }
  async function submit() {
    const value = field.value
    if (!value.trim() || composing || sending || field.readOnly || !node.isConnected) return
    refresh()
    const current = draft
    const sentKey = key
    const name = provider()
    if (vm.on && !alert.hidden) return context.setup(vm.id, name)
    sending = true
    send.disabled = true
    const ok = await context.send(vm, head, {
      text: value, provider: name, folder: head?.folder ?? context.folder(),
      model: head ? head.model : current.model, effort: head ? head.effort : current.effort,
    })
    sending = false
    if (ok && current.text === value) {
      current.text = ''
      saveDraft(sentKey, '')
      if (current === draft) {
        field.value = ''
        resize()
      }
    }
    if (node.isConnected) refresh()
  }
  field.addEventListener('input', typed)
  field.addEventListener('compositionstart', () => { composing = true })
  field.addEventListener('compositionend', () => { composing = false })
  field.addEventListener('keydown', event => {
    if (event.key !== 'Enter' || event.shiftKey || event.isComposing || composing || event.keyCode === 229) return
    event.preventDefault()
    event.stopPropagation()
    if (!event.repeat) submit()
  })
  function update(sandbox, chat) {
    vm = sandbox
    head = chat
    const next = JSON.stringify([vm.id, head?.id])
    if (key !== next) {
      if (menu?.isConnected) menu.hidePopover()
      menu = null
      attr(agent, 'aria-expanded', false)
      key = next
      const last = state.ai.vms[vm.id]?.heads[0]
      const keep = !head && last && last.provider === provider()
      draft = drafts.get(key) ?? {
        text: draftText(key), provider: provider(),
        model: keep ? last.model : null, effort: keep ? last.effort : null,
      }
      drafts.set(key, draft)
      field.value = draft.text
      composing = false
      requestAnimationFrame(resize)
    }
    refresh()
  }
  function dispose() {
    if (menu?.isConnected) menu.hidePopover()
    if (draft && !draft.text && !draft.model && !draft.effort) drafts.delete(key)
  }
  return { node, update, focus, set, dispose }
}

function waiting() {
  const title = element('span')
  let current, pressed
  const send = button(label('ai.send'), (_, button, clicks) => {
    if (clicks > 1 || (clicks && pressed?.id !== current?.id || clicks && pressed?.waiting[0] !== current?.waiting[0])) return
    if (current?.unsent) action({ op: 'sendWaiting', chat: current.id, expected: current.waiting[0] }, button)
  }, 'button')
  send.addEventListener('pointerdown', () => { pressed = current })
  const lines = element('div')
  const node = element('div', 'chat-queue', element('div', 'chat-queue-head', title, send), lines)
  node.update = head => {
    current = head
    const items = head?.waiting ?? []
    visible(node, items.length)
    if (!items.length) return lines.replaceChildren()
    text(title, label(head.unsent ? 'ai.unsent' : 'ai.waiting'))
    visible(send, head.unsent && !head.following)
    rows(lines, items, (value, index) => JSON.stringify([head.id, index, value]), key => {
      const [chat, index, expected] = JSON.parse(key)
      const run = op => (_, button, clicks) => {
        if (clicks < 2) action({ op, chat, index, expected }, button)
      }
      const now = button(label('ai.send_now'), run('add'), 'button')
      const remove = iconButton('close', label('ai.remove_waiting'), run('removeWaiting'))
      const content = element('span', '', expected)
      content.title = expected
      const row = element('div', 'chat-next', sign('M3 5v5q0 3 3 3h14m-5-5 5 5-5 5'), content, now, remove)
      row.update = () => {
        visible(now, current.canAdd && !current.unsent && !current.following)
        visible(remove, !current.following)
      }
      return row
    })
  }
  return node
}

function running(head) {
  return element('div', 'chat-step', element('i'), element('span', '', head.line))
}

// Only adjacent steps fold together. Errors remain in their original position.
function transcriptRows(items, expanded) {
  const result = []
  for (let i = 0; i < items.length;) {
    const first = items[i++]
    if (first.type !== 'Step') {
      if (first.type !== 'Ask' || first.card.answer) result.push(first)
      continue
    }
    const begin = i - 1
    while (items[i]?.type === 'Step') i++
    let count = 0
    const open = expanded.has(first.index)
    const steps = items.slice(begin, i).filter((s, j) => {
      if (i - begin <= 4 || j >= i - begin - 3 || !['Done', 'Unknown'].includes(s.state)) return true
      count++
      return open
    })
    result.push({ type: 'Run', index: first.index, steps, first, open, count })
  }
  return result
}

function stepRun(log, vm, pick, fold, opened) {
  const group = element('div', 'chat-run')
  const summary = element('span')
  const earlier = button(icon('right', 15), () => fold(run.index), 'chat-step')
  earlier.append(summary)
  const list = element('div')
  group.append(earlier, list)
  let run, lo, hi, detail, active
  const height = 28
  function create() {
    const title = element('bdi')
    const extra = element('bdi', 'step-info')
    const status = element('span', 'step-status')
    const buttonRow = button(title, () => pick(row.item, buttonRow), 'chat-step')
    buttonRow.append(extra, status)
    const row = element('div', '', buttonRow)
    row.update = item => {
      if (row.item !== item) {
        if (row.item) buttonRow.firstElementChild.remove()
        row.item = item
        const data = item.row
        buttonRow.prepend(item.active ? element('i') : stepIcon(item.icon))
        title.classList.toggle('step-command', data.command)
        text(title, data.title)
        text(extra, data.detail)
        text(status, data.status)
        visible(extra, data.detail)
        visible(status, data.status)
        status.dataset.tone = item.tone
        buttonRow.title = data.tooltip
        attr(buttonRow, 'aria-label', [data.tooltip, data.status].filter(Boolean).join(' '))
      }
      if (!item.screen) attr(buttonRow, 'aria-expanded', opened() === item.index)
      if (opened() === item.index) {
        if (row.lastChild === buttonRow) row.append(stepDetail(vm, item))
        else row.lastChild.update(item)
        detail = row.lastChild
      } else if (row.lastChild !== buttonRow) row.lastChild.remove()
    }
    return row
  }
  group.draw = (force = false) => {
    const total = run.steps.length
    let from = 0, to = total
    if (total > 50) {
      const top = log.getBoundingClientRect().top - list.getBoundingClientRect().top
      from = Math.max(0, Math.min(total, Math.floor((top - 260) / height) - 5))
      to = Math.min(total, Math.max(from, Math.ceil((top + log.clientHeight) / height) + 5))
    }
    if (!force && lo === from && hi === to) return
    lo = from
    hi = to
    if (detail?.isConnected) active = detail.offsetHeight
    // Reserve the open detail's height even when it scrolls out of view.
    const index = opened() == null ? -1 : run.steps.findIndex(item => item.index === opened())
    if (index < 0) active = 0
    list.style.paddingTop = (from * height + (index >= 0 && index < from ? active || 0 : 0)) + 'px'
    list.style.paddingBottom = ((total - to) * height + (index >= to ? active || 0 : 0)) + 'px'
    rows(list, run.steps.slice(from, to), item => item.index, create)
  }
  group.refresh = () => { if (detail?.isConnected) detail.refresh() }
  group.update = next => {
    run = next
    group.item = run.first
    visible(earlier, run.count)
    if (run.count) {
      text(summary, label('ai.steps.before', { count: run.count }))
      attr(earlier, 'aria-expanded', run.open)
    }
    group.draw(true)
  }
  return group
}

function ended(context, head) {
  const end = head.end
  const node = element('div', 'chat-end', element('p', '', end.text))
  if (end.detail) node.append(element('p', 'chat-note', end.detail))
  if (end.help) node.append(button(end.label, () => context.help(head), 'button'))
  return node
}

function transcript(context) {
  const more = button(words.MORE, earlier, 'button quiet')
  const history = element('div', 'chat-history')
  const active = element('div', 'chat-questions')
  const usage = element('p', 'chat-note chat-usage')
  const tail = element('div', 'chat-tail')
  const contents = element('div', 'chat-contents', more, history, usage, active, tail)
  const log = element('div', 'chat-log', contents)
  log.tabIndex = 0
  attr(log, 'aria-label', label('ai.chat'))
  attr(log, 'role', 'log')
  attr(log, 'aria-relevant', 'additions text')
  const latest = button(label('ai.new_content'), bottom, 'button')
  latest.hidden = more.hidden = true
  const node = element('div', 'chat-body', log, latest)
  let id, previous = [], status = '', loading = false, follow = true
  const expanded = new Set()
  let opened, runs = []
  function drawRuns() { for (const run of runs) run.draw() }

  async function earlier() {
    if (loading || !context.hasOlder()) return
    loading = true
    more.disabled = true
    try {
      await context.older()
    } finally {
      loading = false
      more.disabled = false
    }
  }
  function bottom() {
    follow = true
    log.scrollTop = log.scrollHeight
    latest.hidden = true
    drawRuns()
  }
  log.addEventListener('scroll', () => {
    drawRuns()
    follow = log.scrollHeight - log.scrollTop <= log.clientHeight + 2
    if (follow) latest.hidden = true
    else if (log.scrollTop < 4 && !more.hidden) earlier()
  })
  const observer = new ResizeObserver(() => {
    if (follow && log.clientHeight) bottom()
    else drawRuns()
  })
  observer.observe(log)
  observer.observe(contents)

  function update(vm, head, items) {
    if (id !== (head?.id ?? vm.id)) {
      id = head?.id ?? vm.id
      expanded.clear()
      chatContainer(null)
      opened = null
      runs = []
      history.replaceChildren()
      active.replaceChildren()
      tail.replaceChildren()
      status = ''
      previous = []
      follow = true
      latest.hidden = true
    }
    const cards = head?.questions ?? []
    const step = items.findLast(item => item.type === 'Step' && item.active)
    const showStep = head?.running && !step && !cards.length && !head.following
    const line = showStep || head?.following ? head.line : null
    const next = JSON.stringify([line, step?.id, step?.label, head?.end, head?.usage, head?.unsaved, head?.following, vm.on])
    const changed = items.length !== previous.length || items.some((item, i) => item !== previous[i])
    const cardKey = card => JSON.stringify([card.key, card.id, card.buttons, card.always, Boolean(head.following)])
    const questions = cards.length !== active.childElementCount ||
      cards.some((card, i) => cardKey(card) !== active.children[i].key)
    const older = Boolean(head && context.hasOlder())
    if (opened != null) for (const run of runs) run.refresh()
    if (!changed && !questions && next === status && more.hidden === !older) return
    // Keep the old first message in place when an earlier page is inserted above it.
    const first = history.firstElementChild
    const prepending = first && changed && items.indexOf(first.item) > 0 && previous[0] !== items[0]
    const anchor = prepending ? first.getBoundingClientRect().top : null
    visible(more, older)
    function pick(item, button) {
      if (item.screen) return context.work(item.window)
      follow = false
      const before = button.getBoundingClientRect().top
      opened = opened === item.index ? null : item.index
      chatContainer(opened != null && item.icon === 'Container' ? vm.id : null)
      for (const run of runs) run.draw(true)
      log.scrollTop += button.getBoundingClientRect().top - before
      const detail = button.nextElementSibling
      if (detail) {
        const bottom = detail.getBoundingClientRect().bottom - log.getBoundingClientRect().bottom
        const top = button.getBoundingClientRect().top - log.getBoundingClientRect().top
        log.scrollTop += Math.max(0, Math.min(bottom, top))
      }
    }
    function fold(index) {
      follow = false
      if (!expanded.delete(index)) expanded.add(index)
      messages()
      drawRuns()
    }
    function messages() {
      const entries = transcriptRows(previous, expanded)
      const key = item => item.type === 'Run' || item.blocks ? item.type + ':' + item.index : item
      const byKey = new Map(entries.map(item => [key(item), item]))
      rows(history, entries, key, id => {
        const item = byKey.get(id)
        if (item.type === 'Run') return stepRun(log, vm, pick, fold, () => opened)
        const row = item.type === 'Ask' ? question(head, item.card) : message(item)
        row.update = next => {
          updateMessage(row, row.item, next)
          row.item = next
        }
        return row
      })
      runs = Array.from(history.children).filter(row => row.draw)
    }
    if (changed) {
      previous = items.slice()
      messages()
      drawRuns()
    }
    if (questions) {
      rows(active, cards, cardKey, () => {
        const slot = element('div')
        slot.update = card => {
          if (!slot.firstChild) slot.append(question(head, card))
        }
        return slot
      })
    }
    if (next !== status) {
      status = next
      tail.replaceChildren()
      if (!vm.on && !head?.end) tail.append(element('p', 'chat-note', label('ai.sandbox_off', { vm: vm.name })))
      visible(usage, head?.usage?.length)
      text(usage, (head?.usage ?? []).map(g => g.label + ' ' + (/^\d+$/.test(g.value) ? BigInt(g.value).toLocaleString(words.lang) : g.value)).join(' · '))
      if (showStep) tail.append(running(head))
      if (head?.following) tail.append(element('p', 'chat-note', head.line))
      if (head?.end) {
        const end = ended(context, head)
        if (head.notice) attr(end, 'aria-label', head.notice)
        tail.append(end)
      }
      if (head?.unsaved) tail.append(element('p', 'chat-risk', label('ai.storage')))
    }
    if (prepending && first.isConnected) {
      log.scrollTop += first.getBoundingClientRect().top - anchor
    } else if (follow) bottom()
    else latest.hidden = log.scrollHeight - log.scrollTop <= log.clientHeight + 2
  }

  return { node, update, dispose() { chatContainer(null); observer.disconnect() } }
}

export function chatColumn(context) {
  let vm, head, provider
  const name = element('bdi')
  const badge = element('span', 'chat-sandbox')
  const title = button(badge, (_, control) => context.list(vm.id, control), 'chat-chip')
  title.append(name)
  title.append(sign('m5 9 7 7 7-7', 13))
  const add = iconButton('plus', label('ai.new_chat'), () => context.newChat(vm.id))
  const close = iconButton('close', words.CLOSE, () => context.close())
  const header = element('header', 'chat-head', title, add, close)
  const log = transcript(context)
  const queue = waiting()
  const input = composer(context)
  const node = element('section', 'chat-column', header, log.node, queue, input.node)
  attr(node, 'aria-label', label('ai.chat'))
  function update(sandbox, chat, items) {
    vm = sandbox
    head = chat
    mark(badge, vm, 16)
    const next = head?.provider ?? context.provider()
    if (provider !== next) {
      provider = next
      if (name.previousElementSibling !== badge) name.previousElementSibling.remove()
      name.before(providerMark(provider, 16))
    }
    text(name, head?.title || label('ai.new_chat'))
    title.title = name.textContent
    queue.update(head)
    input.update(vm, head)
    log.update(vm, head, items)
  }
  function dispose() {
    input.dispose()
    log.dispose()
  }
  return { node, update, focus: input.focus, dispose }
}
