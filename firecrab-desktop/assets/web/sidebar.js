import { act, attr, button, closeMenu, element, enabled, failure, iconButton, mark, move,
  newSandbox, remedies, request, rows, state, svg, text, visible, words } from './app.js'
import { attachMenu, flip as flipPower } from './controls.js'
import { agents, chats, chatRow, pages, touching } from './ai.js'
import { podbagMark } from './icons.js'
import { edge } from './edge.js'
import { updateCard } from './updater.js'
import { commandPage } from './commands.js'
import { cancelCheck } from './guest-actions.js'
import { inside, count } from './inside.js'
import { kernelIcon } from './kernels.js'
import { kernelPage } from './kernel-page.js'
import { imagesPage } from './sandbox-images.js'
import { usagePage } from './usage.js'
import { showMeter } from './meter.js'
import { sshPage } from './ssh.js'
import { scene } from './scenes.js'
import { terminalPage } from './terminal.js'

const signs = {
  chat: 'M5 4h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-7l-5 4v-4H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z',
  usage: 'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z',
  'ai/all': 'M4 5.5h.1M9 5.5h11M4 12h.1M9 12h11M4 18.5h.1M9 18.5h11',
  'ai/ctl': 'M12 3 4 6v5q0 6 8 10 8-4 8-10V6zM9 12l2 2 4-5',
  'ai/acct': 'M14 8a4 4 0 1 0-8 0 4 4 0 0 0 8 0ZM3 20q0-5 7-5t7 5M17 5q5 3 0 6m1 4q3 1 3 5',
  more: 'M5 9l7 7 7-7',
  toggle: 'M3 5h18v14H3zM9 5v14',
  search: 'M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0ZM15 15l6 6',
  ssh: 'M2.5 12a5 5 0 1 0 10 0 5 5 0 1 0-10 0M12.5 12h9m-1 0v4m-4-4v3',
  apps: 'M3 4h18v16H3zM3 9h18M6 6.5h.1M9 6.5h.1',
  kernel: kernelIcon,
  image: 'M12 3 3.5 7.5v9L12 21l8.5-4.5v-9zM3.5 7.5 12 12l8.5-4.5M12 12v9',
  network: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM3 12h18M12 3c-5 5-5 13 0 18 5-5 5-13 0-18Z',
  volume: 'M5 6c0-4 14-4 14 0s-14 4-14 0v12c0 4 14 4 14 0V6M5 12c0 4 14 4 14 0',
  schedule: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM12 7v5l3 2',
  host: 'M4 4h16v6H4zM4 14h16v6H4zM7 7h.1M7 17h.1',
  service: 'M3 7h11m4 0h3M16 4v6M3 17h3m4 0h11M8 14v6',
  check: 'M4 12l5 5L20 6',
  update: 'M12 20V4M6 10l6-6 6 6',
}

function destination(page) {
  return Object.keys(pages).find(key => pages[key] === page) ?? (page === 'ai.scope' ? 'ai/ctl' : page)
}

export function sign(key) {
  if (key === 'containers') return podbagMark(15, true)
  const node = svg('svg', { width: 15, height: 15, viewBox: '0 0 24 24', 'aria-hidden': true })
  node.append(svg('path', { d: signs[key] ?? signs[destination(key)], 'stroke-width': 1.6 }))
  return node
}

function chatWidth(wish, total, side, page) {
  return Math.max(304, Math.min(Math.round(wish), 640, total - side - page))
}

