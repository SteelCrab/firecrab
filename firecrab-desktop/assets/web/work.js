import { attr, button, element, films, icon, mark, move, rows, state, svg, text, visible, words } from './app.js'
import { action, label } from './ai.js'
import { screenView, allows } from './screen.js'
import { sign } from './sidebar.js'

const paths = {
  Screen: 'M3 4h18v13H3zM12 17v4m-4 0h8',
  Pointer: 'M5 3l15 11h-7l-4 6z',
  File: 'M5 3h9l5 5v13H5zM14 3v6h5M8 13h8M8 17h6',
  Container: 'M3 7l9-5 9 5v10l-9 5-9-5zM3 7l9 5 9-5M12 12v10M7 13v4m10-4v4',
  Tool: 'M14 6a5 5 0 0 0-1 6l-9 7a2 2 0 1 0 3 3l7-9a5 5 0 0 0 7-6l-4 3-3-3 3-4a5 5 0 0 0-3 3z',
  Question: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM9 9a3 3 0 1 1 4 3c-1 .5-1 1-1 2m0 3v.1',
  Plan: 'M4 5h1m4 0h11M4 12h1m4 0h11M4 19h1m4 0h11',
  History: 'M4 9a9 9 0 1 1 0 7M3 4v6h6m3-3v5l3 2',
  Take: 'M7 12V6a1.5 1.5 0 0 1 3 0v5-8a1.5 1.5 0 0 1 3 0v8-7a1.5 1.5 0 0 1 3 0v8-5a1.5 1.5 0 0 1 3 0v7a8 8 0 0 1-14 5l-3-5a1.5 1.5 0 0 1 2-2l3 2z',
  Pause: 'M7 5v14M17 5v14',
  Stop: 'M6 6h12v12H6z',
  Refused: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM6 6l12 12',
}

export function stepIcon(name) {
  if (name === 'Terminal') return icon('prompt', 15)
  if (name === 'App') return sign('apps')
  if (name === 'Globe') return sign('network')
  if (['Image', 'Volume', 'Network', 'Search'].includes(name)) return sign(name.toLowerCase())
  const node = svg('svg', { width: 15, height: 15, viewBox: '0 0 24 24', 'aria-hidden': true })
  const d = Object.hasOwn(paths, name) ? paths[name] : paths.Tool
  node.append(svg('path', { d, 'stroke-width': 1.6 }))
  return node
}

function counts(item) {
  const result = element('span', 'work-counts')
  result.dir = 'ltr'
  if (item.plus) result.append(element('span', 'work-add', '+' + item.plus))
  if (item.minus) result.append(element('span', 'work-remove', '−' + item.minus))
  return result
}

export function fileView(file) {
  const path = element('bdi', 'work-path')
  path.dir = 'ltr'
  if (file.folder) path.append(file.folder, file.folder.endsWith('/') ? '' : '/')
  path.append(file.name)
  const head = element('div', 'work-file-head', stepIcon('File'), path, counts(file))
  const node = element('section', 'work-file', head)
  if (file.cut) node.append(element('p', 'work-cut', label('ai.cut')))
  if (!file.lines.length) return node
  const diff = element('div', 'work-diff')
  diff.dir = 'ltr'
  diff.tabIndex = 0
  attr(diff, 'role', 'region')
  attr(diff, 'aria-label', path.textContent)
  for (const line of file.lines) {
    const added = line.kind === 'Added'
    const removed = line.kind === 'Removed'
    const kind = added ? ' work-add' : removed ? ' work-remove' : line.kind === 'Hunk' ? ' work-hunk' : ''
    const number = element('span', 'work-number', String(line.new ?? line.old ?? ''))
    const symbol = element('span', 'work-sign', added ? '+' : removed ? '−' : '')
    const row = element('div', 'work-diff-line' + kind, number, symbol, element('span', '', line.text))
    diff.append(row)
  }
  node.append(diff)
  return node
}

