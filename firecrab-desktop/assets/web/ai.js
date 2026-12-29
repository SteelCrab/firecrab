import { act, attr, button, element, failure, films, foldFilm, icon, mark, newSandbox, request, rows, seenFilm,
  samePage, state, svg, text, visible, words } from './app.js'
import { Film } from './scene.js'
import { playButton } from './scenes.js'
import { chatColumn, composer, showPicker } from './chat.js'
import { workPage, stepIcon } from './work.js'
import { management } from './ai-pages.js'
import { accounts } from './ai-accounts.js'

export function label(key, fields = {}) {
  return words.text[key].replace(/\{([^}]+)\}/g, (match, name) => fields[name] ?? match)
}

export function providerMark(provider, size = 16) {
  return modelMark(provider, '', size)
}

const providers = new Map()
const makers = new Map()
for (const { id, dataset } of document.querySelectorAll('symbol[data-models]')) {
  providers.set(id.slice('film-'.length), id)
  for (const word of dataset.models.split(' ')) if (word) makers.set(word, id)
}

export function modelMark(provider, name, size = 14) {
  const parts = (name ?? '').toLowerCase().split(/[^\p{L}\p{N}]+/u)
  const maker = parts.map(word => makers.get(word) ?? makers.get(word.replace(/\d+$/, ''))).find(Boolean)
  const id = maker ?? providers.get(provider.toLowerCase().replace(/-\d+$/, '')) ?? 'film-custom'
  const mark = svg('svg', { width: size, height: size, viewBox: '0 0 24 24', 'aria-hidden': true, class: 'logo' })
  mark.append(svg('use', { href: '#' + id }))
  return mark
}

export async function action(task, control) {
  if (control?.disabled) return
  if (control) control.disabled = true
  try {
    const result = await request('chat', task)
    if (result.error) failure(result.error)
    else return result
  } catch (error) {
    failure(error.status === 503 ? words.busy : words.changed)
  } finally {
    if (control) control.disabled = false
  }
}

export function chats(id) {
  return state.ai?.vms[id]?.heads ?? []
}

export function touching(vm, type, name) {
  const found = chats(vm).find(h => h.touching?.type === type &&
    (type !== 'Container' || h.touching.kind === 'Container') && (!name || name === h.touching.name))
  if (found?.touching.act === 'restart') return label('scene.update.restart')
  return found?.touching.label
}

export function chatRow(open, list) {
  const title = element('bdi')
  const badge = element('i')
  const row = button(element('span', '', title), (_, node) => {
    if (node.head) open(node.head.vm, node.head.id)
    else list(node.vm, node)
  }, 'side-row side-chat')
  row.append(badge)
  row.update = item => {
    row.vm = item.vm
    row.head = item.head
    const head = item.head
    if (!head) {
      const count = item.count.toLocaleString(words.lang)
      text(title, '+' + count)
      row.classList.add('side-chats-more')
      row.title = label('sidebar.chats', { count })
      attr(row, 'aria-label', row.title)
    } else {
      if (!row.querySelector('svg')) row.prepend(providerMark(head.provider, 13))
      text(title, head.title)
      badge.dataset.tone = head.activity
      attr(row, 'aria-label', [head.title, head.line].filter(Boolean).join(' · '))
      attr(row, 'aria-current', item.selected)
    }
  }
  return row
}

function presetIcon(d) {
  const node = svg('svg', { width: 16, height: 16, viewBox: '0 0 24 24', 'aria-hidden': true })
  node.append(svg('path', { d, 'stroke-width': 1.6 }))
  return node
}

function popup(anchor, choices, title) {
  const node = element('div', 'ai-picker')
  attr(node, 'role', 'dialog')
  attr(node, 'aria-label', title ?? label('ai.chat'))
  for (const { title, note, mark, run, selected } of choices) {
    const entry = button(element('span', '', element('bdi', '', title)), () => {
      node.hidePopover()
      run()
    })
    if (note) entry.firstChild.append(element('small', '', note))
    if (mark) entry.prepend(mark)
    if (selected != null) attr(entry, 'aria-pressed', selected)
    if (selected) entry.append(icon('check'))
    if (selected == null) entry.classList.add('picker-last')
    node.append(entry)
  }
  const parent = anchor.closest('.chat-compose') ?? document.body
  parent.append(node)
  showPicker(anchor, node)
}

