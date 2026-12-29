import { changeButton, personal, refreshIcons } from './icons.js'
import { networkSection } from './networks.js'
import { portSection } from './ports.js'
import { card, controlWidth } from './edit.js'
import { mixedLabels } from './scene.js'
import { sidebar, tabHeaders } from './sidebar.js'
import { createSandbox } from './sandbox.js'
import { openTerminal } from './terminal.js'

export { remedies, attr, button, copyButton, closeMenu, dialog, element, failure, icon, iconButton, input, menuButton,
  act, enabled, mark, move, newSandbox, request, rows, state, stopSandbox, svg, text, visible, words, films, seenFilm, foldFilm }

const key = location.hash.slice(1)
if (key) history.replaceState(null, '', location.pathname)
window.addEventListener('hashchange', () => {
  if (location.hash.length > 1) location.reload()
})
let secret = sessionStorage.getItem('secret')
let selected = sessionStorage.getItem('selected')
let words, state, films, wanted, guide, popup, modal
let version = 0
let disconnected = false
let lastAnswer = performance.now()
let stopped = false

const bar = document.querySelector('.bar > div')
const main = document.querySelector('main')
const messages = document.querySelector('.messages')
// A closed server cannot send the picture for its own notice.
const crab = new Image()
crab.alt = ''
crab.src = '/icon.png'

function element(tag, cls = '', ...children) {
  const node = document.createElement(tag)
  if (cls) node.className = cls
  if (node.matches('code, pre, .path, .typed, .places, .tab')) node.dir = 'ltr'
  if (children.length === 1 && typeof children[0] === 'string') text(node, children[0])
  else node.append(...children)
  return node
}

function text(node, value) {
  const label = node.dir === 'ltr' ? value : mixedLabels(value)
  if (node.textContent !== label) node.textContent = label
}

function attr(node, name, value) {
  if (node.getAttribute(name) !== String(value)) node.setAttribute(name, value)
}

function button(label, run, cls = '') {
  const node = element('button', cls, label)
  let pressed
  node.addEventListener('pointerdown', () => { pressed = current?.id })
  node.addEventListener('click', event => {
    if (node.getAttribute('aria-disabled') === 'true' || (event.detail && pressed !== current?.id)) return
    run(event.detail === 0, node, event.detail)
  })
  return node
}

function svg(tag, attributes) {
  const node = document.createElementNS('http://www.w3.org/2000/svg', tag)
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value)
  return node
}

const lines = {
  key: 'M2.5 12a5 5 0 1 0 10 0 5 5 0 1 0-10 0M12.5 12h9m-1 0v4m-4-4v3',
  prompt: 'M5 7.5l5 4.5-5 4.5M12.5 17H19',
  copy: 'M8.5 8.5V6.2c0-1 .7-1.7 1.7-1.7h7.6c1 0 1.7.7 1.7 1.7v7.6c0 1-.7 1.7-1.7 1.7h-2.3M6.2 8.5h7.6c1 0 1.7.7 1.7 1.7v7.6c0 1-.7 1.7-1.7 1.7H6.2c-1 0-1.7-.7-1.7-1.7v-7.6c0-1 .7-1.7 1.7-1.7z',
  plus: 'M12 5.5v13M5.5 12h13',
  external: 'M13.5 5.5h5v5M18.5 5.5l-7 7M10 6.5H6.2c-1 0-1.7.7-1.7 1.7v9.6c0 1 .7 1.7 1.7 1.7h9.6c1 0 1.7-.7 1.7-1.7V14',
  left: 'M14.5 6.5 9 12l5.5 5.5',
  right: 'M9.5 6.5 15 12l-5.5 5.5',
  folder: 'M3.5 7.2c0-1 .7-1.7 1.7-1.7h4l2 2.3h7.6c1 0 1.7.7 1.7 1.7v7.3c0 1-.7 1.7-1.7 1.7H5.2c-1 0-1.7-.7-1.7-1.7z',
  warning: 'M12 4 2.8 20h18.4zM12 10v4.5M12 17v.5',
  close: 'M6.5 6.5l11 11M17.5 6.5l-11 11',
  menu: 'M4.5 7.5h15M4.5 12h15M4.5 16.5h15',
  check: 'M5.5 12.5l4.2 4.2 8.8-9.4',
  more: 'M4.5 12a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0zM10.5 12a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0zM16.5 12a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0z',
}

function icon(name, size = 16) {
  const mark = svg('svg', { width: size, height: size, viewBox: '0 0 24 24', 'aria-hidden': true })
  mark.append(svg('path', { d: lines[name] }))
  if (name === 'more') mark.classList.add('logo')
  else mark.setAttribute('stroke-width', ['check', 'warning', 'prompt'].includes(name) ? 1.8 : 1.6)
  if (name === 'warning') mark.classList.add('attention')
  return mark
}

function iconButton(name, label, run) {
  const node = button(icon(name), run, 'icon')
  attr(node, 'aria-label', label)
  node.title = label
  return node
}

function mark(node, vm, size) {
  const error = vm.error && size === 14
  if (vm.id && vm.defaultIcon && !error) return personal(node, 'vm:' + vm.id, vm.defaultIcon, size, vm.on)
  delete node.dataset.iconKey
  const key = error ? 'warning' : vm.logo + vm.on
  if (node.dataset.mark === key) return
  node.dataset.mark = key
  const image = error ? icon('warning', size) : svg('svg', { class: 'logo', width: size, height: size, viewBox: '0 0 24 24', 'aria-hidden': true })
  if (!error) {
    const logo = Object.hasOwn(words.logos, vm.logo) ? words.logos[vm.logo] : words.logos.app ?? words.logos.linux
    image.append(svg('path', { d: logo.outline }))
    image.classList.toggle('on', vm.on)
    image.style.setProperty('--logo', logo.light)
    image.style.setProperty('--logo-dark', logo.dark)
    if (size === 112) {
      node.style.setProperty('--logo-dark', logo.dark)
      node.classList.toggle('on', vm.on)
    }
  }
  if (node.firstElementChild?.matches('svg,img.personal')) node.firstElementChild.replaceWith(image)
  else node.prepend(image)
}

// Keep the same controls for a sandbox or folder even when the row before it goes away.
function rows(list, items, identify, make) {
  const old = new Map(Array.from(list.children, node => [node.key, node]))
  const keys = items.map(identify)
  const keep = new Set(keys)
  for (const [key, node] of old) if (!keep.has(key)) node.remove()
  items.forEach((item, index) => {
    const key = keys[index]
    const node = old.get(key) ?? make(key)
    node.key = key
    node.update(item)
    if (list.children[index] !== node) list.insertBefore(node, list.children[index] ?? null)
  })
}

// ----- Connection -----

async function request(path, data, poll) {
  const headers = tabHeaders(path)
  if (poll && !screenActive) headers.Prefer = 'wait=4'
  if (secret && path !== 'open') headers['X-Firecrab'] = secret
  const png = data instanceof Blob
  if (data) headers['Content-Type'] = png ? 'image/png' : 'application/json'
  const stream = /^(screen|terminal)\?/.test(path)
  const timeout = AbortSignal.timeout(6000)
  const response = await fetch('/api/' + path, {
    method: data ? 'POST' : 'GET', credentials: 'omit', redirect: 'error', headers,
    keepalive: path === 'look', body: png ? data : data && JSON.stringify(data), signal: stream ? poll.signal : poll ? AbortSignal.any([poll.signal, timeout]) : timeout,
  })
  if (response.status === 401 || response.status === 429) {
    if (path === 'open' && secret) return { secret }
    stopped = true
    closed()
  }
  lastAnswer = performance.now()
  if (!response.ok) throw response
  if (stream) return response.body.getReader()
  if (response.status !== 204) return response.json()
}

