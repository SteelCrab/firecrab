import { removeScreen } from './screen.js'
import { attr, button, dialog, element, mark, move, rows, state, svg, text, visible, words } from './app.js'
import { action, label, providerMark } from './ai.js'
import { question } from './chat.js'
import { stepIcon } from './work.js'

function sign(path) {
  const node = svg('svg', { width: 17, height: 17, viewBox: '0 0 24 24', 'aria-hidden': true })
  node.append(svg('path', { d: path, 'stroke-width': 1.6 }))
  return node
}

function lastStep() {
  const title = element('bdi')
  const took = element('span')
  const node = element('li', 'glance-step', title, took)
  node.update = step => {
    if (node.dataset.icon !== step.icon) {
      if (node.dataset.icon) node.firstChild.remove()
      node.prepend(stepIcon(step.icon))
      node.dataset.icon = step.icon
    }
    node.dataset.tone = step.tone
    text(title, step.label)
    title.title = step.label
    text(took, step.took ?? '')
  }
  return node
}

function chatCard(context) {
  const name = element('bdi')
  const provider = element('span', 'glance-provider')
  const expand = sign('M14 4h6v6m0-6-7 7M10 20H4v-6m0 6 7-7')
  const open = button(name, () => context.open(vmId, chatId), 'glance-open')
  open.append(provider, expand)
  const title = element('bdi')
  const status = element('span')
  const line = element('div', 'glance-line', title, status)
  const steps = element('ul', 'glance-steps')
  const questions = element('div', 'glance-questions')
  const node = element('article', 'glance-card', open, line, steps, questions)
  let vmId, chatId
  node.update = ({ vm, head }) => {
    vmId = vm.id
    chatId = head.id
    mark(open, vm, 14)
    text(name, vm.shortName)
    name.title = vm.name
    if (provider.textContent !== head.provider) {
      provider.replaceChildren(providerMark(head.provider, 14), head.provider)
    }
    open.title = label('ai.open_chat')
    attr(open, 'aria-label', [open.title, vm.name, head.provider, head.title].join(' · '))
    text(title, head.title)
    title.title = head.title
    text(status, head.line)
    status.dataset.tone = head.tone
    const asking = head.questions.length > 0
    node.classList.toggle('asking', asking)
    visible(steps, !asking && head.last.length)
    rows(steps, asking ? [] : head.last, step => step.id, lastStep)
    rows(questions, head.questions, card => JSON.stringify([card.key, card.id, card.buttons, card.always, head.following]), () => {
      const slot = element('div')
      slot.update = card => {
        if (!slot.firstChild) slot.append(question(head, card))
      }
      return slot
    })
  }
  return node
}

function activeChats() {
  const asking = []
  const active = []
  for (const vm of state.vms ?? []) {
    for (const head of state.ai?.vms?.[vm.id]?.heads ?? []) {
      if (head.questions.length) asking.push({ vm, head })
      else if (head.running) active.push({ vm, head })
    }
  }
  return asking.concat(active)
}

function stoppable() {
  return activeChats().filter(({ head }) => head.running && head.following == null).map(({ head }) => head.id).sort()
}

function overview(context) {
  const waiting = element('span', 'glance-waiting')
  const active = element('span', 'glance-active')
  const counts = element('div', 'glance-counts', waiting, active)
  attr(counts, 'role', 'status')
  const stop = button(label('ai.all.stop'), confirm, 'button')
  stop.prepend(stepIcon('Stop'))
  const bar = element('div', 'glance-bar', counts, stop)
  const cards = element('div', 'glance-cards')
  const empty = element('p', 'agent-empty')
  const node = element('div', 'glance', bar, cards, empty)
  let stopping = false, pressed
  stop.addEventListener('pointerdown', () => { pressed = stoppable() })

  function confirm(byKey) {
    const chats = byKey ? stoppable() : pressed
    if (stopping || !chats?.length) return
    const same = () => node.isConnected && state.ai?.running === chats.length &&
      JSON.stringify(stoppable()) === JSON.stringify(chats)
    if (!same()) return
    dialog(byKey, 'stop', state.ai.confirm, [], label('ai.all.stop'), async modal => {
      modal.close()
      if (stopping || !same()) return
      stopping = true
      stop.disabled = true
      try {
        await action({ op: 'stopAll', chats })
      } finally {
        stopping = false
        stop.disabled = !state.ai?.running
      }
    }, same)
  }

  node.update = () => {
    const chats = activeChats()
    visible(bar, chats.length)
    visible(empty, !chats.length)
    text(empty, state.ai ? label('ai.all.empty') : words.LOADING)
    text(waiting, state.ai?.waitingLabel ?? '')
    text(active, state.ai?.activeLabel ?? '')
    stop.disabled = stopping || !state.ai?.running
    rows(cards, chats, item => item.head.id, () => chatCard(context))
  }
  return node
}