function resize(desk, side, toggle, phone, signal) {
  const rules = words.edge
  const { dragged, shown, step } = edge(rules)
  const handle = element('div', 'handle')
  handle.tabIndex = 0
  handle.title = words.text['sidebar.handle']
  attr(handle, 'role', 'separator')
  attr(handle, 'aria-label', handle.title)
  attr(handle, 'aria-orientation', 'vertical')
  attr(handle, 'aria-valuemin', rules.strip)
  attr(handle, 'aria-valuemax', rules.max)
  attr(handle, 'aria-controls', side.id)
  const ground = element('div', 'ground')
  side.after(handle, ground)
  const divider = element('div', 'handle chat-edge')
  divider.tabIndex = 0
  divider.title = words.text['ai.chat.handle']
  attr(divider, 'role', 'separator')
  attr(divider, 'aria-label', divider.title)
  attr(divider, 'aria-orientation', 'vertical')
  attr(divider, 'aria-valuemin', 304)
  desk.append(divider)
  let chatWish = state.chatWidth, chatSaved = chatWish, moving, saving, available, size
  const page = desk.querySelector('#page')
  let wish = state.sidebar, saved = wish, drag, animation, pending
  const rtl = document.documentElement.dir === 'rtl'
  const fromStart = x => rtl ? innerWidth - x : x

  function drawer(open) {
    desk.classList.toggle('drawer', open)
    page.inert = open
    attr(phone, 'aria-expanded', open)
    if (open) toggle.focus()
    else if (side.contains(document.activeElement)) phone.focus()
  }
  let chat
  function paint(animate = false) {
    const mobile = innerWidth < rules.phone
    if (!mobile && desk.classList.contains('drawer')) drawer(false)
    chat = desk.classList.contains('has-chat')
    const overlay = chat && innerWidth < rules.strip + 304 + rules.page
    desk.classList.toggle('chat-over', overlay)
    const fit = shown(wish, innerWidth)
    if (chat && innerWidth < fit.width + 304 + rules.page) fit.narrow = true
    const width = fit.narrow ? rules.strip : fit.width
    clearTimeout(animation)
    desk.classList.toggle('slide', animate)
    if (animate) animation = setTimeout(() => desk.classList.remove('slide'), 150)
    desk.style.setProperty('--side', (mobile ? 0 : width) + 'px')
    desk.classList.toggle('strip', fit.narrow && !mobile)
    desk.classList.toggle('phone', mobile)
    available = chatWidth(640, innerWidth, width, rules.page)
    size = Math.min(available, chatWish)
    desk.style.setProperty('--chat-width', size + 'px')
    attr(divider, 'aria-valuenow', size)
    attr(divider, 'aria-valuemax', available)
    attr(handle, 'aria-valuenow', width)
    attr(toggle, 'aria-expanded', !fit.narrow || mobile)
  }

  async function saveChat(width) {
    chatWish = Math.max(304, Math.min(available, width))
    paint()
    const change = saving = act('chatWidth', { width: chatWish })
    const result = await change
    if (saving !== change) return
    saving = null
    if (result === undefined) chatWish = state.chatWidth
    else chatSaved = chatWish
    paint()
  }
  divider.ondblclick = () => saveChat(304)
  divider.onkeydown = e => {
    switch (e.key) {
      case 'Enter':
      case 'Home': saveChat(304); break
      case 'End': saveChat(640); break
      case 'ArrowLeft':
      case 'ArrowRight': saveChat(size + ((e.key === 'ArrowLeft') !== rtl ? rules.step : -rules.step)); break
      default: return
    }
    e.preventDefault()
  }
  divider.onpointerdown = e => {
    if (e.button || !e.isPrimary) return
    moving = { id: e.pointerId, x: fromStart(e.clientX), size, before: chatWish }
    divider.setPointerCapture(e.pointerId)
    desk.classList.add('dragging')
  }
  divider.onpointermove = e => {
    if (moving?.id !== e.pointerId) return
    const diff = fromStart(e.clientX) - moving.x
    if (!moving.changed && Math.abs(diff) < 3) return
    moving.changed = true
    chatWish = Math.min(available, Math.max(304, Math.round(moving.size - diff)))
    paint()
  }
  divider.onlostpointercapture = e => {
    if (moving?.id !== e.pointerId) return
    const { before, changed } = moving
    moving = null
    desk.classList.remove('dragging')
    if (changed && e.type !== 'pointercancel') saveChat(chatWish)
    else { chatWish = before; paint() }
  }
  divider.onpointercancel = divider.onlostpointercapture

  async function save(next, animate = false) {
    wish = next
    paint(animate)
    const change = pending = act('sidebar', wish)
    const answer = await change
    if (pending !== change) return
    pending = null
    if (answer === undefined) wish = state.sidebar
    else saved = wish
    paint(animate)
  }

  function flip(byKey) {
    if (desk.classList.contains('phone')) return drawer(!page.inert)
    save({ ...wish, narrow: !wish.narrow }, !byKey)
  }
  ground.onclick = () => drawer(false)
  handle.ondblclick = () => flip(false)
  handle.onkeydown = event => {
    let next
    switch (event.key) {
      case 'Home': next = { ...wish, narrow: true }; break
      case 'End': next = { width: rules.max, narrow: false }; break
      case 'Enter': next = { ...wish, narrow: !wish.narrow }; break
      case 'ArrowLeft':
      case 'ArrowRight': next = step(wish, (event.key === 'ArrowRight') !== rtl ? rules.step : -rules.step); break
      default: return
    }
    event.preventDefault()
    save(next)
  }
  handle.onpointerdown = event => {
    if (event.button || !event.isPrimary) return
    const box = handle.getBoundingClientRect()
    drag = { id: event.pointerId, start: event.clientX, offset: fromStart(event.clientX) - fromStart(box.left + box.width / 2), before: wish }
    handle.setPointerCapture(drag.id)
    desk.classList.add('dragging')
    desk.classList.remove('slide')
  }
  handle.onpointermove = event => {
    if (drag?.id !== event.pointerId || (event.clientX === drag.start && !drag.moved)) return
    drag.moved = true
    wish = dragged(wish, fromStart(event.clientX) - drag.offset, innerWidth)
    paint()
  }
  handle.onlostpointercapture = event => {
    if (drag?.id !== event.pointerId) return
    const { moved, before } = drag
    drag = null
    desk.classList.remove('dragging')
    if (moved && event.type !== 'pointercancel') save(wish)
    else { wish = before; paint() }
  }
  handle.onpointercancel = handle.onlostpointercapture
  window.addEventListener('resize', () => paint(), { signal })
  paint()
  return {
    flip,
    close() {
      if (!page.inert) return false
      drawer(false)
      return true
    },
    update() {
      if (chat !== desk.classList.contains('has-chat')) paint()
      if (!saving && !moving && state.chatWidth !== chatSaved) {
        chatWish = chatSaved = state.chatWidth
        paint()
      }
      const latest = state.sidebar
      if (pending || drag || (latest.width === saved.width && latest.narrow === saved.narrow)) return
      saved = wish = latest
      paint()
    },
    dispose() {
      clearTimeout(animation)
      page.inert = false
      divider.remove()
      handle.remove()
      ground.remove()
    },
  }
}