const views = [
  ['Screen', 'scene.all.screen'],
  ['Terminal', 'command.title'],
  ['File', 'option.folder resolve:[PATHS].label'],
  ['Container', 'sidebar.containers'],
]

function viewOf(step) {
  if (step.screen) return 'Screen'
  if (step.folder != null) return 'Terminal'
  if (step.files?.length || step.icon === 'File') return 'File'
  if (step.container || ['Container', 'Image', 'Volume', 'Network'].includes(step.icon)) return 'Container'
  return 'Terminal'
}

function viewTabs(context, choose) {
  const bar = element('div', 'work-views')
  attr(bar, 'role', 'tablist')
  attr(bar, 'aria-label', label('ai.work'))
  const tabs = views.map(([view, key]) => {
    const tab = button(stepIcon(view), () => choose(view))
    tab.append(element('span', '', label(key)))
    tab.title = label(key)
    tab.view = view
    attr(tab, 'role', 'tab')
    attr(tab, 'aria-label', tab.title)
    attr(tab, 'aria-controls', 'work-stage')
    return tab
  })
  bar.append(...tabs)
  bar.addEventListener('keydown', event => {
    const rtl = bar.matches(':dir(rtl)')
    const tab = move(event, tabs.filter(t => !t.hidden), rtl ? 'ArrowRight' : 'ArrowLeft', rtl ? 'ArrowLeft' : 'ArrowRight')
    if (!tab) return
    tab.focus()
    choose(tab.view)
  })
  const node = element('div', 'work-tabs', bar)
  if (films?.scenes?.['ai/work']) {
    const guide = button(stepIcon('Question'), () => context.guide('ai/work'), 'icon')
    guide.title = label('scene.card.both')
    attr(guide, 'aria-label', guide.title)
    node.append(guide)
  }
  function show(view, allowed, chat) {
    visible(tabs[0], allowed)
    for (const tab of tabs.slice(1)) visible(tab, chat)
    for (const tab of tabs) {
      attr(tab, 'aria-selected', tab.view === view)
      tab.tabIndex = tab.view === view ? 0 : -1
    }
  }
  return { node, show }
}

function stateText(step) {
  if (step.state === 'Running' && step.container?.act === 'restart') return label('scene.update.restart')
  const key = {
    Running: 'state.running', Waiting: 'scene.all.waiting', Done: 'cell.succeeded',
    Failed: 'cell.failed', Refused: 'ai.work.refused', Unknown: 'ai.work.unknown',
  }[step.state]
  return label(key ?? 'ai.work.unknown')
}

function terminal(vm, step) {
  const node = element('pre', 'work-terminal')
  node.dir = 'ltr'
  if (step.folder != null) {
    node.append(element('bdi', 'work-prompt', vm.name),
      element('bdi', 'work-folder', (step.folder ? ':' + step.folder : '') + '$ '))
  }
  node.append(step.mono || step.label)
  return node
}

function containerCard(step, item, current) {
  const title = element('div', 'work-target-name')
  if (item?.logo) mark(title, { logo: item.logo, on: true }, 18)
  else title.append(stepIcon(step.icon))
  title.append(element('bdi', '', step.container?.name || step.label))
  const node = element('section', 'work-target', title)
  if (item?.image) node.append(element('bdi', 'work-target-image', item.image))
  const status = element('div', 'work-target-status', element('i'), stateText(step))
  status.dataset.tone = step.tone
  node.append(status)
  if (current) node.classList.add('current')
  const holder = element('div', 'work-containers', node)
  if (step.container?.name) holder.append(element('p', '', step.label))
  if (step.mono) holder.append(element('code', '', step.mono))
  return holder
}