export function illustration(key, node, open, trigger) {
  const name = key.split('/')[1]
  const pair = [films.scenes[key], films.scenes['use/' + name]].filter(Boolean)
  if (!pair.length) return
  return Film.card(node, pair, films.labels, {
    open: state.open_films.includes('scene.' + name) || (open ?? (!state.seen_films.includes('scene.' + name) && !state.folded_films.includes('scene.' + name))),
    trigger, fold: foldFilm,
    seen: seenFilm,
  })
}

function newPage(context, select) {
  const entry = composer(context)
  const pick = element('select')
  attr(pick, 'aria-label', words.tabs)
  pick.onchange = () => {
    const message = entry.node.querySelector('textarea').value
    select(pick.value)
    if (message) entry.set(message)
  }
  const folder = element('input', 'path')
  attr(folder, 'aria-label', label('keys.folder'))
  folder.oninput = () => context.setFolder(folder.value)
  const where = element('div', 'ai-where', pick, icon('folder'), folder)
  const title = element('h1')
  const note = element('p', 'ai-off')
  const suggestions = element('div', 'ai-suggestions')
  for (const [icon, suffix] of [['Terminal', 'contents'], ['File', 'disk'], ['Container', 'stopped']]) {
    const task = label('ai.suggest.' + suffix)
    const choice = button(stepIcon(icon), () => entry.set(task))
    choice.append(task)
    suggestions.append(choice)
  }
  const node = element('section', 'ai-new', element('header', 'film-title', title), note, entry.node, where, suggestions)
  function update(vm) {
    rows(pick, state.vms, v => v.id, id => {
      const option = element('option')
      option.value = id
      option.update = v => text(option, v.name)
      return option
    })
    pick.value = vm.id
    mark(where, vm, 15)
    text(title, label('ai.new_title', { vm: vm.shortName }))
    visible(note, !vm.on)
    text(note, vm.opening ? words.TURNING_ON : label('ai.sandbox_off', { vm: vm.shortName }))
    if (folder !== document.activeElement) folder.value = context.folder()
    entry.update(vm, null)
  }
  requestAnimationFrame(entry.focus)
  return { node, update, dispose: entry.dispose }
}

export const pages = { 'ai/all': 'ai.all', 'ai/ctl': 'scene.ctl.title', 'ai/acct': 'ai.accounts' }

function aiPage(context, page, vm) {
  const node = element('section', 'ai-page')
  const fresh = page === 'ai/new'
  const scene = element('div', 'ai-scene')
  let body, shown, stop, trigger
  if (!fresh) {
    const title = element('header', 'ai-head', element('h1', '', label(pages[page])))
    if (page === 'ai/acct') title.firstChild.title = label('ai.sandbox_keys')
    if (page === 'ai/all') title.append(button(label('ai.new_chat'), () => context.newChat(vm?.id), 'button strong'))
    node.append(title)
  }
  if (!state.ai) node.append(element('p', '', label('guest.elsewhere')))
  else if (fresh && !vm) node.append(button(words.NEW, byKey => newSandbox(byKey), 'button strong'))
  else {
    if (fresh) body = newPage(context, context.newChat)
    else if (page === 'ai/acct') body = accounts(context)
    else body = management(context)
    node.append(body.node)
    trigger = playButton(node.querySelector('header'))
    node.append(scene)
  }
  function update(vm, setup) {
    if (!body) return
    if (page === 'ai/acct') body.update(setup?.vm, setup?.provider)
    else if (fresh) body.update(vm)
    else body.update(page, vm)
    if (shown === films) return
    stop?.()
    scene.replaceChildren()
    shown = films
    stop = illustration(fresh ? 'ai/all' : page, scene, fresh ? false : undefined, trigger)
  }
  return { node, update, dispose() { stop?.(); body?.dispose() } }
}