function statusOf(vm) {
  if (vm.error) return words.text['sidebar.error']
  return vm.running ? words.text['scene.service.on'] : vm.state
}

function sidebarChats(heads, open) {
  const rank = h => h.priority ? 0 : h.id === open ? 1 : 2
  return [...heads].sort((a, b) => rank(a) - rank(b)).slice(0, 3)
}

function sidebarTip(event) {
  const row = event.target.closest('button')
  if (!row || row.classList.contains('side-chats-more')) return
  const label = row.querySelector('.side-label, .side-chat bdi, :scope:not(.side-chat) > span') ??
    (row.matches('.update-card button:not(.icon)') ? row : null)
  if (!label) return
  const clipped = !label.getClientRects().length || label.scrollWidth > label.clientWidth
  row.title = clipped ? row.getAttribute('aria-label') || label.textContent : ''
}

function sandboxRow(id, choose) {
  const name = element('bdi', 'side-label')
  const status = element('span', 'side-state')
  const row = button(name, () => choose(id), 'side-row')
  row.append(status)
  const wrap = element('div', 'vm-row', row)
  attachMenu(wrap, id)
  wrap.update = vm => {
    wrap.updateMenu(vm.name)
    mark(row, vm, 15)
    text(name, vm.name)
    attr(row, 'aria-label', vm.name + ' · ' + vm.state)
    status.classList.toggle('running', vm.running && !vm.error)
    status.classList.toggle('attention', vm.error)
    status.title = statusOf(vm)
  }
  return wrap
}

function hasWork(vm) {
  return Boolean(vm)
}