const sending = new Map()
const waiting = new Set()

// An action can finish after the person has chosen a different page.
export function samePage() {
  const origin = side, turn = side.turn, vm = selected
  return () => side === origin && side.turn === turn && selected === vm
}

function act(action, fields = {}, control) {
  const body = { action, ...fields }
  const id = JSON.stringify(body)
  if (sending.has(id)) return sending.get(id)
  if (control) {
    waiting.add(control)
    enabled(control, false)
  }
  const here = action === 'terminal' ? samePage() : null
  const answer = request('action', body).then(value => {
    // The app's own terminal: its page shows it.
    if (value?.terminal && here?.()) openTerminal(value.terminal)
    return value
  }).catch(error => {
    waiting.delete(control)
    if (action !== 'dismiss' && action !== 'folders' && error.status === 503) failure(words.busy)
    else if (action !== 'dismiss' && (error.status === 400 || error.status === 409)) failure(words.changed)
    else if (control && !disconnected) render()
  }).finally(() => sending.delete(id))
  sending.set(id, answer)
  return answer
}

function seenFilm(key) {
  return act('seen', { key })
}

let folding = Promise.resolve()
function foldFilm(key, folded) {
  folding = folding.then(() => act('fold', { key, folded }))
  return folding
}

function closed() {
  if (disconnected) return
  const focused = document.activeElement !== document.body
  disconnected = true
  document.getElementById('desk').classList.add('plain')
  side?.close()
  closeMenu()
  modal?.node.close()
  document.title = 'Firecrab'
  bar.replaceChildren(element('p', 'name', 'Firecrab'))
  messages.hidden = true
  if (tip) tip.hidden = true
  const { closed, again } = document.body.dataset
  notice({ title: closed, text: again })
  if (focused) focusPage()
}

let poll, wake, screenActive
export function screenStream(active) {
  if (active) lastAnswer = performance.now()
  if (active === screenActive) return
  screenActive = active
  poll?.abort()
  wake?.()
}

let refresh = true
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'hidden') poll?.abort()
  else {
    lastAnswer = performance.now()
    refresh = true
  }
})

function check() {
  if (stopped) return
  if (document.visibilityState === 'visible' && performance.now() - lastAnswer >= 5000) closed()
  setTimeout(check, 500)
}

async function watch() {
  if (!secret && !key) return closed()
  let opening = Boolean(key)
  check()
  let next = 0
  while (!stopped) {
    if (screenActive && next > performance.now()) {
      await new Promise(resolve => {
        const timer = setTimeout(resolve, next - performance.now())
        wake = () => { clearTimeout(timer); resolve() }
      })
      wake = null
    }
    if (document.visibilityState === 'hidden') {
      await new Promise(resolve => document.addEventListener('visibilitychange', resolve, { once: true }))
      continue
    }
    let answer
    try {
      if (opening) {
        secret = (await request('open', { key })).secret
        sessionStorage.setItem('secret', secret)
        opening = false
      }
      if (!words) words = await request('words')
      if (document.visibilityState === 'hidden') continue
      poll = new AbortController()
      const seen = screenActive || refresh || disconnected ? 0 : version
      refresh = false
      next = screenActive && performance.now() + 2000
      answer = await request('state?seen=' + seen, null, poll)
      if (words.lang !== answer.state.lang) {
        words = await request('words')
        films = null
        if (words.lang !== answer.state.lang) {
          refresh = true
          continue
        }
      }
      if (answer.state.films_rev !== films?.films_rev || films.lang !== words.lang) {
        films = await request('films', null, poll)
        if (films.lang !== words.lang || films.films_rev !== answer.state.films_rev) {
          refresh = true
          continue
        }
      }
    } catch {
      if (!stopped && !poll?.signal.aborted) await new Promise(resolve => setTimeout(resolve, 700))
      continue
    } finally {
      poll = null
    }
    if (stopped) return
    if (answer.version === version && !disconnected && !waiting.size) continue
    waiting.clear()
    version = answer.version
    commandMessages(state, answer.state)
    const changed = state && state.lang !== words.lang
    state = answer.state
    document.documentElement.lang = words.lang
    document.documentElement.dir = words.dir
    document.body.dataset.closed = words.closed
    document.body.dataset.again = words.again
    if (changed) {
      closeMenu()
      tip?.remove()
      tabs = null
      side?.dispose()
      if (guide) showPage(false)
    }
    render()
    refreshIcons()
    if (modal?.language) modal.update()
  }
}

// ----- Menus -----

function closeMenu(focus = false) {
  if (!popup) return
  const { menu, opener } = popup
  popup = null
  menu.remove()
  attr(opener, 'aria-expanded', false)
  if (focus) opener.focus({ preventScroll: true })
}

function move(event, nodes, previous, next) {
  if (!nodes.length) return
  const i = nodes.indexOf(document.activeElement)
  const at = {
    [previous]: i <= 0 ? nodes.length - 1 : i - 1,
    [next]: (i + 1) % nodes.length,
    Home: 0,
    End: nodes.length - 1,
  }[event.key]
  if (at === undefined) return
  event.preventDefault()
  return nodes[at]
}

function positionMenu() {
  if (!popup) return
  const { menu, opener } = popup
  const box = opener.getBoundingClientRect()
  // A menu inside a clipped box, such as the screen, stays inside it.
  const room = opener.closest('.menu-room')?.getBoundingClientRect()
  const bottom = Math.min(innerHeight - (tip?.offsetHeight ?? 0), room?.bottom ?? Infinity)
  const top = Math.max(bar.offsetHeight, room?.top ?? 0)
  const height = menu.scrollHeight + 2
  const above = opener.closest('.folder') || box.bottom + height + 4 > bottom
  const up = Boolean(above) && (box.top > height + top + 4 || box.top - top > bottom - box.bottom)
  menu.classList.toggle('up', up)
  // A long menu scrolls in the room on its side.
  const space = (up ? box.top - top : bottom - box.bottom) - 8
  menu.classList.toggle('long', height > space)
  menu.style.maxHeight = height > space ? Math.max(120, space) + 'px' : ''
}

function menuButton(app, entries, name) {
  const opener = name ? button(name, key => toggle(key), 'button')
    : iconButton(app ? 'menu' : 'more', app ? words.MENU : words.MORE, key => toggle(key))
  attr(opener, 'aria-haspopup', 'menu')
  attr(opener, 'aria-expanded', false)
  const wrap = element('div', 'menu-at', opener)
  function toggle(byKey, last = false) {
    if (popup?.opener === opener) return closeMenu(true)
    closeMenu()
    const menu = element('div', 'menu')
    menu.classList.toggle('by-key', byKey)
    attr(menu, 'role', 'menu')
    attr(menu, 'aria-label', name ?? opener.title)
    attr(opener, 'aria-expanded', true)
    popup = { menu, opener, entries }
    wrap.append(menu)
    updateMenu()
    const items = () => Array.from(menu.children)
    menu.addEventListener('keydown', event => {
      if (event.key === 'Tab') return closeMenu(true)
      move(event, items(), 'ArrowUp', 'ArrowDown')?.focus()
    })
    if (byKey) items().at(last ? -1 : 0)?.focus()
    else opener.focus({ preventScroll: true })
  }
  opener.addEventListener('keydown', event => {
    if (event.key === 'Tab' && popup?.opener === opener) closeMenu()
    if (!['ArrowUp', 'ArrowDown'].includes(event.key)) return
    event.preventDefault()
    const last = event.key === 'ArrowUp'
    if (popup?.opener !== opener) return toggle(true, last)
    const items = Array.from(popup.menu.children)
    items.at(last ? -1 : 0)?.focus()
  })
  return wrap
}