function stage(resume) {
  const content = element('div', 'work-content')
  content.id = 'work-stage'
  content.tabIndex = 0
  attr(content, 'role', 'tabpanel')
  const name = element('span')
  const live = button(label('ai.work.live'), () => {
    resume()
    content.focus({ preventScroll: true })
  }, 'button strong')
  const past = element('div', 'work-past', stepIcon('History'), name, live)
  const node = element('div', 'work-stage screen', content, past)
  const output = element('pre', 'work-terminal work-output')
  output.dir = 'ltr'
  const cut = element('p', 'work-cut', label('ai.cut'))
  let shown, previous, related, active

  function show(vm, entry, view, pinned, holder, loading) {
    const step = entry?.step
    const agent = !pinned && holder === 'Agent' && step?.active && step.tone === 'Now'
    attr(content, 'aria-label', label(views.find(([key]) => key === view)[1]))
    node.classList.toggle('agent', Boolean(agent))
    node.classList.toggle('person', !pinned && holder === 'Person')
    visible(past, pinned && step)
    text(name, step?.label ?? '')
    name.title = name.textContent
    if (!step) {
      const key = loading ? 'word.loading' : 'ai.work.empty'
      if (shown !== key) content.replaceChildren(element('p', 'work-empty', label(key)))
      shown = key
      previous = null
      return
    }

    const changed = shown !== entry.key
    const bottom = content.scrollTop + content.clientHeight >= content.scrollHeight - 16
    const item = step.container?.name && step.icon === 'Container'
      ? state.inside?.vms?.[vm.id]?.containers?.rows?.find(row => row.name === step.container.name) : null
    if (changed || step !== previous || related !== item || active !== agent) {
      if (view === 'File' && step.files?.length) {
        if (changed || previous?.files !== step.files) content.replaceChildren(...step.files.map(fileView), cut, output)
      } else if (view === 'Container') {
        content.replaceChildren(containerCard(step, item, agent), cut, output)
      } else if (changed || previous?.mono !== step.mono || previous?.folder !== step.folder ||
          previous?.label !== step.label) {
        content.replaceChildren(terminal(vm, step), cut, output)
      }
      visible(cut, step.cut)
      const waiting = step.state === 'Waiting'
      visible(output, waiting || step.output)
      text(output, waiting ? label('ai.work.waiting') : step.output || '')
      if (changed) {
        content.scrollTop = 0
        content.scrollLeft = 0
      } else if (bottom && step.output && step.output !== previous?.output) {
        content.scrollTop = content.scrollHeight
      }
      previous = step
      shown = entry.key
      related = item
      active = agent
    }
  }
  return { node, show }
}

function holderBar() {
  const dot = element('i')
  const who = element('span')
  attr(who, 'role', 'status')
  const buttons = element('div', 'work-hold-actions')
  const node = element('div', 'work-hold', dot, who, buttons)

  function update(head) {
    visible(node, head?.holder)
    if (!head?.holder) return
    const { holder, id } = head
    const person = holder.who === 'Person'
    const description = head.following ? head.line : holder.label || head.line
    text(who, description ?? '')
    who.title = who.textContent
    node.dataset.tone = person ? 'Quiet' : head.tone
    const actions = []
    if ((head.running || person) && !head.following) {
      if (holder.button && holder.who !== 'Nobody') {
        actions.push({ op: person ? 'give' : 'take', title: holder.button })
      }
      if (head.running) actions.push({ op: 'stop', title: label('ai.stop') })
    }
    // A change of holder replaces the control, so a pending click cannot hand it back.
    rows(buttons, actions, item => id + ':' + item.op, () => {
      const control = button('', (_, pressed, clicks) => {
        if (clicks < 2 && pressed.isConnected) action({ op: control.op, chat: id }, pressed)
      }, 'button')
      control.update = item => {
        if (control.op === item.op && control.title === item.title) return
        control.op = item.op
        control.title = item.title
        control.classList.toggle('strong', item.op === 'give')
        control.replaceChildren()
        if (item.op !== 'give') control.append(stepIcon(item.op === 'take' ? 'Take' : 'Stop'))
        control.append(item.title)
      }
      return control
    })
  }
  return { node, update }
}