function sections(choose) {
  const title = element('bdi')
  const status = element('span', 'sandbox-status')
  const list = element('div', 'sections')
  attr(list, 'role', 'tablist')
  attr(list, 'aria-label', words.text['sidebar.sections'])
  let current
  for (const [key, label] of [['work', 'ai.work'], ['overview', 'sidebar.overview'],
    ['terminal', 'group.terminal.name'], ['containers', 'sidebar.containers'],
    ['images', 'group.image.name'], ['apps', 'sidebar.apps']]) {
    const tab = button(words.text[label], byKey => choose(current.id, key, !byKey))
    tab.key = key
    tab.append(element('small', !['work', 'overview'].includes(key) ? 'count' : ''))
    attr(tab, 'role', 'tab')
    attr(tab, 'aria-controls', 'sandbox')
    list.append(tab)
  }
  list.onkeydown = event => {
    const next = move(event, Array.from(list.children).filter(tab => !tab.hidden), 'ArrowLeft', 'ArrowRight')
    if (next) { next.click(); next.focus() }
  }
  const power = button('', (byKey, node, clicks) => flipPower(current, byKey, clicks), 'row-switch')
  attr(power, 'role', 'switch')
  const terminal = button(words.TERMINAL, (_, node, clicks) => {
    if (clicks < 2) act('terminal', { vm: current.id }, node)
  }, 'button strong')
  const name = element('div', 'sandbox-name', title, power, status)
  const controls = element('div', 'sandbox-actions', terminal)
  const node = element('header', 'sandbox-head', name, element('div', 'section-line', list, controls))
  return {
    node,
    update(vm, active) {
      visible(node, vm)
      if (!vm) return
      current = vm
      mark(name, vm, 17)
      text(title, vm.shortName)
      title.title = vm.name
      const moving = vm.progress || vm.moving
      const message = [vm.progress ?? statusOf(vm), vm.step].filter(Boolean).join(' · ')
      text(status, message)
      status.classList.toggle('attention', vm.error)
      power.title = words.text['controls.power'].replace('{name}',vm.name).replace('{state}',message)
      attr(power, 'aria-label', power.title)
      attr(power, 'aria-checked', vm.switch.on)
      attr(power, 'aria-disabled', !vm.switch.enabled)
      power.classList.toggle('moving', vm.switch.moving)
      for (const tab of list.children) {
        if (tab.key === 'work') visible(tab, hasWork(vm))
        const type = { containers: 'Container', apps: 'App' }[tab.key]
        tab.classList.toggle('agent-here', Boolean(type && touching(vm.id, type)))
        const selected = tab.key === active
        attr(tab, 'aria-selected', selected)
        tab.tabIndex = selected ? 0 : -1
        const n = ['work', 'overview'].includes(tab.key) ? null
          : tab.key === 'terminal' ? vm.terminals?.rows.length || null : count(vm.id, tab.key)
        text(tab.lastChild, n == null ? '' : String(n))
      }
      visible(controls, active !== 'overview' && active !== 'terminal' && !moving)
      text(terminal, vm.opening ? words.TURNING_ON : vm.off ? words.ON_AND_TERMINAL : words.TERMINAL)
      enabled(terminal, vm.can.terminal)
    },
  }
}

const tabId = sessionStorage.getItem('tab') || crypto.randomUUID()
sessionStorage.setItem('tab', tabId)
// A duplicate tab inherits sessionStorage but has a separate keyboard.
const viewerId = crypto.randomUUID()
export function tabHeaders(path = '') {
  return { 'X-Firecrab-Tab': path === 'screen' || path.startsWith('screen?') ? viewerId : tabId }
}

let queue = Promise.resolve()
function navigate(page, fields) {
  const next = queue.then(() => request('nav', { page, ...fields }))
  queue = next.catch(() => {})
  return next
}

export function looked() { return queue }

let looking = {}, chatVM = null
export function chatContainer(vm) {
  if (chatVM === vm) return
  chatVM = vm
  if (looking?.page === 'sandbox') look(looking, true)
}
function look(fields, force = false) {
  if (!force && JSON.stringify(fields) === JSON.stringify(looking)) return
  if (looking && ['vm', 'page', 'tab'].some(key => fields[key] !== looking[key])) cancelCheck()
  looking = fields
  const extra = chatVM && fields.page === 'sandbox' && fields.vm === chatVM
  const body = document.hidden ? {} : extra ? { ...fields, chatContainer:true } : fields
  queue = queue.then(() => request('look', body)).catch(() => {
    if (looking === fields && !document.hidden) looking = null
  })
}
document.addEventListener('visibilitychange', () => look(looking ?? {}, true))
window.addEventListener('pagehide', () => { if (!document.hidden) request('look', {}).catch(() => {}) })
window.addEventListener('pageshow', event => { if (event.persisted) look(looking ?? {}, true) })

function pageName(key, items) {
  if (key === 'usage') return words.text['usage.all']
  if (key === 'search') return words.FIND_COMMAND
  if (key === 'ai/new') return words.text['ai.new_chat']
  return items.find(item => item.key === key)?.name ?? words.COMMANDS
}

