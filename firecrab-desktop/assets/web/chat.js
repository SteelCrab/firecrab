import { attr, button, element, icon, iconButton, move, rows, state, svg, text, visible, words } from './app.js'
import { action, label, modelMark, providerMark } from './ai.js'
import { message, question, updateMessage } from './chat-prose.js'
import { stepIcon } from './work.js'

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
  const first = popup.querySelector('button[aria-pressed=true]:enabled') ?? popup.querySelector('button:enabled')
  popup.tabIndex = -1
  const focus = first ?? popup
  focus.focus({ preventScroll: true })
}

function models(context, vm, draft, update) {
  const node = element('div', 'chat-models')
  attr(node, 'role', 'dialog')
  attr(node, 'aria-label', label('ai.agent'))
  const controls = element('div')
  const choices = element('div')
  node.append(choices, controls)
  let head, shown
  const selected = () => head?.provider ?? context.provider()
  const available = name => context.agent(vm.id, name)?.models ?? []

  function choose(name) {
    if (name === selected() || head) return
    draft.model = draft.effort = null
    context.selectProvider(name)
    update()
  }

  for (const name of ['Claude', 'Codex']) {
    const option = button(providerMark(name), () => choose(name), 'chat-model-row')
    option.provider = name
    option.append(element('span', '', name, element('small')), icon('check', 14))
    choices.append(option)
  }

  function efforts(model) {
    const bar = element('div', 'chat-efforts')
    attr(bar, 'role', 'group')
    attr(bar, 'aria-label', label('ai.effort'))
    for (const value of model.efforts) {
      const option = button(value, () => {
        draft.model = model.id
        draft.effort = draft.effort === value ? null : value
        update()
        const selected = [...controls.querySelectorAll('.chat-efforts button')].find(b => b.textContent === value)
        selected?.focus()
      })
      attr(option, 'aria-pressed', value === draft.effort)
      bar.append(option)
    }
    bar.addEventListener('keydown', event => {
      const rtl = bar.matches(':dir(rtl)')
      const next = move(event, [...bar.children], rtl ? 'ArrowRight' : 'ArrowLeft', rtl ? 'ArrowLeft' : 'ArrowRight')
      if (next) {
        event.stopPropagation()
        next.focus()
      }
    })
    controls.append(element('p', 'chat-note', label('ai.effort')), bar)
  }

  function modelMenu(models, model) {
    const name = model?.name ?? label('ai.default')
    const value = element('span', '', modelMark(selected(), name), element('bdi', '', name))
    const toggle = button(label('ai.model'), () => {
      if (list.hidden) {
        list.hidden = false
        attr(toggle, 'aria-expanded', true)
        list.querySelector('[aria-pressed=true]')?.focus()
      } else {
        list.hidden = true
        attr(toggle, 'aria-expanded', false)
      }
    }, 'chat-model-row chat-pick')
    const list = element('div', 'chat-options')
    list.hidden = true
    toggle.append(value, icon('right', 14))
    attr(toggle, 'aria-expanded', false)
    for (const item of [{ id: null, name: label('ai.default') }, ...models]) {
      const option = button(element('span', '', item.name), () => {
        draft.model = item.id
        draft.effort = null
        shown = null
        update()
        controls.querySelector('.chat-pick')?.focus()
      }, 'chat-model-row')
      option.prepend(modelMark(selected(), item.name))
      option.append(icon('check', 14))
      attr(option, 'aria-pressed', item.id === draft.model)
      list.append(option)
    }
    controls.append(toggle, list)
  }

  node.refresh = chat => {
    head = chat
    const provider = selected()
    const id = head?.model ?? draft.model
    const models = available(provider)
    const model = models.find(m => m.id === id)
    for (const choice of choices.children) {
      const active = choice.provider === provider
      const other = available(choice.provider)
      const known = other.length === 1 ? other[0].name : label('ai.default')
      text(choice.querySelector('small'), active && id ? model?.name ?? id : known)
      choice.disabled = Boolean(head)
      attr(choice, 'aria-pressed', active)
    }
    const next = JSON.stringify([provider, models, id, draft.effort, head?.running])
    if (next === shown) return
    shown = next
    controls.replaceChildren()
    if (head?.running) {
      controls.append(element('p', 'chat-note', label('ai.model.busy')))
    } else if (head) {
      const another = button(label('ai.new_chat'), () => {
        node.hidePopover()
        context.newChat(vm.id)
      }, 'chat-model-row')
      another.prepend(icon('plus'))
      controls.append(another)
    } else if (models.length) {
      const offered = model ?? (models.length === 1 ? models[0] : null)
      if (offered?.efforts.length) efforts(offered)
      modelMenu(models, model)
    }
  }
  return node
}