function updateMenu() {
  if (!popup) return
  const { menu, opener, entries } = popup
  if (!opener.isConnected || opener.closest('[hidden]')) return closeMenu()
  rows(menu, entries(), entry => entry.id, () => {
    const item = button('', byKey => {
      closeMenu(true)
      item.run(byKey)
    })
    item.tabIndex = -1
    item.update = ({ label, run, disabled = false, checked, separate, mark }) => {
      item.classList.toggle('separate', Boolean(separate))
      item.classList.toggle('marked', Boolean(mark))
      item.run = run
      attr(item, 'aria-disabled', disabled)
      attr(item, 'role', checked === undefined ? 'menuitem' : 'menuitemcheckbox')
      if (checked !== undefined) attr(item, 'aria-checked', checked)
      text(item, label)
      if (item.mark !== mark) item.mark?.remove()
      item.mark = mark
      if (mark && item.firstChild !== mark) item.prepend(mark)
      if (checked && !item.querySelector(':scope > svg')) item.append(icon('check', 14))
      if (!checked) item.querySelector(':scope > svg')?.remove()
    }
    return item
  })
  positionMenu()
}

document.addEventListener('pointerdown', event => {
  if (popup && !popup.opener.parentNode.contains(event.target)) closeMenu()
})
document.addEventListener('keydown', event => {
  if (event.isComposing || disconnected || modal?.node.open || !state) return
  const shortcut = event.ctrlKey || event.metaKey
  if (shortcut && event.code === 'KeyB' && !guide) {
    event.preventDefault()
    if (!event.repeat) side.flip(true)
  } else if (shortcut && event.code === 'KeyJ' && !guide && side.active === 'sandbox') {
    event.preventDefault()
    if (!event.repeat) side.ai.toggle()
  } else if (shortcut && event.code === 'KeyK' && !guide && state.commands) {
    event.preventDefault()
    openCommands()
  } else if (shortcut && event.key === 'Enter' && side.commands && !guide && !popup) {
    event.preventDefault()
    if (!event.repeat) side.commands.run()
  } else if (event.key === 'Escape') {
    if (popup) closeMenu(true)
    else if (guide) endGuide(false)
    else if (!side.close() && side.commands && !side.back() && current) side.choose(current.id)
  }
})
window.addEventListener('scroll', positionMenu)

function appMenu() {
  const entries = []
  if (state.commands) entries.push({ id: 'commands', label: words.ALL_COMMANDS, run: openCommands })
  if (state.vms) entries.push(
    { id: 'guide', label: words.SHOW_GUIDE, separate: state.commands, run: byKey => startGuide(false, byKey) },
    { id: 'tip', label: words.SHOW_TIP, run: () => act('showTip', { open: true }) },
    { id: 'tips', label: words.TIPS_AT_START, checked: state.tips, run: () => act('tips', { on: !state.tips }) },
  )
  entries.push({ id: 'films', label: words.text['film.auto'], checked: state.films, run: () => act('films', { on: !state.films }) })
  entries.push({ id: 'language', label: words.languageTitle, run: language })
  return entries
}

function language(byKey) {
  const heading = element('h2')
  heading.id = 'language-title'
  const list = element('div', 'languages')
  const close = button(words.CLOSE, () => node.close(), 'button')
  const node = element('dialog', 'language', heading, list, element('footer', '', close))
  attr(node, 'aria-labelledby', heading.id)
  node.classList.toggle('by-key', byKey)
  const choices = [['system', words.system], ...words.languages]
  for (const [tag, name] of choices) {
    const item = button(name, () => act('language', { tag }), 'button quiet')
    item.lang = tag === 'system' ? words.lang : tag
    item.dataset.tag = tag
    list.append(item)
  }
  function update() {
    text(heading, words.languageTitle)
    text(close, words.CLOSE)
    text(list.firstChild, words.system)
    list.firstChild.lang = words.lang
    for (const item of list.children) attr(item, 'aria-pressed', item.dataset.tag === state.language)
  }
  modal = { node, update, language: true }
  node.addEventListener('close', () => {
    if (modal?.node !== node) return
    modal = null
    document.body.append(messages)
    node.remove()
    const opener = guide ? main.querySelector('.guide-language') : appButton.firstChild
    opener?.focus({ preventScroll: true })
    if (state.quitting) confirmQuit(state.quitting)
  })
  update()
  document.body.append(node)
  node.showModal()
  node.append(messages)
}

// ----- Tabs and the chosen sandbox -----

let tablist, tabs, appButton, name, making, add, tip, side
let screen, reasons, networks, ports, folders, current, noticeButton

function visible(node, show) {
  if (node.hidden === Boolean(show)) node.hidden = !show
}

function focusPage() {
  const target = modal?.node.open ? modal.node.querySelector('h2')
    : document.querySelector('.tab[aria-selected=true]') ?? main
  if (!target.matches('button')) target.tabIndex = -1
  target.focus({ preventScroll: true })
}

let restore
document.addEventListener('focusin', () => { restore = null })

function enabled(node, can) {
  const disabled = !can || waiting.has(node)
  if (node.disabled === disabled) return
  if (disabled && document.activeElement === node) {
    focusPage()
    restore = node
  }
  node.disabled = disabled
  if (!disabled && restore === node && !node.hidden) node.focus({ preventScroll: true })
}

function edges() {
  tablist.classList.toggle('more-left', tablist.scrollLeft > 1)
  tablist.classList.toggle('more-right', tablist.scrollWidth - tablist.clientWidth - tablist.scrollLeft > 1)
}

function reveal() {
  const tab = tablist.querySelector('[aria-selected=true]')
  if (!tab || !tablist.isConnected) return
  const box = tab.getBoundingClientRect()
  const view = tablist.getBoundingClientRect()
  if (box.right + 24 > view.right) tablist.scrollLeft += box.right + 24 - view.right
  else if (box.left - 24 < view.left) tablist.scrollLeft -= view.left + 24 - box.left
  edges()
}

function openCommands() {
  side.manage('search')
}

function select(id) {
  selected = id
  render()
  reveal()
}

function tabFor(id) {
  const label = element('span')
  const tab = button(label, () => side.choose(id), 'tab')
  attr(tab, 'role', 'tab')
  attr(tab, 'aria-controls', 'sandbox')
  tab.update = vm => {
    mark(tab, vm, 14)
    const chats = state.ai?.vms[id]?.heads ?? []
    const asks = chats.some(h => h.asks || h.questions.length)
    const active = chats.some(h => h.running)
    tab.classList.toggle('agent-asks', asks)
    tab.classList.toggle('agent-active', active)
    text(label, vm.shortName)
    const tip = [vm.name + ': ' + vm.state, active && words.text['sandbox.ring'],
      asks && words.text['sandbox.dot']].filter(Boolean).join(' · ')
    attr(tab, 'title', tip)
    attr(tab, 'aria-label', tip)
    attr(tab, 'aria-selected', side.active === 'sandbox' && selected === vm.id)
    attr(tab, 'tabindex', selected === vm.id ? 0 : -1)
  }
  return tab
}