export function sidebar({ bar, menu, main, select, render, previous }) {
  const events = new AbortController()
  const { signal } = events
  const desk = document.getElementById('desk')
  const t = words.text
  const toggle = button(sign('toggle'), key => size.flip(key), 'icon')
  toggle.title = t['sidebar.toggle']
  attr(toggle, 'aria-label', toggle.title)
  const sample = () => element('small', 'sample', state.sample ?? '')
  const crab = element('img')
  crab.src = '/icon.png'
  crab.alt = ''
  crab.width = crab.height = 18
  const top = element('div', 'side-top', crab, element('b', '', 'Firecrab'), sample(), toggle)
  const mac = /Mac|iPhone|iPad/.test(navigator.platform)
  const search = button(sign('search'), () => manage('search'), 'side-find')
  search.append(element('span', '', words.FIND_COMMAND), element('kbd', '', t[mac ? 'sidebar.shortcut_mac' : 'sidebar.shortcut']))
  attr(search, 'aria-label', words.FIND_COMMAND)
  const add = iconButton('plus', words.NEW, key => { size.close(); newSandbox(key) })
  const heading = element('div', 'side-caption', words.tabs, add)
  const usage = button(sign('usage'), () => manage('usage'), 'side-row usage-link')
  usage.append(element('span', 'side-label', t['usage.all']))
  attr(usage, 'aria-label', t['usage.all'])
  usage.title = t['usage.all']
  const vms = element('div', 'side-vms')
  let expanded = false
  const all = button('', () => {
    expanded = true
    render()
  }, 'side-all')
  const creating = element('span', 'side-making')
  const groups = element('div', 'side-groups')
  const moreLabel = element('span')
  const more = button(sign('more'), (_, node) => act('manageMore', { open: !state.manageMore }, node), 'side-row')
  more.append(moreLabel)
  const toggleGroups = element('div', 'side-more', more)
  const management = element('div', 'side-caption side-manage', element('span', '', t['sidebar.manage']))
  const extra = element('div', 'side-groups')
  const aiGroup = element('div', 'side-groups side-ai')
  const scroll = element('div', 'side-scroll', heading, usage, vms, all, creating,
    element('div', 'side-caption', t['sidebar.ai']), aiGroup, management, groups, toggleGroups, extra)
  function fade() {
    scroll.classList.toggle('above', scroll.scrollTop > 0)
    scroll.classList.toggle('below', scroll.scrollTop + scroll.clientHeight < scroll.scrollHeight - 1)
  }
  const height = new ResizeObserver(fade)
  for (const part of [scroll, vms, aiGroup, groups, extra]) height.observe(part)
  const children = new MutationObserver(fade)
  children.observe(scroll, { childList: true, subtree: true })
  scroll.addEventListener('scroll', fade, { signal })
  menu.firstChild.append(element('span', '', words.MENU))
  const release = updateCard(() => manage('update'))
  const side = element('aside', '', top, search, scroll, release, menu)
  side.id = 'sidebar'
  side.addEventListener('pointerover', sidebarTip, { signal })
  const phone = iconButton('menu', words.MENU, key => size.flip(key))
  phone.classList.add('phone-menu')
  attr(phone, 'aria-controls', side.id)
  desk.prepend(side)
  const size = resize(desk, side, toggle, phone, signal)
  const ai = agents({ desk, main, choose, manage, render, previous: previous?.ai })
  const work = previous?.work ?? new Set()
  const head = sections(choose)
  const talk = button(sign('chat'), ai.toggle, 'talk')
  talk.append(element('span', '', t['ai.chat']), element('kbd', '', t[mac ? 'controls.chat_mac' : 'controls.chat_key']))
  search.after(talk)
  const mobile = button(sign('chat'), ai.toggle, 'talk mobile')
  mobile.append(t['ai.chat'])
  main.before(head.node)
  const guest = inside({ manage, scene, look, section: choose, signal })
  const term = terminalPage({
    render, update: () => manage('update'),
    go: vm => choose(vm, 'terminal'),
    where: () => ({ active, section, vm: shown }),
    back: there => there.active === 'sandbox' ? choose(there.vm, there.section) : manage(there.active),
  })
  let active = previous?.active ?? 'sandbox', section = previous?.section ?? 'overview'
  let commands = previous?.commands, catalog, loading, error, turn = 0
  let ssh, images, kernels, overview, editing = false
  const command = () => active !== 'kernel' && active !== 'image' && active !== 'ssh' && !active.startsWith('ai/') && !['sandbox', 'containers', 'apps', 'usage'].includes(active)
  const badge = sample()

  let pointed, shown, fromUpdate, title
  async function choose(vm, tab, pointer = false) {
    if (tab) ai.picked(vm)
    size.close()
    closeMenu()
    const next = ++turn
    try {
      const answer = await navigate('sandbox', { vm, tab: tab === 'work' ? undefined : tab })
      if (next !== turn || signal.aborted) return
      beforeSearch?.commands?.dispose()
      beforeSearch = null
      active = 'sandbox'
      if (tab === 'work') work.add(vm)
      else if (tab) work.delete(vm)
      pointed = pointer && tab === 'work' ? vm : null
      section = work.has(vm) && hasWork(state.vms?.find(v => v.id === vm)) ? 'work' : answer.tab
      commands?.dispose()
      commands = null
      select(answer.vm)
      window.scrollTo(0, 0)
    } catch {
      if (!signal.aborted) failure(words.changed)
    }
  }

  function groupRow(key) {
    const label = element('span')
    const row = button(sign(key), () => manage(key), 'side-row')
    row.append(label)
    const waiting = element('small', key === 'update' ? 'update-dot' : 'side-waiting')
    if (key === 'ai/all' || key === 'update') row.append(waiting)
    row.update = item => {
      text(label, item.name)
      if (key === 'ai/all') text(waiting, String(state.ai?.waiting || ''))
      if (key === 'update') text(waiting, state.hasUpdate ? '•' : '')
      attr(row, 'aria-label', key === 'update' && state.hasUpdate ? item.name + ' · ' + t['scene.update.new'] : item.name)
      attr(row, 'aria-current', (commands?.current ?? active) === key)
    }
    return row
  }

  async function read() {
    if (loading || !state.commands || signal.aborted) return
    loading = true
    error = null
    try {
      const value = await request('catalog')
      if (signal.aborted) return
      if (value.loading) return setTimeout(read, 160)
      if (value.error) error = { text: value.error, ...value.issue }
      else {
        const translate = !catalog && commands
        catalog = value
        if (command() && active !== 'search' && !catalog.groups.some(item => item.key === active)) {
          active = catalog.groups.some(item => item.key === 'image') ? 'image' : 'search'
          commands?.dispose()
          commands = null
        } else if (translate) commands.language(value, changed, ai.open, visit)
        else commands?.refresh(value)
      }
    } catch (reason) {
      error = { text: reason.status === 503 ? words.busy : words.changed }
    } finally {
      loading = false
    }
    if (!signal.aborted) render()
  }

  function changed(page, path) {
    if (signal.aborted) return
    if (page === 'command') look({ page, tab: path })
    else if (active === 'search') look({ page: 'search' })
    else look({ page: 'manage', tab: active })
    if (page === 'command' || page === 'back') {
      navigate(page, { path }).catch(() => {})
      render()
    }
  }

  let beforeSearch
  function back() {
    if (commands?.back()) return true
    if (!beforeSearch) return false
    const previous = beforeSearch
    beforeSearch = null
    commands?.dispose()
    commands = previous.commands
    active = previous.active
    navigate('back').catch(() => {})
    render()
    window.scrollTo(0, previous.scroll)
    return true
  }

  function visit({ vm, page, place }) {
    if (page === 'back') return back()
    if (place) {
      if (place !== 'new' && (shown || place === 'containers' || place === 'ai' || place === 'accounts' || place === 'ssh-keys')) {
        history.pushState({ feature: true }, '', location.href)
        window.addEventListener('popstate', () => manage('update'), { once: true, signal })
      }
      fromUpdate = place === 'terminal' ? shown : null
      if (place === 'containers') return manage('containers')
      if (place === 'ai') return manage('ai/all')
      if (place === 'accounts') return manage('ai/acct')
      if (place === 'ssh-keys') return manage('ssh')
      if (place === 'new' || !shown) return newSandbox(true)
      if (place === 'chat') return ai.open(shown)
      return choose(shown, place)
    }
    if (vm) return choose(vm)
    if (page === 'sandbox.new') return newSandbox(true)
    if (page === 'ai.new_chat') return manage('ai/new')
    manage(destination(page))
  }

  function manage(key) {
    ++turn
    size.close()
    closeMenu()
    if (key === 'search' && active !== 'search') {
      beforeSearch = { active, commands, scroll: window.scrollY }
      commands = null
    } else if (key !== 'search') {
      beforeSearch?.commands?.dispose()
      beforeSearch = null
    }
    active = key
    if (key === 'usage') navigate(key).catch(() => {})
    if (key === 'ssh' || key === 'image' || key === 'kernel') navigate('manage', { key }).catch(() => {})
    if (command()) {
      if (key === 'search') navigate(key).catch(() => {})
      else navigate('manage', { key }).catch(() => {})
      if (commands) commands.show(key)
    } else {
      commands?.dispose()
      commands = null
    }
    render()
    window.scrollTo(0, 0)
  }

  function update(vm, tabs, guide) {
    if (section === 'work' && (!work.has(vm?.id) || !hasWork(vm))) section = 'overview'
    shown = vm?.id
    const kernelPlace = active === 'sandbox' ? [active, vm?.id, section].join('/') : active
    if (main.kernelPlace && main.kernelPlace !== kernelPlace && (state.kernels?.foot?.accept || state.kernels?.foot?.log || state.vms?.some(v => v.kernel?.updated || v.kernel?.foot?.accept))) {
      act('kernel', { task:{ kind:'leave' } })
    }
    main.kernelPlace = kernelPlace
    const terminals = !guide && active === 'sandbox' && vm && section === 'terminal'
    if (!terminals) term.hide()
    ai.update(guide ? 'guide' : active, vm, section, pointed === vm?.id)
    pointed = null
    size.update()
    release.refresh()
    desk.classList.toggle('plain', guide)
    if ((guide || active !== 'kernel') && kernels) { kernels.dispose(); kernels = null }
    if ((guide || active !== 'image') && images) { images.dispose(); images = null }
    if ((guide || active !== 'ssh') && ssh) { ssh.dispose(); ssh = null }
    if (guide) {
      head.node.hidden = true
      guest.hide()
      look({})
      return
    }
    if (bar.firstChild !== phone) bar.replaceChildren(phone, badge, tabs)
    const chatParent = active === 'sandbox' && vm ? head.node.querySelector('.sandbox-name') : bar
    if (mobile.parentNode !== chatParent) chatParent.append(mobile)
    for (const control of [talk,mobile]) {
      enabled(control, !!vm)
      control.title = vm ? t['ai.chat'] : t['controls.add_first']
      attr(control,'aria-label',control.title)
      attr(control,'aria-pressed',active === 'sandbox' && ai.openVMs.has(vm?.id))
    }
    if (state.commands && !catalog && !loading && !error) read()
    if (!state.commands) {
      catalog = null
      if (command()) {
        commands?.dispose()
        commands = null
        active = 'sandbox'
      }
    }
    visible(search, state.commands)
    attr(search, 'aria-current', (commands?.current ?? active) === 'search')
    visible(usage, state.vms)
    attr(usage, 'aria-current', active === 'usage')
    visible(add, state.vms)
    enabled(add, !state.creating)
    const itemsByVM = []
    const sandboxes = state.vms ?? []
    const displayed = expanded ? sandboxes : sandboxes.filter((s, i) => i < 12 || s.running || s.id === vm?.id)
    visible(all, displayed.length < sandboxes.length)
    text(all, t['sidebar.show_all'].replace('{count}', sandboxes.length.toLocaleString(words.lang)))
    for (const sandbox of displayed) {
      const id = sandbox.id
      itemsByVM.push(sandbox)
      const heads = chats(id)
      const open = active === 'sandbox' && id === vm?.id && (section === 'work' || ai.openVMs.has(id))
        ? ai.chosen(id) : null
      const shown = sidebarChats(heads, open)
      for (const head of shown) itemsByVM.push({ id: 'chat:' + head.id, vm: id, head, selected: open === head.id })
      if (heads.length > shown.length) itemsByVM.push({ id: 'more:' + id, vm: id, count: heads.length - shown.length })
    }
    rows(vms, itemsByVM, item => item.id, id => id.startsWith('chat:') || id.startsWith('more:')
      ? chatRow(ai.open, ai.list) : sandboxRow(id, choose))
    for (const item of vms.children) {
      if (item.classList.contains('side-chat')) continue
      const selected = active === 'sandbox' && item.key === vm?.id
      if (selected && item.getAttribute('aria-current') !== 'true') {
        item.scrollIntoView({ block: 'nearest' })
      }
      attr(item, 'aria-current', selected)
      attr(item.firstChild, 'aria-current', selected)
    }
    showMeter(creating, state.making ?? '', state.makingMeter)
    const items = [{ key: 'containers', name: t['sidebar.containers'] }, { key: 'apps', name: t['sidebar.apps'] },
      { key: 'image', name: t['sidebar.linux_images'] }, { key: 'kernel', name: t['kernels.title'] }, { key: 'ssh', name: t['ssh.title'] }]
    const others = []
    const current = commands?.current ?? active
    visible(toggleGroups, Boolean(catalog))
    enabled(more, Boolean(catalog))
    if (state.manageMore && toggleGroups.parentNode !== management) management.append(toggleGroups)
    if (!state.manageMore && toggleGroups.parentNode === management) groups.after(toggleGroups)
    attr(more, 'aria-expanded', Boolean(state.manageMore))
    text(moreLabel, t[state.manageMore ? 'scene.card.fold' : 'word.more'])
    attr(more, 'aria-label', moreLabel.textContent)
    for (const key of ['network', 'volume', 'schedule', 'host', 'service', 'check', 'update']) {
      const item = catalog?.groups.find(group => group.key === key)
      if (item && (state.manageMore || key === current || (key === 'update' && state.hasUpdate))) others.push(item)
    }
    const aiItems = Object.entries(pages).map(([key, name]) => ({ key, name: t[name] }))
    title = active === 'sandbox' ? vm?.name : pageName(current, [...items, ...aiItems, ...(catalog?.groups ?? [])])
    rows(aiGroup, aiItems, item => item.key, groupRow)
    rows(groups, items, item => item.key, groupRow)
    rows(extra, others, item => item.key, groupRow)
    head.update(active === 'sandbox' ? vm : null, section)
    if (active.startsWith('ai/') || active === 'sandbox' && section === 'work') {
      guest.hide()
      // The screen offers the installed apps of this sandbox.
      look(active === 'sandbox' && vm ? { page: 'sandbox', vm: vm.id, tab: 'apps' } : {})
      main.className = 'agent-page'
      main.id = active === 'sandbox' ? 'sandbox' : 'ai'
      if (active === 'sandbox') attr(main, 'role', 'tabpanel')
      else main.removeAttribute('role')
      return
    }
    if (active === 'kernel') {
      guest.hide()
      look({})
      main.className = 'sandbox-images kernel-page'
      main.id = 'kernels'
      main.removeAttribute('role')
      kernels ??= kernelPage()
      if (main.firstChild !== kernels.node) main.replaceChildren(kernels.node)
      kernels.update()
      return
    }
    if (active === 'usage') {
      guest.hide()
      look({ page: 'usage' })
      main.className = 'usage-page'
      main.id = 'usage'
      main.removeAttribute('role')
      overview ??= usagePage(choose)
      if (main.firstChild !== overview.node) main.replaceChildren(overview.node)
      overview.update()
      return
    }
    if (active === 'image') {
      guest.hide()
      look({})
      main.className = 'sandbox-images'
      main.id = 'sandbox-images'
      main.removeAttribute('role')
      images ??= imagesPage()
      if (main.firstChild !== images.node) main.replaceChildren(images.node)
      images.update()
      return
    }
    if (active === 'ssh') {
      guest.hide()
      look({})
      main.className = 'ssh-page'
      main.id = 'ssh'
      main.removeAttribute('role')
      ssh ??= sshPage()
      if (main.firstChild !== ssh.node) main.replaceChildren(ssh.node)
      ssh.update()
      return
    }
    if (command()) {
      guest.hide()
      main.className = 'commands'
      main.id = 'commands'
      main.removeAttribute('role')
      if (!catalog) {
        if (!error || main.problem !== error || !main.firstChild) {
          main.problem = error
          main.replaceChildren(element('p', '', error?.text ?? words.LOADING))
          if (error) main.append(button(words.TRY_AGAIN, read, 'button'), remedies(error))
        }
      } else if (!commands) {
        commands = commandPage(catalog, changed, ai.open, visit)
        main.replaceChildren(commands.detail)
        commands.show(active)
      } else {
        if (main.firstChild !== commands.detail) main.replaceChildren(commands.detail)
        commands.update()
      }
      return
    }
    if (terminals) {
      guest.hide()
      look({})
      main.className = 'terminal-page'
      main.id = 'sandbox'
      attr(main, 'role', 'tabpanel')
      if (main.firstChild !== term.node) main.replaceChildren(term.node)
      term.show(vm, fromUpdate !== vm.id)
      fromUpdate = null
      return
    }
    if (active === 'sandbox' && (!vm || section === 'overview')) {
      guest.hide()
      look(vm ? { page: 'sandbox', vm: vm.id, tab: 'overview', editing } : {})
      return
    }
    main.className = 'guest'
    main.id = active
    if (active === 'sandbox') attr(main, 'role', 'tabpanel')
    else main.removeAttribute('role')
    if (main.firstChild !== guest.node) main.replaceChildren(guest.node)
    if (active === 'sandbox') guest.show(active, vm.id, section)
    else guest.show(active)
  }
  return {
    get active() { return active },
    get title() { return title },
    get turn() { return turn },
    get section() { return section },
    get commands() { return commands },
    editing(value) {
      if (editing === value) return
      editing = value
      if (looking?.tab === 'overview') look({ ...looking, editing })
    },
    get overview() { return active === 'sandbox' && section === 'overview' },
    ai, work, choose, manage, update, read, back, flip: size.flip,
    close: () => size.close() || desk.classList.contains('chat-over') && ai.close(),
    dispose() {
      events.abort()
      beforeSearch?.commands?.dispose()
      height.disconnect()
      children.disconnect()
      ai.dispose()
      images?.dispose()
      ssh?.dispose()
      term.dispose()
      size.dispose()
      side.remove()
      head.node.remove()
    },
  }
}