function screenStarted(watch, head, items) {
  if (!watch || watch.id !== head.id || !head.loaded) return false
  // Ignore steps that arrived with an old transcript. A short action can finish between updates.
  watch.from ??= head.count
  const used = item => item.screen && item.index >= watch.from
  return head.touching?.type === 'Screen' || head.last.some(used) || items.some(used)
}

export function agents({ desk, main, choose, manage, render, previous }) {
  const openVMs = previous?.openVMs ?? new Set()
  const selected = previous?.selected ?? new Map()
  const folders = previous?.folders ?? new Map()
  let scopeVM
  const pickedProviders = previous?.pickedProviders ?? new Map()
  let draftVM = previous?.draftVM
  let page, current, chosen, head, section, pending, work, column, area, setup, guest, loading
  let nextLoad = 0, timer, earlier
  const watch = new Map()
  const tabs = previous?.tabs ?? new Map()
  const ground = button('', close, 'chat-ground')
  attr(ground, 'aria-label', words.CLOSE)
  const banner = element('div', 'ai-banner')
  desk.append(ground)
  main.before(banner)
  const byId = id => state.vms?.find(vm => vm.id === id)
  const agent = (id, name) => state.ai?.vms[id]?.agents.find(a => a.provider === name)
  const context = {
    open, close, newChat, list, rights, send, agent, help, ready,
    images: () => manage('image'),
    hasOlder: () => Boolean(guest?.start),
    older: () => load(true),
    tabs,
    picked: vm => watch.delete(vm),
    async work(target) {
      const vm = current.id, page = work
      page?.picture(target)
      tabs.delete(vm)
      if (desk.classList.contains('chat-over')) openVMs.delete(vm)
      await choose(vm, 'work')
      if (!page && current?.id === vm && current.on) work?.picture(target)
    },
    guide(key) {
      const dialog = element('dialog', 'ai-guide')
      const root = element('div')
      const head = element('header', 'film-title')
      dialog.append(head, root, button(words.CLOSE, () => dialog.close(), 'button'))
      document.body.append(dialog)
      dialog.showModal()
      const stop = illustration(key, root, true, playButton(head))
      dialog.onclose = () => { stop?.(); dialog.remove() }
    },
    selectProvider(name, vm) { pickedProviders.set(vm, name); render() },
    provider: vm => pickedProviders.get(vm) ?? chats(vm)[0]?.provider ?? 'Codex',
    rightsProvider: vm => chooseHead(vm)?.provider ?? pickedProviders.get(vm),
    folder: () => folders.get(draftVM) ?? '/root',
    setFolder: value => folders.set(draftVM, value),
    setup(vm, provider) {
      setup = { vm, provider, page, id: head?.id }
      manage('ai/acct')
    },
  }

  function chooseHead(vm) {
    const all = chats(vm)
    return all.find(h => h.id === selected.get(vm)) ?? all[0]
  }

  function list(vm, node) {
    const items = chats(vm).map(h => ({
      title: h.title, note: h.line, mark: providerMark(h.provider), selected: h.id === head?.id,
      run: () => open(vm, h.id),
    }))
    items.push({ title: label('ai.new_chat'), mark: icon('plus'), run: () => newChat(vm) })
    popup(node, items)
  }

  function rights(vm, node) {
    const changes = state.ai.vms[vm].rights
    const marks = {
      LookOnly: 'M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z',
      Ask: 'M12 3 4 6v5q0 6 8 10 8-4 8-10V6ZM10 10a2 2 0 1 1 3 2l-1 1m0 3v.1',
      Approve: 'M12 3 4 6v5q0 6 8 10 8-4 8-10V6ZM9 12l2 2 4-5',
      All: 'M4 10h16v11H4zM8 10V7a4 4 0 0 1 8 0M12 14v3',
    }
    const items = changes.presets.map(p => ({
      title: p.label, note: p.about, selected: p.preset === changes.preset, mark: presetIcon(marks[p.preset]),
      run: () => action({ op: 'rights', vm, preset: p.preset }),
    }))
    items.push({ title: label('ai.scope.custom'), mark: icon('right'), run() {
      scopeVM = vm
      manage('ai/ctl')
    } })
    popup(node, items, label('scene.ctl.title'))
  }

  function help(chat) {
    const type = chat.end.help
    if (type === 'TurnOn') return act('start', { vm: chat.vm })
    if (type === 'Install' || type === 'Login') return context.setup(chat.vm, chat.provider)
    if (type === 'Folder') return newChat(chat.vm)
    if (chat.unsent && chat.waiting.length) return action({ op: 'sendWaiting', chat: chat.id, expected: chat.waiting[0] })
    open(chat.vm, chat.id)
  }

  function ready(vm, provider) {
    if (setup?.vm !== vm || setup?.provider !== provider) return
    const resume = setup
    setup = null
    queueMicrotask(() => {
      if (page !== 'ai/acct') return
      if (resume.page === 'ai/new') newChat(vm)
      else open(vm, resume.id)
    })
  }

  function newChat(vm) {
    draftVM = vm
    manage('ai/new')
  }

  async function send(vm, chat, draft) {
    const here = samePage()
    if (!vm.on) {
      if (pending || vm.opening) return false
      const ok = await act('start', { vm: vm.id })
      if (ok === undefined) return false
      const on = byId(vm.id)?.on || await new Promise(resolve => {
        const timeout = setTimeout(() => pending?.finish(false), 65000)
        pending = { vm: vm.id, finish(answer) { clearTimeout(timeout); pending = null; resolve(answer) } }
      })
      if (!on) return false
    }
    const reply = await action(chat ? { op: 'say', chat: chat.id, text: draft.text }
      : { op: 'start', vm: vm.id, ...draft })
    if (!reply || reply.needsOn) return false
    if (reply.chat && here() && (column || page === 'ai/new')) open(vm.id, reply.chat)
    return Boolean(chat || reply.chat)
  }

  function watchScreen(vm) {
    const target = chooseHead(vm)
    watch.set(vm, { id: selected.get(vm) ?? target?.id, from: target?.loaded ? target.count : null })
  }

  function open(vm, chat) {
    openVMs.add(vm)
    if (chat) selected.set(vm, chat)
    watchScreen(vm)
    choose(vm)
  }

  function close() {
    if (!current || !openVMs.delete(current.id)) return false
    render()
    return true
  }

  function toggle() {
    if (!chosen) return
    if (!state.ai) return failure(label('guest.elsewhere'))
    if (page !== 'sandbox') return open(chosen.id)
    if (close()) return
    openVMs.add(current.id)
    watchScreen(current.id)
    render()
    column?.focus()
  }

  async function load(older = false) {
    const data = guest
    if (!data || (older && !data.start) || !head?.loaded) return
    if (older) earlier = data
    if (loading || timer) return
    const wait = nextLoad - performance.now()
    if (wait > 0) {
      timer = setTimeout(() => { timer = null; load() }, Math.ceil(wait))
      return
    }
    older = earlier === data
    earlier = null
    if (!older && data.revision === head.revision) return
    loading = true
    nextLoad = performance.now() + 101
    const revision = head.revision
    try {
      const read = { op: 'items', vm: head.vm, chat: head.id }
      if (older) read.before = data.start
      const result = await request('chat', read)
      if (data !== guest) return
      const { start, items } = result
      if (older) {
        data.items = items.concat(data.items)
        data.start = start
      } else {
        const offset = start - data.start
        const next = items.map((item, index) => {
          const old = data.items[offset + index]
          return old && JSON.stringify(old) === JSON.stringify(item) ? old : item
        })
        data.items = offset >= 0 && offset <= data.items.length ? data.items.slice(0, offset).concat(next) : next
        data.start = result.count - data.items.length
        data.revision = result.revision
      }
      draw()
    } catch (error) {
      if (data === guest && error.status !== 409) failure(words.changed)
    } finally {
      loading = false
      if (guest !== data || earlier || older || revision !== head?.revision) load()
    }
  }

  function draw() {
    if (!current) return
    const items = guest?.items ?? []
    column?.update(current, head, items)
    if (section === 'work') work.update(current, head)
    if (head && column && screenStarted(watch.get(current.id), head, items)) {
      watch.delete(current.id)
      if (section !== 'work' && !tabs.has(current.id)) choose(current.id, 'work')
    }
  }

  function update(active, vm, tab, pointer) {
    if (pending) {
      const started = byId(pending.vm)
      if (started?.on || !started || started.error) pending.finish(Boolean(started?.on))
    }
    const here = active === 'sandbox' && vm
    if (here && openVMs.has(vm.id) && !chats(vm.id).length) draftVM = vm.id
    const visibleChat = here && openVMs.has(vm.id) && Boolean(state.ai)
    const wasOpen = Boolean(column)
    if (!visibleChat && column) {
      column.dispose()
      column.node.remove()
      column = null
    } else if (visibleChat && !column) {
      column = chatColumn(context)
      desk.append(column.node)
    }
    desk.classList.toggle('has-chat', Boolean(column))
    if (page !== active) {
      area?.dispose()
      area = null
      if (active !== 'ai/acct') setup = null
    }
    page = active
    chosen = vm
    current = here || null
    section = here ? tab : null
    head = here ? chooseHead(vm.id) : null
    if (head && (column || section === 'work')) selected.set(vm.id, head.id)
    if (section !== 'work' && work) { work.dispose(); work = null }
    if (section === 'work') {
      work ??= workPage(context, pointer)
      if (main.firstChild !== work.node) main.replaceChildren(work.node)
    }
    const wanted = (column || work) && head
    if (guest?.id !== wanted?.id) {
      guest = wanted ? { id: wanted.id, start: 0, items: [] } : null
      if (wanted && !wanted.loaded) action({ op: 'open', chat: wanted.id, vm: wanted.vm })
    }
    if (guest && head.loaded && head.revision !== guest.revision) load()
    draw()
    if (column && !wasOpen) column.focus()
    if (active.startsWith('ai/')) {
      const target = active === 'ai/new' ? draftVM : active === 'ai/ctl' ? scopeVM : null
      const sandbox = byId(target) ?? vm
      scopeVM = null
      area ??= aiPage(context, active, sandbox)
      if (main.firstChild !== area.node) main.replaceChildren(area.node)
      area.update(sandbox, setup)
    }
    const ask = active !== 'ai/all' && active !== 'guide' && (state.vms ?? [])
      .flatMap(vm => chats(vm.id))
      .find(h => h.questions.length && (!column || h.id !== head?.id))
    const name = ask && byId(ask.vm)?.name
    if (!name) {
      banner.replaceChildren()
      return
    }
    const question = ask.questions[0]
    const key = JSON.stringify([ask.vm, ask.id, question.id, question.title, name])
    if (banner.firstChild?.key === key) return
    const row = button(providerMark(ask.provider), () => open(ask.vm, ask.id))
    row.key = key
    row.append(element('bdi', '', name), element('span', 'ask-text', question.title),
      element('span', 'button', label('word.open')))
    row.title = question.title
    banner.replaceChildren(row)
  }

  return {
    update, open, list, close, toggle, selected, openVMs, folders, tabs, picked: context.picked,
    get draftVM() { return draftVM },
    pickedProviders,
    chosen: id => chooseHead(id)?.id,
    dispose() {
      pending?.finish(false)
      guest = earlier = null
      clearTimeout(timer)
      work?.dispose()
      area?.dispose()
      column?.dispose()
      column?.node.remove()
      ground.remove()
      banner.remove()
      desk.classList.remove('has-chat')
    },
  }
}