function statusIcon(step, held) {
  if (step.active && held && step.state !== 'Waiting') return stepIcon('Pause')
  if (step.state === 'Running') return element('i', 'work-spinner')
  if (step.state === 'Waiting') return element('i', 'work-wait')
  if (step.state === 'Done') return icon('check', 14)
  if (step.state === 'Failed') return icon('close', 14)
  return stepIcon(step.state === 'Refused' ? 'Refused' : 'Question')
}

function historyRow(key, pick) {
  const name = element('bdi', 'work-row-name')
  const detail = element('span', 'work-detail')
  const status = element('span', 'work-state')
  const node = button('', () => pick(key), 'work-row')
  attr(node, 'role', 'option')
  let previous, paused

  node.update = ({ step }) => {
    if (previous === step) return
    previous = step
    paused = null
    node.replaceChildren(stepIcon(step.icon), name, detail, status)
    text(name, step.label)
    node.title = step.label
    node.dataset.tone = step.tone
    detail.replaceChildren()
    if (step.plus || step.minus) detail.append(counts(step))
    else if (step.mono) detail.append(element('bdi', 'work-mono', step.mono))
    if (step.took) detail.append(element('time', '', step.took))
    if (step.state === 'Failed' || step.state === 'Refused' || step.state === 'Unknown') {
      detail.append(element('span', 'work-result', stateText(step)))
    }
  }

  node.show = (selected, held, position, size) => {
    attr(node, 'aria-selected', selected)
    attr(node, 'aria-posinset', position)
    attr(node, 'aria-setsize', size)
    if (paused === held) return
    paused = held
    const title = previous.active && paused && previous.state !== 'Waiting' ? label('state.paused') : stateText(previous)
    status.replaceChildren(statusIcon(previous, paused))
    status.title = title
    attr(status, 'role', 'img')
    attr(status, 'aria-label', title)
  }
  return node
}

function history(pick) {
  const list = element('div', 'work-list')
  const node = element('div', 'work-history', list)
  attr(node, 'role', 'listbox')
  attr(node, 'aria-label', label('ai.work.history'))
  const height = 36
  let entries = [], selected, held, start = 0, end = 0

  function draw() {
    const top = Math.floor(node.scrollTop / height)
    const count = Math.ceil(node.clientHeight / height)
    start = Math.max(0, top - 12)
    end = Math.min(entries.length, top + count + 12)
    list.style.paddingBlockStart = height * start + 'px'
    list.style.paddingBlockEnd = height * (entries.length - end) + 'px'
    rows(list, entries.slice(start, end), entry => entry.key, key => historyRow(key, pick))
    let active
    for (const [i, row] of Array.from(list.children).entries()) {
      row.show(row.key === selected, held, start + i + 1, entries.length)
      row.tabIndex = -1
      if (row.key === selected) active = row
    }
    const target = active ?? list.children[top - start] ?? list.firstChild
    if (target) target.tabIndex = 0
  }

  node.addEventListener('scroll', () => {
    const top = Math.floor(node.scrollTop / height)
    const bottom = Math.ceil((node.scrollTop + node.clientHeight) / height)
    if (start > 0 && top < start + 5 || end < entries.length && bottom > end - 5) draw()
  })
  node.addEventListener('keydown', event => {
    const index = start + Array.from(list.children).indexOf(document.activeElement)
    const next = { ArrowUp: index - 1, ArrowDown: index + 1, Home: 0, End: entries.length - 1 }[event.key]
    if (next == null || !entries.length) return
    event.preventDefault()
    const to = Math.max(0, Math.min(entries.length - 1, next))
    reveal(to)
    list.children[to - start]?.focus({ preventScroll: true })
  })

  function reveal(index) {
    if (index * height < node.scrollTop) node.scrollTop = index * height
    else if ((index + 1) * height > node.scrollTop + node.clientHeight) {
      node.scrollTop = (index + 1) * height - node.clientHeight
    }
    draw()
  }

  function show(next, key, paused) {
    if (next === entries && selected === key && held === paused) return
    const first = entries[0]?.key
    const inserted = first && first !== next[0]?.key ? next.findIndex(row => row.key === first) : 0
    entries = next
    selected = key
    held = paused
    if (!first || inserted < 0) node.scrollTop = 0
    draw()
    if (node.scrollTop && inserted > 0) node.scrollTop += height * inserted
  }
  return { node, show, reveal }
}