const tabResize = new ResizeObserver(reveal)
const tipSize = new ResizeObserver(() => {
  document.documentElement.style.setProperty('--tip-height', (tip?.offsetHeight ?? 0) + 'px')
})

function setup() {
  name = element('p', 'name', 'Firecrab')
  appButton = menuButton(true, appMenu)
  tablist = element('div', 'tablist')
  attr(tablist, 'role', 'tablist')
  attr(tablist, 'aria-label', words.tabs)
  tablist.addEventListener('keydown', event => {
    const tab = move(event, Array.from(tablist.querySelectorAll('.tab')), 'ArrowLeft', 'ArrowRight')
    if (!tab) return
    side.choose(tab.key)
    tab.focus({ preventScroll: true })
  })
  tablist.addEventListener('wheel', event => {
    if (tablist.scrollWidth <= tablist.clientWidth || event.ctrlKey) return
    event.preventDefault()
    const delta = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY
    tablist.scrollLeft += delta * (event.deltaMode ? 32 : 1)
  }, { passive: false })
  tablist.addEventListener('scroll', edges)
  tabResize.disconnect()
  tabResize.observe(tablist)
  making = element('span', 'making')
  attr(making, 'aria-live', 'polite')
  add = iconButton('plus', words.NEW, byKey => newSandbox(byKey))
  tabs = element('div', 'tabs', tablist, making, add)
  screen = makeScreen()
  reasons = element('section', 'notices')
  main.style.setProperty('--control', controlWidth())
  networks = networkSection()
  ports = portSection()
  folders = makeFolders()
  tipSize.disconnect()
  tip = makeTip()
  tipSize.observe(tip)
  main.after(tip)
  side = sidebar({ bar, menu: appButton, main, select, render, previous: side })
}

function makeScreen() {
  const badge = changeButton(120)
  const more = menuButton(false, () => {
    const vm = current
    const items = []
    if (vm.off) {
      items.push({ id: 'terminal', label: words.ON_AND_TERMINAL, disabled: !vm.can.terminal,
        run: () => act('terminal', { vm: vm.id }) })
    }
    if (vm.edit.pending && !vm.off) {
      items.push({ id: 'stop', label: words.TURN_OFF, disabled: !vm.can.stop,
        run: byKey => vm.stopQuestion ? stopSandbox(vm, byKey) : act('stop', { vm: vm.id }) })
    }
    const ssh = state.ssh?.vms.find(item => item.id === vm.id)?.command
    if (ssh) items.push({ id: 'ssh', label: words.text['ssh.copy_command'], run: () => copy(ssh) })
    items.push({ id: 'icon', label: words.text['icon.change'], run: () => badge.click() })
    items.push({ id: 'delete', label: vm.off ? words.DELETE_SANDBOX : words.STOP_DELETE_MENU,
      disabled: !vm.can.delete && !vm.can.stopAndDelete, run: byKey => deleteSandbox(vm, byKey) })
    return items
  })
  const command = (action, label, cls) => button(label, (byKey, node, clicks) => {
    if (clicks >= 2) return
    if (action === 'stop' && current.stopQuestion) return stopSandbox(current, byKey)
    act(action, { vm: current.id }, node)
  }, cls)
  const start = command('start', words.TURN_ON, 'button')
  const stop = command('stop', words.TURN_OFF, 'button')
  const terminal = command('terminal', words.TERMINAL, 'button strong')
  const log = button('', () => bootLog(current.id), 'button')
  const shell = command('terminal', '', 'shell')
  shell.dir = 'ltr'
  shell.title = words.TERMINAL
  const section = card(more, start, stop, terminal, badge, shell, log)
  section.update = vm => {
    section.show(vm)
    badge.update('vm:' + vm.id, vm.defaultIcon, vm.on)
    const prompt = vm.prompt && !section.editing && !(vm.edit.error || vm.edit.pending || vm.edit.working)
    visible(shell, prompt)
    enabled(shell, vm.can.terminal)
    text(shell, vm.name + ':~$')
    attr(shell, 'aria-label', vm.name + ' · ' + words.TERMINAL)
    visible(log, vm.bootLog && !section.editing)
    text(log, vm.bootLog ?? '')
    const focused = restore ?? document.activeElement
    const controlsVisible = !section.editing && !vm.progress && !vm.moving
    visible(start, vm.off && controlsVisible && !vm.edit.pending)
    visible(stop, !vm.off && controlsVisible && !vm.edit.pending)
    visible(terminal, controlsVisible)
    text(terminal, vm.opening ? words.TURNING_ON : vm.off ? words.ON_AND_TERMINAL : words.TERMINAL)
    terminal.title = vm.can.terminal ? '' : vm.state
    attr(more.firstChild, 'aria-label', vm.more)
    enabled(start, vm.can.start)
    enabled(stop, vm.can.stop)
    enabled(terminal, vm.can.terminal && !(vm.off && vm.edit.pending))
    if (section.contains(focused) && focused.hidden && !section.editing && !vm.edit.pending) {
      const replacement = vm.off ? start : stop
      if (replacement.disabled || replacement.hidden) {
        focusPage()
        restore = replacement
      } else replacement.focus({ preventScroll: true })
    }
  }
  return section
}

function folderRow() {
  const path = element('bdi')
  const label = element('span', 'path row-title', path)
  const status = element('span')
  const cell = element('span', 'state row-state', status)
  let row
  const resolve = button(words.RESOLVE, byKey => conflicts(current, row, byKey), 'button row-action')
  const more = menuButton(false, () => {
    const fields = { vm: current.id, folder: row.folder }
    return [
      { id: 'terminal', label: current.off ? words.ON_AND_TERMINAL_HERE : words.TERMINAL_HERE,
        disabled: row.busy, run: () => act('terminal', fields) },
      { id: 'disconnect', label: words.DISCONNECT, disabled: row.busy, run: () => act('disconnect', fields) },
    ]
  })
  more.classList.add('row-end')
  const picture = element('span', 'row-icon', icon('folder', 18))
  const node = element('li', 'folder list-row with-picture', picture, label, cell, resolve, more)
  node.update = item => {
    row = item
    attr(label, 'title', row.path)
    text(path, row.path)
    text(status, row.state)
    cell.title = row.note ?? row.state
    cell.classList.toggle('attention', Boolean(row.attention))
    visible(resolve, row.conflict)
    enabled(resolve, !row.busy)
    visible(more, row.folder)
  }
  return node
}

function makeFolders() {
  const list = element('ul')
  const about = element('p', 'about-folders')
  const issue = element('p', 'attention')
  const tools = element('div')
  const connect = iconButton('plus', words.CONNECT_FOLDER, byKey => chooseFolder(current, byKey))
  const header = element('div', 'grid-head', element('h3', '', words.FOLDERS), connect)
  const section = element('section', 'folders sandbox-list list-rows', header, issue, tools, list, about)
  section.update = vm => {
    visible(section, state.folders)
    if (!state.folders) return
    visible(issue, state.folderError)
    text(issue, state.folderError ?? '')
    updateRemedies(tools, state.folderIssue)
    rows(list, vm.folders, row => row.folder ?? row.path, folderRow)
    enabled(connect, !vm.connecting)
    text(about, words.ABOUT_FOLDERS)
    visible(about, !vm.folders.length && !state.folderError)
  }
  return section
}