function reachIcon(reach) {
  if (reach === 'Screen') return sign('M3 4h18v13H3zM12 17v4m-4 0h8')
  if (reach === 'Port') return sign('M8 3v5m8-5v5M5 8h14v3a7 7 0 0 1-14 0zM12 18v4')
  if (reach === 'Sandbox') return sign('M12 3v9M6.5 6a9 9 0 1 0 11 0')
  return stepIcon(reach === 'Command' ? 'Terminal' : reach === 'Internet' ? 'Globe' : reach)
}

function choices(change, radio = false) {
  const node = element('div', 'scope-choices')
  attr(node, 'role', 'radiogroup')
  node.addEventListener('keydown', event => {
    const keys = ['ArrowUp', 'ArrowDown'].includes(event.key) ? ['ArrowUp', 'ArrowDown']
      : document.dir === 'rtl' ? ['ArrowRight', 'ArrowLeft'] : ['ArrowLeft', 'ArrowRight']
    const next = move(event, [...node.children], ...keys)
    if (!next) return
    next.focus()
    next.click()
  })
  node.update = (name, items, selected) => {
    attr(node, 'aria-label', name)
    rows(node, items, item => item.preset ?? item.rule, value => {
      const control = button('', () => {
        if (control.isConnected && control.getAttribute('aria-checked') !== 'true') change(value)
      })
      attr(control, 'role', 'radio')
      control.update = item => {
        if (radio) attr(control, 'aria-label', item.label)
        else text(control, item.label)
        control.title = item.about ?? item.label
      }
      return control
    })
    for (const control of node.children) {
      attr(control, 'aria-checked', control.key === selected)
      control.tabIndex = control.key === selected || (!selected && control === node.firstChild) ? 0 : -1
    }
  }
  return node
}

function permissionTable(vmId, change, context) {
  const presets = choices(preset => change(vmId, { preset }))
  const about = element('p', 'scope-about')
  const screen = element('div')
  const heads = element('div', 'scope-labels')
  const table = element('div', 'scope-table')
  const remove = removeScreen(vmId)
  const kept = element('p')
  const password = element('p', '', label('ai.screen.password'))
  const hint = button('i', () => {
    const open = hint.getAttribute('aria-expanded') !== 'true'
    attr(hint, 'aria-expanded', open)
    text(password, label(open ? 'ai.screen.kept' : 'ai.screen.password'))
  }, 'scope-info')
  hint.title = label('ai.screen.kept')
  attr(hint, 'aria-expanded', false)
  attr(hint, 'aria-label', hint.title)
  const warning = element('div', 'scope-notes', hint, element('div', '', password, kept))
  const node = element('div', 'scope-editor', presets, about, screen, warning, remove, heads, table)
  node.update = vm => {
    const notice = state.ai.vms[vmId]?.screenKept
    text(kept, notice || '')
    kept.hidden = !notice
    const rights = state.ai.vms[vm.id].rights
    presets.update(label('ai.scope'), rights.presets, rights.preset)
    remove.update(state.ai.vms[vmId])
    about.hidden = Boolean(rights.preset)
    text(about, rights.label)
    about.title = rights.about
    const common = rights.rows.filter(r => r.reach !== 'Screen')
    rows(heads, common[0].rules, rule => rule.rule, () => {
      const label = element('span')
      label.update = rule => text(label, rule.label)
      return label
    })
    const rowView = reach => {
      const title = element('strong')
      const rules = choices(rule => change(vmId, { reach, rule }), reach !== 'Screen')
      const mark = element('span', 'permission-mark', '●')
      const row = element('div', 'scope-row', reachIcon(reach), title, mark, rules)
      row.update = item => {
        const data = state.ai.vms[vmId]
        const agent = data.agents.find(a => a.provider === context.rightsProvider(vmId))
        mark.hidden = !agent?.silent?.includes(reach)
        mark.title = mark.hidden ? '' : label('ai.without_asking', { agent: agent.name })
        mark.classList.toggle('blocked', item.rule === 'Block')
        text(title, item.name)
        title.title = item.about
        attr(title, 'aria-description', item.about)
        rules.update(item.name, item.rules, item.rule)
        attr(rules, 'aria-description', item.about)
      }
      return row
    }
    rows(screen, rights.rows.filter(r => r.reach === 'Screen'), r => r.reach, rowView)
    rows(table, common, r => r.reach, rowView)
  }
  return node
}