// Why a task waits while a person holds the screen. The button gives the screen back.
function holdLine(giveBack) {
  const info = element('span')
  const give = button('', (_, node, clicks) => { if (clicks < 2) giveBack(node) }, 'button')
  const node = element('div', 'chat-setup chat-hold', info, give)
  node.hidden = true
  node.update = (entry, other) => {
    visible(node, entry)
    if (!entry) return
    text(info, other ? label('ai.screen.other') : entry.line)
    info.classList.toggle('problem', entry.state === 'Failed' && !other)
    visible(give, entry.button && !other)
    if (entry.button) text(give, entry.button)
    give.disabled = !['Mine', 'Failed'].includes(entry.state)
  }
  return node
}

function findHold(vm, place, chat) {
  return state.ai?.vms[vm]?.holds?.find(h => h.draft === place && (h.chat ?? null) === (chat ?? null))
}

export function composer(context) {
  let vm, head, draft, key, menu, pressed, sending = false, composing = false
  // The text given back for, and the field whose tab cannot give the screen back.
  let giving = null, other = null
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
  const hold = holdLine(async control => {
    const asked = { key, text: field.value }
    giving = asked
    const reply = await action({ op: 'giveBack', vm: vm.id, chat: head?.id ?? null, text: asked.text }, control)
    if (reply?.other) other = asked.key
    if (!reply || reply.other) giving = null
    if (node.isConnected) refresh()
  })
  const node = element('div', 'chat-compose', alert, hold, box)

  function provider() { return head?.provider ?? context.provider() }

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
    if (giving && giving.text !== field.value) giving = null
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
    if (!head && data?.modelsReady && draft.model) {
      const choice = data.models.find(m => m.id === draft.model)
      if (!choice) draft.model = null
      if (!choice?.efforts.includes(draft.effort)) draft.effort = null
    }
    const rights = state.ai.vms[vm.id]?.rights
    const model = head?.model ?? draft.model
    const effort = head?.effort ?? draft.effort
    const modelName = data?.models?.find(m => m.id === model)?.name ?? model ?? label('ai.default')
    const title = [name, modelName, effort].filter(Boolean).join(' · ')
    if (agent.title !== title) {
      const display = model ? [modelName, effort].filter(Boolean).join(' · ') : title
      agent.replaceChildren(modelMark(name, modelName), element('span', '', display))
      agent.title = title
      attr(agent, 'aria-label', title)
    }
    text(preset, rights?.label || label('scene.ctl.title'))
    attr(permissions, 'aria-label', [label('scene.ctl.title'), rights?.label].filter(Boolean).join(' · '))
    menu?.refresh(head)
    const need = { Missing: 'ai.install', Old: 'ai.update', NoLogin: 'ai.login' }[data?.state]
    visible(alert, vm.on && need && !head?.running && !head?.end?.help)
    if (need) {
      text(info, data.state === 'Missing' ? label('ai.install_here', { agent: name }) : data.label)
      text(setup, label(need))
    }
    const entry = vm.on && findHold(vm.id, head ? 'say' : 'new', head?.id)
    if (!entry || giving?.key !== key) giving = null
    if (!entry) other = null
    if (entry?.state === 'Ready' && giving?.text === field.value) {
      giving = null
      queueMicrotask(submit)
    }
    hold.update(entry?.state === 'Ready' ? null : entry, other === key)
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
      model: head?.model ?? current.model, effort: head?.effort ?? current.effort,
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
      draft = drafts.get(key) ?? { text: draftText(key), model: null, effort: null }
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
  let current, pressed, giving = null, other = null
  const send = button(label('ai.send'), (_, button, clicks) => {
    if (clicks > 1 || (clicks && pressed?.id !== current?.id || clicks && pressed?.waiting[0] !== current?.waiting[0])) return
    if (current?.unsent) action({ op: 'sendWaiting', chat: current.id, expected: current.waiting[0] }, button)
  }, 'button')
  send.addEventListener('pointerdown', () => { pressed = current })
  const hold = holdLine(async control => {
    const asked = { chat: current.id, text: current.waiting[0] }
    giving = asked
    const reply = await action({ op: 'giveBack', vm: current.vm, chat: asked.chat, queue: true, text: asked.text }, control)
    if (reply?.other) other = asked.chat
    if (!reply || reply.other) giving = null
    node.update(current)
  })
  const lines = element('div')
  const node = element('div', 'chat-queue', element('div', 'chat-queue-head', title, send), hold, lines)
  node.update = head => {
    current = head
    const items = head?.waiting ?? []
    const entry = head?.unsent && findHold(head.vm, 'queue', head.id)
    if (!entry || giving?.chat !== head.id) giving = null
    if (!entry) other = null
    if (entry?.state === 'Ready' && giving?.text === items[0]) {
      giving = null
      action({ op: 'sendWaiting', chat: head.id, expected: items[0] })
    }
    const shown = entry?.state === 'Ready' ? null : entry
    hold.update(shown, other === head?.id)
    visible(node, items.length)
    if (!items.length) return lines.replaceChildren()
    text(title, label(head.unsent ? 'ai.unsent' : 'ai.waiting'))
    visible(send, head.unsent && !head.following && !shown)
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

function running(context, head, step) {
  const current = element('span', '', step?.label || head.line)
  const node = button(current, () => context.work(step?.id), 'chat-step')
  if (step) node.prepend(stepIcon(step.icon))
  else node.prepend(element('i'))
  node.title = label('ai.work')
  return node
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
  }
  log.addEventListener('scroll', () => {
    follow = log.scrollHeight - log.scrollTop <= log.clientHeight + 2
    if (follow) latest.hidden = true
    else if (log.scrollTop < 4 && !more.hidden) earlier()
  })
  const observer = new ResizeObserver(() => {
    if (follow && log.clientHeight) bottom()
  })
  observer.observe(log)
  observer.observe(contents)

  function update(vm, head, items) {
    if (id !== (head?.id ?? vm.id)) {
      id = head?.id ?? vm.id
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
    const showStep = head?.running && !cards.length && !head.following
    const line = showStep || head?.following ? head.line : null
    const next = JSON.stringify([line, step?.id, step?.label, head?.end, head?.usage, head?.unsaved, head?.following, vm.on])
    const changed = items.length !== previous.length || items.some((item, i) => item !== previous[i])
    const cardKey = card => JSON.stringify([card.key, card.id, card.buttons, card.always, Boolean(head.following)])
    const questions = cards.length !== active.childElementCount ||
      cards.some((card, i) => cardKey(card) !== active.children[i].key)
    const older = Boolean(head && context.hasOlder())
    if (!changed && !questions && next === status && more.hidden === !older) return
    // Keep the old first message in place when an earlier page is inserted above it.
    const first = history.firstElementChild
    const prepending = first && changed && items.indexOf(first.item) > 0 && previous[0] !== items[0]
    const anchor = prepending ? first.getBoundingClientRect().top : null
    visible(more, older)
    if (changed) {
      const messages = items.filter(item => item.type !== 'Step' && (item.type !== 'Ask' || item.card.answer))
      const key = item => item.blocks && item.index != null ? item.type + ':' + item.index : item
      const byKey = new Map(messages.map(item => [key(item), item]))
      rows(history, messages, key, id => {
        const item = byKey.get(id)
        const row = item.type === 'Ask' ? question(head, item.card) : message(item)
        row.update = next => {
          updateMessage(row, row.item, next)
          row.item = next
        }
        return row
      })
      previous = items.slice()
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
      if (showStep) tail.append(running(context, head, step))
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
    else latest.hidden = false
  }

  return { node, update, dispose: () => observer.disconnect() }
}

export function chatColumn(context) {
  let vm, head, provider
  const name = element('bdi')
  const title = button(name, (_, control) => context.list(vm.id, control), 'chat-chip')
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
    const next = head?.provider ?? context.provider()
    if (provider !== next) {
      provider = next
      if (title.firstElementChild?.matches('svg')) title.firstElementChild.remove()
      title.prepend(providerMark(provider, 15))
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