export function workPage(context, pointer) {
  let vm, head, items, revision, requested, pinned, view, current, count
  let entries = []
  const tabs = viewTabs(context, choose)
  const screen = screenView(context, pointer)
  tabs.node.append(screen.menu)
  const preview = stage(follow)
  const holder = holderBar()
  const steps = history(pick)
  const start = element('div', 'work-start', element('span', '', label('ai.work.start')),
    button(label('ai.new_chat'), () => context.newChat(vm.id), 'button'))
  const node = element('section', 'agent-work', tabs.node, screen.node, preview.node, holder.node, steps.node, start)
  attr(node, 'aria-label', label('ai.work'))

  function follow() {
    requested = pinned = view = null
    show()
  }

  function choose(next) {
    requested = pinned = null
    view = next
    show()
  }

  function pick(key) {
    if (key === current?.key) return follow()
    requested = view = null
    pinned = key
    show()
  }

  function select(id) {
    const index = entries.findIndex(e => e.step.id === id)
    if (index < 0) {
      requested = id
      return
    }
    pick(entries[index].key)
    steps.reveal(index)
  }

  function show() {
    const entry = pinned ? entries.find(row => row.key === pinned)
      : view ? entries.find(row => viewOf(row.step) === view) : current
    const allowed = vm.on && (!head || allows(vm.id, 'Screen'))
    let chosen = view ?? (!pinned && !entry?.asking && head?.touching?.type === 'Screen' ? 'Screen'
      : entry ? viewOf(entry.step) : 'Terminal')
    if (!head) chosen = 'Screen'
    if (chosen === 'Screen' && !allowed) chosen = 'Terminal'
    tabs.show(chosen, allowed, Boolean(head))
    visible(start, !head)
    visible(steps.node, head)
    const showing = chosen === 'Screen'
    screen.show(vm.id, head, showing)
    visible(preview.node, !showing)
    visible(holder.node, !showing && head?.holder)
    const who = head?.holder?.who
    if (!showing) preview.show(vm, entry, chosen, Boolean(view || pinned), who, !head || !items)
    steps.show(entries, entry?.key, who === 'Person')
  }

  function update(sandbox, chat, next) {
    const changed = vm?.id !== sandbox.id || head?.id !== chat?.id
    if (changed) {
      pinned = null
      view = !head && chat && vm?.id === sandbox.id ? 'Screen' : null
      if (head) requested = null
    }
    vm = sandbox
    head = chat
    holder.update(chat)
    if (changed || items !== next || count !== next?.length || revision !== chat?.revision) {
      items = next
      count = items?.length
      revision = chat?.revision
      const asking = chat?.questions?.filter(q => q.step) ?? []
      entries = asking.map(q => ({ key: chat.id + ':ask:' + q.key, step: q.step, asking: true }))
      const all = chat ? items?.length ? items : [...(chat.last ?? [])].reverse() : []
      for (let i = all.length - 1; i >= 0; i--) {
        const step = all[i]
        if (step?.type !== 'Step' || asking.some(q => q.id === step.id)) continue
        entries.push({ key: chat.id + ':' + step.index + ':' + step.id, step })
      }
      const touch = chat?.touching?.type
      const now = touch === 'Command' ? 'Terminal' : touch
      current = entries.find(row => row.asking) ?? entries.find(row => row.step.active && viewOf(row.step) === now)
        ?? entries.find(row => row.step.active) ?? entries[0]
      if (pinned && items?.length && !entries.some(row => row.key === pinned)) pinned = null
    }
    show()
    if (requested != null) select(requested)
  }

  function dispose() {
    screen.dispose()
    entries = []
    head = items = current = requested = null
    node.remove()
  }

  return { node, update, select, dispose }
}