function permissions(context) {
  const select = element('select')
  attr(select, 'aria-label', label('option.--sandbox.label'))
  const picker = element('label', 'scope-picker', select)
  const applies = element('p')
  const bar = element('div', 'scope-bar', picker)
  const editor = element('div')
  const details = element('div', '', element('p', '', label('ai.rules.scope')),
    element('p', '', label('ai.rules.read')))
  details.hidden = true
  const toggle = button('i', () => {
    details.hidden = !details.hidden
    attr(toggle, 'aria-expanded', !details.hidden)
  }, 'scope-info')
  toggle.title = label('ai.rules.scope') + '\n' + label('ai.rules.read')
  attr(toggle, 'aria-label', toggle.title)
  attr(toggle, 'aria-expanded', false)
  const notes = element('div', 'scope-notes', toggle, element('div', '', applies, details))
  const empty = element('p', 'agent-empty')
  const node = element('div', 'scope', bar, editor, notes, empty)
  const pending = new Set()
  let selected, checked
  select.addEventListener('change', () => {
    selected = select.value
    node.update()
  })

  async function change(vm, update) {
    if (pending.has(vm) || vm !== selected) return
    pending.add(vm)
    attr(editor, 'aria-busy', true)
    try {
      await action({ op: 'rights', vm, ...update })
    } finally {
      pending.delete(vm)
      if (vm === selected) attr(editor, 'aria-busy', false)
    }
  }

  node.update = current => {
    const vms = (state.vms ?? []).filter(vm => state.ai?.vms?.[vm.id]?.rights)
      .sort((a, b) => Number(b.running) - Number(a.running))
    const vm = vms.find(vm => vm.id === selected) ?? vms.find(vm => vm.id === current?.id) ?? vms.find(vm => vm.on) ?? vms[0]
    selected = vm?.id
    const running = vm?.running ? selected : undefined
    if (checked !== running) {
      checked = running
      if (running) action({ op: 'scope', vm: running })
    }
    visible(empty, !vm)
    visible(bar, vm)
    visible(notes, vm)
    if (!vm) {
      text(empty, state.notice?.title || words.LOADING)
      editor.replaceChildren()
      return
    }
    attr(editor, 'aria-busy', pending.has(selected))
    mark(picker, vm, 15)
    rows(select, vms, item => item.id, id => {
      const option = element('option')
      option.value = id
      option.update = item => text(option, item.name)
      return option
    })
    if (select.value !== vm.id) select.value = vm.id
    text(applies, label('ai.change_scope', { vm: vm.shortName }))
    rows(editor, [vm], vm => vm.id, id => permissionTable(id, change, context))
  }
  return node
}

export function management(context) {
  const node = element('div', 'agent-management')
  let current
  function update(page, vm) {
    if (current !== page) {
      current = page
      node.replaceChildren(page === 'ai/all' ? overview(context) : permissions(context))
    }
    node.firstChild.update(vm)
  }
  function dispose() {
    current = null
    node.replaceChildren()
  }
  return { node, update, dispose }
}