window.addEventListener('resize', positionMenu)

function showReasons(values, issue) {
  if (!values.length) return reasons.remove()
  if (!reasons.isConnected) screen.after(reasons)
  rows(reasons, values.map(value => ({ value, issue: issue?.text === value ? issue : null })), (_, i) => i, () => {
    const line = element('p', 'attention')
    const tools = element('div')
    const row = element('div', '', line, tools)
    row.update = ({ value, issue }) => {
      text(line, value)
      updateRemedies(tools, issue)
    }
    return row
  })
}

function showMaking() {
  const { making: line, makingWords: rest } = state
  visible(making, line)
  if (!line || line === making.textContent) return
  // Only the name can shrink. The words come before it in some languages.
  const first = line.startsWith(rest)
  const label = element('span', '', first ? line.slice(rest.length) : line.slice(0, -rest.length))
  if (first) making.replaceChildren(rest, label)
  else making.replaceChildren(label, rest)
  making.title = line
}

export async function copy(value, control, address = false) {
  try {
    await navigator.clipboard.writeText(value)
  } catch {
    failure(words.copyError)
    return false
  }
  const done = words.text['copy.done']
  announce(address ? done + ' · ' + value : done)
  if (control) {
    const check = icon('check', 14)
    if (control.classList.contains('icon')) {
      control.replaceChildren(check)
      setTimeout(() => check.replaceWith(icon('copy')), 1200)
    } else {
      control.prepend(check)
      setTimeout(() => check.remove(), 1200)
    }
  }
  return true
}

function copyButton(label, content) {
  return iconButton('copy', label, (_, node) => copy(content(), node))
}

let first
function setupNotice(value) {
  if (main.className !== 'notice setup') {
    main.className = 'notice setup'
    main.removeAttribute('role')
    main.removeAttribute('id')
    const title = element('h1')
    const about = element('p')
    const steps = element('div', 'setup-steps')
    attr(steps, 'aria-live', 'polite')
    const entries = value.rows.map(() => {
      const mark = element('span')
      const name = element('strong')
      const detail = element('span')
      const row = element('div', '', mark, name, detail)
      steps.append(row)
      return { row, mark, name, detail }
    })
    const start = button('', (_, node) => {
      first.open = ''
      act(state.notice.setup.running ? 'setupStop' : 'setupStart', {}, node)
    }, 'button strong')
    const terminal = button('', (_, node) => act('setupFix', {}, node), 'button strong')
    const toggle = key => {
      first.open = first.open === key ? '' : key
      setupNotice(state.notice.setup)
    }
    const show = button('', () => toggle('commands'), 'button quiet')
    const more = button('', () => toggle('details'), 'button quiet')
    const actions = element('div', 'setup-actions', terminal, start, show, more)
    const note = element('p')
    const content = element('pre')
    const copy = copyButton(value.copy, () => content.textContent)
    const panel = element('div', 'setup-output', content, copy)
    first = { title, about, entries, start, show, more, terminal, note, panel, content }
    main.replaceChildren(crab, title, about, steps, actions, note, panel)
  }
  text(first.title, value.title)
  text(first.about, value.about)
  value.rows.forEach((entry, index) => {
    const { row, mark, name, detail } = first.entries[index]
    row.className = entry.state
    mark.className = entry.state === 'running' ? 'work-spinner' : ''
    text(mark, { done: '✓', failed: '!', waiting: '·' }[entry.state] ?? '')
    text(name, entry.name)
    text(detail, entry.text)
  })
  first.start.classList.toggle('strong', !value.plain)
  for (const [node, label] of [[first.start, value.button],
      [first.terminal, value.fix], [first.note, value.note],
      [first.show, value.commands && value.show], [first.more, value.details && value.more]]) {
    visible(node, !!label)
    text(node, label || '')
    if (node.tagName === 'BUTTON') enabled(node, true)
  }
  const output = value[first.open] || ''
  text(first.content, output)
  visible(first.panel, !!output)
  attr(first.show, 'aria-expanded', first.open === 'commands')
  attr(first.more, 'aria-expanded', first.open === 'details')
}

function notice(value) {
  if (value.setup) return setupNotice(value.setup)
  first = null
  if (main.className !== 'notice') {
    main.className = 'notice'
    main.removeAttribute('role')
    main.removeAttribute('id')
    noticeButton = button('', byKey => {
      const action = state.notice.action
      if (action === 'new') newSandbox(byKey)
      else act(action, {}, noticeButton)
    }, 'button strong')
    const status = element('p')
    attr(status, 'role', 'status')
    main.replaceChildren(crab, element('h1'), status, noticeButton, element('div'))
  }
  text(main.children[1], value.title)
  text(main.children[2], value.text)
  visible(noticeButton, value.action)
  enabled(noticeButton, !value.busy)
  text(noticeButton, value.button ?? '')
  updateRemedies(main.lastChild, value.issue)
}

let offered = false
function render() {
  if (!tabs) setup()
  const focused = restore ?? document.activeElement
  const reconnecting = disconnected
  disconnected = false
  visible(messages, !guide)
  if (state.guide && !offered && state.vms) {
    offered = true
    return startGuide(true, false)
  }
  const vms = state.vms ?? []
  if (wanted && state.creation >= wanted) {
    const made = vms.find(vm => vm.name === state.created)
    if (made && state.creation === wanted) {
      side.choose(made.id)
    }
    if (made || !state.created || state.creation > wanted) wanted = null
  }
  const vm = vms.find(vm => vm.id === selected) ?? vms.find(vm => vm.id === state.chosen) ?? vms.find(vm => vm.on) ?? vms[0]
  const changed = current?.id !== vm?.id
  current = vm
  if (vm && sessionStorage.getItem('selected') !== vm.id) sessionStorage.setItem('selected', vm.id)
  if (vm) selected = vm.id
  const title = side.active !== 'sandbox' && !guide ? words.COMMANDS + ' - Firecrab'
    : vm && !guide ? vm.name + ' - Firecrab' : 'Firecrab'
  if (document.title !== title) document.title = title
  side.update(vm, tabs, Boolean(guide))
  visible(tip, !guide && side.overview && state.tip)
  if (!tip.hidden) tip.update()
  if (guide) {
    if (bar.firstChild !== name) bar.replaceChildren(name)
    if (reconnecting) showPage(false)
    if (guide.check && guide.check.checked !== state.tips) guide.check.checked = state.tips
    return
  }
  rows(tablist, vms, item => item.id, tabFor)
  visible(add, state.vms)
  showMaking()
  enabled(add, !state.creating)
  if (side.overview && vm) {
    if (main.firstChild !== screen) {
      main.className = ''
      main.id = 'sandbox'
      attr(main, 'role', 'tabpanel')
      main.replaceChildren(screen, networks, ports, folders)
    }
    if (changed) {
      closeMenu()
      reveal()
      if (main.contains(focused)) focusPage()
    } else edges()
    screen.update(vm)
    showReasons(vm.notices, vm.startupIssue)
    networks.update(vm)
    ports.update(vm)
    folders.update(vm)
  } else if (side.active === 'sandbox' && !vm) notice(state.notice)
  updateMenu()
  if (modal && modal.update() === false) modal.node.close()
  if (state.stopPrompt && !modal) confirmStop(state.stopPrompt)
  if (state.quitting && !modal) confirmQuit(state.quitting)
  for (const id of expired) {
    if (!state.messages.some(item => item.id === id)) expired.delete(id)
  }
  const shown = state.messages.filter(item => !expired.has(item.id))
  shown.push(...notices.values())
  if (localFailure) shown.push(localFailure)
  rows(messages, shown, item => item.id, message)
  if (focused !== document.body && (!focused.isConnected || focused.closest('[hidden]'))) {
    if (restore === focused || document.activeElement === document.body || document.activeElement === focused) focusPage()
    if (restore === focused) restore = null
  }
}

// ----- Tips and messages -----

function tipsCheck(label) {
  const input = element('input')
  input.type = 'checkbox'
  input.checked = state.tips
  input.addEventListener('change', () => act('tips', { on: input.checked }))
  return element('label', 'check', input, label)
}

function makeTip() {
  const line = element('p')
  const check = tipsCheck(words.SHOW_AT_START)
  const nav = element('nav', '',
    iconButton('left', words.TIP_BEFORE, (_, node) => act('tip', { back: true }, node)),
    iconButton('right', words.TIP_AFTER, (_, node) => act('tip', { back: false }, node)),
    iconButton('close', words.CLOSE, (_, node) => act('showTip', { open: false }, node)))
  const node = element('footer', 'tip', element('div', '', element('b', '', words.TIP), line, check, nav))
  node.update = () => {
    for (const button of nav.children) enabled(button, true)
    text(line, state.tip)
    if (check.firstChild.checked !== state.tips) check.firstChild.checked = state.tips
  }
  return node
}

const expired = new Set()

const notices = new Map()
let localNotice = Number.MIN_SAFE_INTEGER
export function announce(text) {
  const id = localNotice++
  notices.set(id, { id, text })
  queueMicrotask(render)
  if (notices.size > 32) notices.delete(notices.keys().next().value)
}
function commandMessages(previous, next) {
  if (!previous) return
  for (const [path, run] of Object.entries(next.runs)) {
    const old = previous.runs[path]
    if (run.running || !run.message || (old?.id === run.id && !old.running)) continue
    if (/^(host |update$)/.test(path)) side?.read()
    if (!guide && side?.commands?.showing(path, run.id)) continue
    notices.set(-run.id, { id: -run.id, text: run.message, failed: run.failed, ...run.issue })
    if (notices.size > 32) notices.delete(notices.keys().next().value)
  }
}

function bootLog(id) {
  if (!state.vms?.some(vm => vm.id === id && vm.bootLog)) return
  side.manage('search')
  side.commands?.open('vm logs', { '<VM>': id })
}

function remedies(issue) {
  const tools = element('div', 'remedies')
  const fix = issue.repair
  if (fix?.action === 'boot') {
    const vm = state.vms?.find(vm => vm.id === fix.vm)
    if (vm?.bootLog) tools.append(button(vm.bootLog, () => bootLog(vm.id), 'button'))
  }
  if (fix?.action === 'service') tools.append(button(words.START_SERVICE, (_, control) => act('service', {}, control), 'button'))
  if (fix?.action === 'stop') {
    const vm = state.vms?.find(v => v.id === fix.vm)
    if (vm?.can.stop) tools.append(button(words.TURN_OFF + ' · ' + vm.name, (key, control) => {
      const target = state.vms?.find(v => v.id === vm.id && v.name === vm.name)
      if (target?.can.stop) {
        if (target.stopQuestion) stopSandbox(target, key)
        else act('stop', { vm: vm.id }, control)
      }
    }, 'button'))
  }
  if (issue.details) {
    const details = element('details', '', element('summary', '', words.text['word.details']),
      copyButton(words.COPY, () => issue.details), element('pre', '', issue.details))
    tools.append(details)
  }
  return tools
}

function updateRemedies(node, issue) {
  const key = issue && (issue.details || issue.repair) ? JSON.stringify(issue) : undefined
  if (node.issue === key) return
  node.issue = key
  node.replaceChildren(...(key ? [remedies(issue)] : []))
}

function message(id) {
  const line = element('p')
  const dismiss = (_, control) => {
    if (id > 0) return act('dismiss', { id }, control)
    if (id < 0) notices.delete(id)
    else localFailure = null
    render()
  }
  const tools = element('div')
  const body = element('div', 'message-body', line, tools)
  const node = element('div', 'message', body, iconButton('close', words.CLOSE, dismiss))
  node.update = item => {
    enabled(node.lastChild, true)
    updateRemedies(tools, item)
    if (line.textContent) return text(line, item.text)
    if (item.failed) {
      node.classList.add('failed')
      if (item.title) body.prepend(element('strong', '', item.title))
      attr(node, 'role', 'alert')
      if (item.update) {
        const update = button(item.update, () => {
          dismiss()
          side.manage('update')
        })
        node.insertBefore(update, node.lastChild)
      }
    } else {
      const expire = () => {
        if (!node.isConnected) return
        if (node.matches(':hover, :focus-within')) setTimeout(expire, 250)
        else {
          if (id < 0) notices.delete(id)
          else expired.add(id)
          node.remove()
        }
      }
      setTimeout(expire, 5000)
    }
    text(line, item.text)
  }
  return node
}

let localFailure
function failure(value) {
  localFailure = { id: 0, text: value, failed: true }
  if (!disconnected) render()
}

// ----- Questions -----

function confirmQuit(id) {
  dialog(true, 'quit', words.QUIT_TITLE, [element('p', '', state.unfinished)], words.QUIT, (node, key, ok) => {
    act('quit', { id, quit: true }, ok)
  }, () => {
    if (state.quitting !== id) return false
    text(modal.node.querySelector('p'), state.unfinished)
  })
}

function dialog(byKey, cls, title, contents, confirm, run, update) {
  const opener = document.activeElement
  const ok = button(confirm, (key, control, clicks) => {
    if (clicks < 2) run(node, key, control)
  }, cls.startsWith('delete') ? 'button danger' : 'button strong')
  const cancel = button(cls === 'quit' ? words.KEEP_RUNNING : words.CANCEL, () => node.close(), 'button')
  cancel.autofocus = cls === 'stop' || cls.includes('guest-question')
  const heading = element('h2', '', title)
  heading.id = 'question'
  const node = element('dialog', cls, heading, ...contents, element('footer', '', cancel, ok))
  node.classList.toggle('by-key', byKey)
  attr(node, 'aria-labelledby', heading.id)
  const refresh = () => update(ok)
  modal = { node, update: refresh }
  node.addEventListener('close', () => {
    if (node.contains(messages)) document.body.append(messages)
    node.remove()
    if (modal?.node !== node) return
    modal = null
    if (!disconnected && state.quitting) {
      if (cls === 'quit') act('quit', { id: state.quitting, quit: false })
      else return confirmQuit(state.quitting)
    }
    if (document.activeElement !== document.body && document.activeElement !== opener) return
    if (opener?.isConnected && opener !== document.body && !opener.disabled && !opener.closest('[hidden]')) opener.focus({ preventScroll: true })
    else focusPage()
  })
  node.addEventListener('keydown', event => {
    if (event.key === 'Enter' && !event.defaultPrevented && !event.isComposing && event.target.matches('input[type=text]')) {
      event.preventDefault()
      if (!ok.disabled) run(node, true, ok)
    }
  })
  document.body.append(node)
  refresh()
  node.showModal()
  // The rest of the document is inert while a question is open.
  node.append(messages)
  return refresh
}

function confirmStop([number, title, explanation]) {
  const current = () => state.stopPrompt?.[0] === number
  let approved = false
  dialog(false, 'stop', title, [element('p', '', explanation)], state.stopLabel, node => {
    approved = true
    node.close()
  }, current)
  modal.node.addEventListener('close', () => {
    if (current()) act('answerStop', { number, yes: approved })
  })
}

function stopSandbox(vm, byKey) {
  const [title, explanation] = vm.stopQuestion
  const canStop = () => state.vms?.some(v => v.id === vm.id && v.name === vm.name && v.can.stop && v.stopQuestion?.[0] === title)
  dialog(byKey, 'stop', title, [element('p', '', explanation)], words.TURN_OFF, node => {
    node.close()
    if (canStop()) act('stop', { vm: vm.id, confirmed: true })
  }, canStop)
}

function deleteSandbox(vm, byKey) {
  const [title, explanation] = vm.delete
  const stop = vm.can.stopAndDelete
  const canDelete = () => current?.id === vm.id && current.name === vm.name &&
    (stop ? current.can.stopAndDelete : current.can.delete)
  const label = stop ? words.STOP_DELETE : words.DELETE
  dialog(byKey, 'delete', title, [element('p', '', explanation)], label, node => {
    node.close()
    if (!canDelete()) return
    if (stop) act('stopAndDelete', { vm: vm.id, name: vm.name })
    else act('delete', { vm: vm.id })
  }, canDelete)
}

function conflicts(vm, row, byKey) {
  const path = element('p', 'path')
  const count = element('p')
  const effect = element('p', '', words.keep[0][1])
  let sandbox = false
  let file, submitted, resolving
  const radios = words.keep.map(([label, description], i) => {
    const radio = element('input')
    radio.type = 'radio'
    radio.name = 'keep'
    radio.checked = i === 0
    radio.addEventListener('change', () => {
      sandbox = i === 1
      text(effect, description)
    })
    return element('label', 'keep', radio, label)
  })
  dialog(byKey, 'wide', row.conflict.title, [path, count, ...radios, effect], words.KEEP, async (node, key, ok) => {
    submitted = file
    const result = await act('resolve', { vm: vm.id, folder: row.folder, file, sandbox }, ok)
    if (result === undefined && modal?.node === node) {
      submitted = null
      modal.update()
    }
  }, ok => {
    if (current?.id !== vm.id) return false
    const item = current.folders.find(item => item.folder === row.folder)
    if (!item?.conflict) return false
    file = item.conflict.file
    if (resolving && !item.resolving && submitted === file) submitted = null
    resolving = item.resolving
    text(path, file)
    text(count, item.conflict.text)
    enabled(ok, submitted !== file && !item.resolving && !item.busy)
    text(ok, item.resolving ? words.KEEPING : words.KEEP)
  })
}

function input(value) {
  const node = element('input')
  node.type = 'text'
  node.value = value
  node.autocomplete = 'off'
  node.spellcheck = false
  return node
}

function chooseFolder(vm, byKey) {
  const path = input('~/')
  path.className = 'path'
  attr(path, 'aria-label', words.folder)
  const places = element('div', 'places')
  let chosen, timer
  function read() {
    const value = path.value
    chosen = null
    refresh()
    clearTimeout(timer)
    timer = setTimeout(async () => {
      const answer = await act('folders', { path: value })
      if (!answer || value !== path.value || !path.isConnected) return
      chosen = answer.folder
      refresh()
      const choices = answer.names.map((full, index) => {
        const name = full.slice(0, -1).split(/[\\/]/).pop()
        const entry = button(icon('folder'), () => {
          path.value = full
          path.focus()
          read()
        })
        entry.tabIndex = index ? -1 : 0
        entry.append(document.createTextNode(name))
        return entry
      })
      const focused = places.contains(document.activeElement)
      places.replaceChildren(...choices)
      places.scrollTop = 0
      if (focused) (choices[0] ?? path).focus()
    }, 90)
  }
  path.addEventListener('input', read)
  path.addEventListener('keydown', event => {
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      places.firstChild?.focus()
    }
  })
  places.addEventListener('focusin', event => {
    if (event.target.tabIndex === 0) return
    places.querySelector('[tabindex="0"]').tabIndex = -1
    event.target.tabIndex = 0
  })
  places.addEventListener('keydown', event => {
    move(event, Array.from(places.children), 'ArrowUp', 'ArrowDown')?.focus()
  })
  const refresh = dialog(byKey, 'wide', words.CHOOSE_FOLDER, [path, places], words.NEXT, (node, key) => {
    node.close()
    connect(vm, path.value, chosen, key)
  }, ok => {
    if (current?.id !== vm.id || !state.folders) return false
    enabled(ok, chosen && !current.connecting)
  })
  read()
}

function connect(vm, path, folder, byKey) {
  const [title, warnings] = vm.connect
  const contents = [element('p', 'path', folder), ...warnings.map(line => element('p', '', line))]
  dialog(byKey, 'wide', title, contents, words.CONNECT, async (node, key, ok) => {
    const answer = await act('connect', { vm: vm.id, path }, ok)
    if (answer !== undefined) node.close()
  }, ok => {
    if (current?.id !== vm.id || !state.folders) return false
    enabled(ok, !current.connecting)
  })
}

function newSandbox(byKey, size = words.sizes[words.medium]) {
  createSandbox(byKey, size, creation => {
    wanted = creation
    if (wanted && !disconnected) render()
  })
}

// ----- First steps -----

function startGuide(first, byKey) {
  const pages = state.vms.length ? [1, 3] : [1, 2, 3]
  if (first) pages.unshift(0)
  guide = { first, pages, at: 0, size: words.medium, folders: state.folders }
  render()
  showPage(byKey)
}

function endGuide(create, byKey) {
  const { first, size } = guide
  guide = null
  if (first) act('guided')
  render()
  appButton.firstChild.focus({ preventScroll: true })
  if (create && !state.vms?.length && !state.creating && state.vms) newSandbox(byKey, words.sizes[size])
}

function showPage(byKey) {
  const focused = document.activeElement !== document.body
  const { pages, at, first } = guide
  const page = pages[at]
  const step = page ? (at + 1 - Number(first)) + ' / ' + (pages.length - Number(first)) : ''
  const [title, description] = page === 1 && !guide.folders ? words.withoutFolders : words.pages[page]
  const heading = element('h1', '', title)
  heading.tabIndex = -1
  const says = element('div', 'says', element('p', 'step', step), heading, element('p', '', description))
  guide.check = null
  if (page === 2) says.append(sizes(title))
  if (page === 3) {
    const check = tipsCheck(words.TIPS_AT_START)
    guide.check = check.firstChild
    says.append(check)
  }
  const create = pages.includes(2)
  const last = at === pages.length - 1
  let label = page ? words.NEXT : words.START_GUIDE
  if (last) label = create ? words.CREATE_SANDBOX : words.BEGIN
  const go = element('div', 'go')
  go.append(button(label, key => {
    if (last) return endGuide(create, key)
    guide.at++
    showPage(key)
  }, 'button strong'))
  if (at) go.append(button(words.BACK, key => {
    guide.at--
    showPage(key)
  }, 'button'))
  go.append(button(words.SKIP, key => endGuide(false, key), page ? 'button quiet' : 'button'))
  says.append(go)
  main.removeAttribute('role')
  main.removeAttribute('id')
  main.className = 'guide'
  main.replaceChildren(says, picture(page))
  if (!page) main.append(button(words.languageName, language, 'button quiet guide-language'))
  window.scrollTo(0, 0)
  if (byKey || focused) heading.focus({ preventScroll: true })
}

function sizes(title) {
  const group = element('div', 'sizes')
  attr(group, 'role', 'radiogroup')
  attr(group, 'aria-label', title)
  words.sizes.forEach((size, i) => {
    const radio = element('input')
    radio.type = 'radio'
    radio.name = 'size'
    radio.checked = guide.size === i
    radio.title = size.facts
    radio.addEventListener('change', () => {
      guide.size = i
      main.lastChild.replaceWith(picture(2))
    })
    const line = element('span', '', element('b', '', size.name), '\u2002', element('small', '', size.text))
    const note = i === words.medium ? words.RECOMMENDED : ''
    group.append(element('label', 'size', radio, line, element('small', '', note)))
  })
  return group
}

function picture(page) {
  const art = svg('svg', { class: 'art', viewBox: '0 0 340 300', role: 'img' })
  const screen = 'var(--screen)', ink = 'var(--screen-ink)', pale = 'var(--screen-ink2)'
  const paper = 'var(--page)', bar = 'var(--sunken)', faint = 'var(--faint)'
  const orange = words.logos.ubuntu.dark
  const rect = (x, y, width, height, rx, fill, stroke = 'none') =>
    art.append(svg('rect', { x, y, width, height, rx, fill, stroke }))
  const shape = (d, fill) => art.append(svg('path', { d, fill }))
  function logo(name, x, y, size, fill = words.logos[name].dark) {
    const transform = 'translate(' + x + ' ' + y + ') scale(' + size / 24 + ')'
    art.append(svg('path', { d: words.logos[name].outline, transform, fill }))
  }
  function label(x, y, value, size, fill, weight = 400, mono = false) {
    const node = svg('text', { x, y, fill, 'font-size': size, 'font-weight': weight,
      'font-family': mono ? 'var(--mono)' : 'inherit' })
    text(node, value)
    art.append(node)
  }
  function tabColor(name) {
    const { light, dark } = words.logos[name]
    return 'light-dark(' + light + ',' + dark + ')'
  }
  rect(0, 0, 340, 300, 14, bar)
  let description = words.pages[page][0]
  if (page === 0) {
    art.append(svg('image', { href: '/icon.png', x: 100, y: 36, width: 140, height: 140 }))
    rect(36, 132, 268, 132, 10, screen)
    ;['ubuntu', 'debian', 'fedora', 'rocky', 'alpine'].forEach((name, i) => logo(name, 60 + i * 49, 158, 24))
    rect(36, 211, 268, 1, 0, 'var(--screen-line)')
    label(60, 242, 'dev:~$', 13, ink, 400, true)
    rect(114, 230, 8, 16, 0, pale)
  } else if (page === 1) {
    rect(27.5, 31.5, 285, 237, 10, paper, 'var(--edge)')
    shape('M28 60V42a10 10 0 0 1 10-10h264a10 10 0 0 1 10 10v18z', bar)
    shape('M36 60V46a6 6 0 0 1 6-6h46a6 6 0 0 1 6 6v14z', paper)
    logo('ubuntu', 44, 45, 10, tabColor('ubuntu'))
    label(59, 54, 'dev', 9.5, 'var(--ink)', 500)
    logo('debian', 104, 45, 10, faint)
    label(119, 54, 'legacy', 9.5, 'var(--muted)', 500)
    logo('fedora', 160, 45, 10, tabColor('fedora'))
    label(175, 54, 'web-test', 9.5, 'var(--muted)', 500)
    rect(40, 72, 260, 122, 7, screen)
    logo('ubuntu', 58, 92, 52)
    ;[[28, 58], [18, 22], [26, 30], [24, 34], [20, 66]].forEach(([a, b], i) => {
      rect(130, 92 + i * 11, a, 4, 2, orange)
      rect(168, 92 + i * 11, b, 4, 2, ink)
    })
    rect(40, 160, 260, 1, 0, 'var(--screen-line)')
    label(58, 181, 'dev:~$', 9.5, ink, 400, true)
    rect(97, 173, 5, 10, 0, pale)
    rect(196, 168, 34, 18, 5, 'rgb(255 255 255 / .12)')
    rect(206, 176, 14, 3, 1.5, ink)
    rect(236, 168, 56, 18, 5, ink)
    rect(247, 176, 34, 3, 1.5, '#24231d')
    if (guide.folders) for (const [y, width] of [[206, 66], [232, 84]]) {
      rect(40, y, 260, 1, 0, 'var(--line)')
      art.append(svg('path', { transform: 'translate(40 ' + (y + 7) + ') scale(.5)',
        d: lines.folder, fill: 'none', stroke: 'var(--muted)', 'stroke-width': 2 }))
      rect(59, y + 11, width, 4, 2, 'var(--ink2)')
      rect(270, y + 11, 30, 4, 2, faint)
    }
  } else if (page === 2) {
    const size = words.sizes[guide.size]
    description = size.facts
    rect(26, 54, 288, 192, 10, screen)
    logo('ubuntu', 48, 106, 88)
    label(164, 98, 'dev', 16, ink, 600, true)
    const facts = [[words.LINUX, words.ubuntu], [words.CPU, size.cpus],
      [words.MEMORY, words.gb[size.memory]], [words.DISK, words.gb[size.disk]]]
    facts.forEach(([key, value], i) => {
      label(164, 130 + i * 25, key, 12.5, orange, 400, true)
      label(222, 130 + i * 25, value, 12.5, ink, 400, true)
    })
  } else {
    description = words.faces.flat().join(', ')
    for (const y of [24, 204]) {
      rect(28.5, y + .5, 111, 71, 7, paper, 'var(--edge)')
      shape('M29 ' + (y + 16) + 'v-8a7 7 0 0 1 7-7h97a7 7 0 0 1 7 7v8z', bar)
      rect(34, y + 22, 101, 32, 4, screen)
      logo('ubuntu', 40, y + 28, 18)
      ;[22, 40, 30].forEach((w, i) => rect(66, y + 29 + i * 6, w, 2.5, 1.2, ink))
      rect(34, y + 60, 40, 2.5, 1.2, faint)
    }
    shape('M34 40v-7a3 3 0 0 1 3-3h20a3 3 0 0 1 3 3v7z', paper)
    logo('ubuntu', 38, 32, 6, tabColor('ubuntu'))
    rect(47, 34, 9, 2.5, 1.2, 'var(--ink2)')
    rect(66, 34, 16, 2.5, 1.2, faint)
    rect(28.5, 114.5, 111, 71, 7, screen, screen)
    for (let i = 0; i < 3; i++) rect(36 + i * 7, 121, 4, 4, 2, 'rgb(255 255 255 / .22)')
    logo('ubuntu', 38, 136, 24)
    ;[20, 44, 34].forEach((w, i) => rect(72, 137 + i * 7, w, 2.5, 1.2, ink))
    label(38, 175, '$', 9, pale, 400, true)
    rect(46, 167, 4, 9, 0, pale)
    rect(50, 209, 68, 7, 3.5, paper)
    rect(55, 211.5, 30, 2.2, 1.1, faint)
    words.faces.forEach(([name, way], i) => {
      label(160, 57 + i * 90, name, 13.5, 'var(--ink)', 600)
      label(160, 76 + i * 90, way, 12, 'var(--muted)')
    })
  }
  attr(art, 'aria-label', description)
  return art
}

watch()
