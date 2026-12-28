const assert = require('node:assert/strict')
const { test } = require('node:test')
const vm = require('node:vm')
const source = require('node:fs').readFileSync('assets/web/screen.js', 'utf8')
const code = source.slice(source.indexOf('function sender('), source.indexOf('function pointer('))

function keyboard(platform = 'MacIntel') {
  const input = {
    classList: { add() {}, remove() {} },
    addEventListener(key, run) { this[key] = run },
  }
  const events = []
  const context = { navigator: { platform } }
  const release = vm.runInNewContext(code + '\nkeyboard', context)(input, {}, e => events.push(e))
  function key(code, name, fields = {}) {
    return { code, key: name, preventDefault() {}, stopPropagation() {}, ...fields }
  }
  return { input, events, release, key }
}

for (const safari of [true, false]) {
  test('a Korean composition keeps its last separator in ' + (safari ? 'Safari' : 'Chrome'), () => {
    const { input, events, key } = keyboard()
    for (const [text, name, code] of [
      ['안녕', ' ', 'Space'], ['하세요', '1', 'Digit1'], ['끝', '.', 'Period'], ['확인', 'Enter', 'Enter'],
    ]) {
      input.compositionstart()
      const e = key(code, name, { isComposing: !safari, keyCode: 229 })
      if (safari) input.compositionend({ data: text })
      input.onkeydown(e)
      if (!safari) input.compositionend({ data: text })
      input.oninput({ inputType: 'insertCompositionText', data: text })
      input.oninput(name === 'Enter' ? { inputType: 'insertLineBreak' } : { inputType: 'insertText', data: name })
      input.onkeyup(e)
    }
    assert.equal(events.map(e => e.type === 'text' ? e.text : e.key === 0xff0d && e.down ? '\n' : '').join(''), '안녕 하세요1끝.확인\n')
  })
}

test('the Command key releases Control even when the letter key-up is missing', () => {
  const { input, events, key } = keyboard()
  for (const end of ['MetaLeft', 'MetaRight', 'letter', 'blur']) {
    const copy = key('KeyC', 'c', { metaKey: true })
    input.onkeydown(copy)
    input.onkeydown(copy)
    if (end === 'blur') input.onblur()
    else if (end === 'letter') {
      input.onkeydown(key('KeyH', 'h'))
      input.onkeyup(key('KeyH', 'h'))
    } else input.onkeyup(key(end, 'Meta'))
    const keys = events.filter(e => e.type === 'key' && e.key !== 104).map(e => e.down ? e.key : -e.key)
    assert.deepEqual(keys, [65507,99,-99,-65507,65507,99,-99,-65507])
    events.length = 0
  }
})

test('a failed send releases input and still gives control back exactly once', async () => {
  const batches = []
  const context = { performance, label: x => x, failure() {}, request: async (_, { events }) => {
    batches.push(Array.from(events, e => e.type))
    if (batches.length === 1) throw Error()
  }}
  const send = vm.runInNewContext(code + '\nsender', context)('1')
  send({ type: 'key', key: 99, down: true })
  send({ type: 'give' })
  await new Promise(resolve => setImmediate(resolve))
  assert.deepEqual(batches, [['key'], ['release','give']])
})

function load(path, start, end, extra, globals) {
  const source = require('node:fs').readFileSync('assets/web/' + path + '.js', 'utf8')
  const piece = source.slice(source.indexOf(start), source.indexOf(end, source.indexOf(start)))
  return vm.runInNewContext(piece.replaceAll('export ', '') + '\n' + extra, globals)
}

test('a screen and a state request do not hold two connections open', async () => {
  const headers = {}
  const request = load('app', 'async function request(', '\n}', '}; request', {
    screenActive: true, tabHeaders: () => headers, secret: null, AbortSignal, performance,
    fetch: async () => ({ ok: true, status: 204 }),
  })
  await request('state?seen=7', null, new AbortController())
  assert.equal(headers.Prefer, undefined)
})

test('refresh keeps the identity of the tab that took control', () => {
  const saved = new Map()
  const sessionStorage = { getItem: k => saved.get(k), setItem: (k, v) => saved.set(k, v) }
  let n = 0
  const id = () => load('sidebar', 'const tabId =', 'export function tabHeaders', 'tabId', {
    sessionStorage, crypto: { randomUUID: () => String(++n) },
  })
  assert.equal(id(), id())
})

test('a one-time card follows the container through creation, failure and removal', () => {
  const data = { containers: { rows: [] }, pending: [{ name: 'one' }] }
  const state = { vms: [{ id: '1' }], inside: { serial: 1, vms: { 1: data }, events: [] } }
  const target = { childElementCount: 0, replaceChildren(...nodes) { this.childElementCount = nodes.length } }
  const { password, passwords } = load('guest-draft', 'const secrets =', 'function suggested(', '({ password, passwords })', {
    state, words: {}, t() {}, button() {}, iconButton() {}, element: () => ({ remove() {} }),
  })
  const add = () => password('1', { container: 'one' }, 1)
  const count = () => { passwords('1', target); return target.childElementCount }
  add()
  add()
  assert.equal(count(), 1)
  data.pending = []
  assert.equal(count(), 0)
  data.containers.rows = [{ name: 'one', id: 'initial' }]
  add()
  assert.equal(count(), 1)
  data.containers.rows = [{ name: 'one', id: 'replacement' }]
  assert.equal(count(), 0)
})

test('the selected size survives frames and only the last key resizes the screen', () => {
  const size = { append() {}, selectedIndex: 1 }
  const timers = new Map(), events = []
  const scope = {
    document: { activeElement: size }, button() {}, attr() {}, label: s => s, menuButton: () => ({ offer() {}, count: () => 0 }),
    element: tag => tag === 'select' ? size : {},
    sizes: [['small', 1280, 800], ['large', 1920, 1200], ['phone', 390, 844]],
    clearTimeout: id => timers.delete(id),
    setTimeout(fn, delay) { assert.equal(delay, 400); timers.set(fn, fn); return fn },
  }
  const controls = source.slice(source.indexOf('function controls('), source.indexOf('function status('))
  const menu = vm.runInNewContext(controls + '\ncontrols', scope)(e => events.push(e))
  size.onkeydown?.({ key: 'ArrowDown' })
  size.value = '1920 × 1200'
  size.onchange()
  menu.update(1280, 800)
  assert.equal(size.value, '1920 × 1200')
  size.selectedIndex = 2
  size.onkeydown?.({ key: 'ArrowDown' })
  size.onchange()
  assert.equal(events.length, 0)
  assert.equal(timers.size, 1)
  for (const fire of timers.keys()) fire()
  assert.equal(events[0].w, 390)
  size.onpointerdown()
  size.selectedIndex = 0
  size.onchange()
  assert.equal(events[1].w, 1280)
})

test('the model button recognises whole names behind provider prefixes', () => {
  const agent = { replaceChildren(mark) { this.mark = mark } }
  const draft = {}
  const symbols = require('node:fs').readFileSync('assets/web/scene.svg', 'utf8')
  const globals = {
    draft, agent, head: null, vm: { id: '1' }, state: { ai: { vms: {} } },
    context: { agent() {} }, provider: () => draft.provider,
    attr() {}, element() {}, label: () => 'Default',
    document: { querySelectorAll: () => Array.from(symbols.matchAll(/<symbol id="(film-\w+)"[^>]*data-models="([^"]*)"/g),
      ([, id, models]) => ({ id, dataset: { models } })) },
    svg: (_, attrs) => ({ ...attrs, append(use) { this.href = use.href } }),
  }
  load('ai', 'export function providerMark(', 'export async function action(', '', globals)
  const refresh = load('chat', 'function refresh()', '    text(preset,', '}; refresh', globals)
  for (const [provider, model, href] of [
    ['Codex', 'gPt-5', '#film-codex'], ['Codex', null, '#film-codex'],
    ['Claude', 'GPT', '#film-codex'], ['OpenCode', 'o3-mini', '#film-opencode'],
    ['OpenRouter', 'openrouter/anthropic/SoNNeT-5', '#film-claude'],
    ['Cursor', 'openrouter/magistral-small', '#film-mistral'],
    ['Copilot', 'groking', '#film-copilot'], ['Custom', 'gptish', '#film-custom'],
    ['Codex', 'Qwen-3', '#film-qwen'], ['Claude', 'glm-5', '#film-glm'],
  ]) {
    Object.assign(draft, { provider, model })
    refresh()
    assert.equal(agent.mark.href, href)
    assert.equal(agent.mark.width, 14)
  }
})

test('the composer uses the default when a model or its effort disappears', () => {
  const chat = require('node:fs').readFileSync('assets/web/chat.js', 'utf8')
  const code = chat.slice(chat.indexOf('  function refresh()'), chat.indexOf('    text(preset,'))
  const draft = {provider:'Claude', model:'old', effort:'high'}
  const data = {modelsReady:true, models:[{id:'old',name:'Old',efforts:['low']}]}
  const agent = {replaceChildren() {}}
  const refresh = vm.runInNewContext(code + '}\nrefresh', {
    draft, agent, head:null, vm:{id:'1'}, state:{ai:{vms:{}}},
    context:{agent:()=>data}, provider:()=>draft.provider,
    attr(){}, element(){}, modelMark(){}, label:()=> 'Default',
  })
  refresh()
  assert.equal(draft.effort, null)
  assert.equal(agent.title, 'Claude · Old')
  data.models=[]
  refresh()
  assert.equal(draft.model, null)
  assert.equal(agent.title, 'Claude · Default')
})

test('unsent messages refused by a held screen give it back once and go after the confirmation', async () => {
  const chat = require('node:fs').readFileSync('assets/web/chat.js', 'utf8')
  const code = chat.slice(chat.indexOf('function holdLine('), chat.indexOf('export function composer(')) +
    chat.slice(chat.indexOf('function waiting()'), chat.indexOf('function running('))
  const element = (tag, cls, ...children) => ({ cls, children, hidden: false, classList: { toggle() {} } })
  const button = (label, run) => ({ ...element('button', '', label), run, addEventListener() {} })
  const sent = []
  const state = { ai: { vms: { 1: { holds: [] } } } }
  const queue = vm.runInNewContext(code + '\nwaiting', {
    state, element, button, label: key => key, rows() {}, iconButton() {}, sign() {}, queueMicrotask,
    visible: (node, on) => { node.hidden = !on }, text: (node, value) => { node.text = value },
    action: async task => { sent.push(task); return {} },
  })()
  const head = { id: 'c', vm: '1', unsent: true, waiting: ['first'] }
  const hold = queue.children[1]
  const [send, give] = [queue.children[0].children[1], hold.children[1]]
  const show = value => {
    state.ai.vms[1].holds = value ? [{ draft: 'queue', chat: 'c', state: value, line: 'blocked', button: 'give' }] : []
    queue.update(head)
  }
  show('Mine')
  assert.equal(hold.hidden, false)
  assert.equal(send.hidden, true)
  assert.equal(give.disabled, false)
  await give.run(false, give, 1)
  assert.deepEqual(sent.map(t => [t.op, t.queue, t.text]), [['giveBack', true, 'first']])
  show('Giving')
  assert.equal(give.disabled, true)
  show('Ready')
  show('Ready')
  assert.equal(JSON.stringify(sent.slice(1)), JSON.stringify([{ op: 'sendWaiting', chat: 'c', expected: 'first' }]))
  assert.equal(hold.hidden, true)
  show(null)
  assert.equal(send.hidden, false)
})

test('Work is available while a sandbox is on or has a chat', () => {
  const side = require('node:fs').readFileSync('assets/web/sidebar.js', 'utf8')
  const code = side.slice(side.indexOf('function hasWork('), side.indexOf('function sections('))
  const chats = []
  const hasWork = vm.runInNewContext(code + '\nhasWork', { chats: () => chats })
  const sandbox = { id: 'd', on: false }
  assert.equal(hasWork(sandbox), false)
  sandbox.on = true
  assert.equal(hasWork(sandbox), true)
  chats.push('first')
  sandbox.on = false
  assert.equal(hasWork(sandbox), true)
  chats.pop()
  assert.equal(hasWork(sandbox), false)
})

function screenSheet() {
  const code = source.slice(source.indexOf('function addressField('), source.indexOf('function status('))
  const elements = {}
  const create = (tag, cls, ...children) => {
    const el = { addEventListener() {}, classList: { toggle() {} }, focus() { this.focused = true }, children }
    elements[cls || tag] = el
    return el
  }
  const context = {
    attr() {}, label: (key, fields) => fields?.host || key, element: create,
    text(el, value) { el.text = value }, visible(el, value) { el.hidden = !value },
    button() { return {} }, document: { documentElement: {} },
    menuButton: () => ({ offer() {}, count: () => 0 }), rows() {}, closeMenu() {},
  }
  const make = vm.runInNewContext(code + '\nemptyScreen', context)
  return { sheet: make(() => {}, true), elements, doc: context.document }
}

test('the sheet keeps the address on failure and waits for the first picture', () => {
  const { sheet, elements } = screenSheet()
  const empty = {kind: 'on', holder: 'Nobody', windows: 0, opening: false}
  assert(sheet.update(empty, true, false))
  assert(elements.input.focused)
  elements.input.value = 'example.com'
  sheet.update({ ...empty, opening: true, host: 'example.com' }, false, false)
  assert.equal(elements['screen-loading'].text, 'example.com')
  assert(elements['screen-address'].hidden)
  sheet.update(empty, false, false)
  assert.equal(elements.input.value, 'example.com')
  assert(!elements['screen-address'].hidden)
  sheet.update({ ...empty, holder: 'Agent' }, false, false)
  assert(elements['screen-address'].hidden)
  assert(sheet.update({ ...empty, windows: 1 }, false, false))
  assert(!sheet.update({ ...empty, windows: 1 }, true, false))
  assert(sheet.node.inert)
  assert(!sheet.update({ kind: 'on' }, true, false))
})

test('the sheet keeps its last contents as the first window fades in', () => {
  for (const opening of [true, false]) {
    const { sheet, elements } = screenSheet()
    const empty = { kind: 'on', windows: 0, holder: 'Nobody' }
    sheet.update(empty, true, false)
    elements.input.value = 'example.com'
    if (opening) sheet.update({ ...empty, opening, host: 'example.com' }, false, false)
    const window = { kind: 'on', windows: 1, holder: opening ? 'Nobody' : 'Agent' }
    assert(sheet.update(window, false, false))
    for (const picture of [true, false, true]) {
      assert(!sheet.update(window, picture, false))
      assert(sheet.node.inert)
      assert.equal(elements.strong.hidden, opening)
      assert.equal(elements['screen-loading'].hidden, !opening)
      if (opening) assert.equal(elements['screen-loading'].text, 'example.com')
      assert.equal(elements['screen-address'].hidden, opening)
      assert.equal(elements.input.value, 'example.com')
    }
    sheet.update(empty, true, false)
    assert.equal(elements.input.value, '')
  }
})

// A small document: enough for the strip, the tiles and the menus.
function page() {
  class Node {
    constructor(tag, cls = '') {
      Object.assign(this, { tag, className: cls, children: [], attrs: {}, style: {}, dataset: {}, hidden: false, scrollLeft: 0 })
      const classes = new Set(cls.split(' ').filter(Boolean))
      this.classes = classes
      this.classList = {
        toggle: (name, on = !classes.has(name)) => on ? classes.add(name) : classes.delete(name),
        add: name => classes.add(name), remove: name => classes.delete(name), contains: name => classes.has(name),
      }
    }
    append(...nodes) { for (const n of nodes) this.insertBefore(n, null) }
    prepend(n) { this.insertBefore(n, this.children[0] ?? null) }
    insertBefore(n, before) {
      n.remove()
      n.parentNode = this
      const at = before ? this.children.indexOf(before) : -1
      if (at < 0) this.children.push(n)
      else this.children.splice(at, 0, n)
    }
    remove() {
      if (!this.parentNode) return
      this.parentNode.children.splice(this.parentNode.children.indexOf(this), 1)
      this.parentNode = null
    }
    get firstChild() { return this.children[0] ?? null }
    addEventListener() {}
    focus() {}
    contains(n) { return n === this || this.children.some(c => c.contains(n)) }
    getBoundingClientRect() { return { left: 0, right: 100, top: 0, bottom: 28 } }
    setAttribute(name, value) { this.attrs[name] = String(value) }
    getAttribute(name) { return this.attrs[name] ?? null }
    querySelector(selector) {
      assert.equal(selector, ':scope > svg')
      return this.children.find(c => c.localName === 'svg') ?? null
    }
  }
  const element = (tag, cls, ...children) => {
    const n = new Node(tag, cls)
    if (children.length === 1 && typeof children[0] === 'string') n.text = children[0]
    else n.append(...children)
    return n
  }
  const context = {
    element, sizes: [], setTimeout, clearTimeout,
    document: { activeElement: null, documentElement: {} },
    attr(n, name, value) { n.attrs[name] = String(value) },
    label: (key, fields) => fields?.name ? key + ' ' + fields.name : key,
    text(n, value) { n.text = value }, visible(n, on) { n.hidden = !on },
    button(content, run, cls) {
      const n = element('button', cls, content)
      n.click = () => { if (n.attrs['aria-disabled'] !== 'true') run(false, n, 1) }
      return n
    },
    iconButton: (name, label, run) => context.button(name, run, 'icon'),
    appIcon() { const n = element('span', 'guest-icon'); n.update = item => { n.item = item }; return n },
    menuButton(app, entries, name) { const n = element('div', 'menu-at', name); n.entries = entries; return n },
    closeMenu() {},
  }
  const app = require('node:fs').readFileSync('assets/web/app.js', 'utf8')
  vm.runInNewContext(app.slice(app.indexOf('function rows('), app.indexOf('// ----- Connection')), context)
  const parts = source.slice(source.indexOf('function controls('), source.indexOf('function status('))
  vm.runInNewContext(parts, context)
  return context
}

function find(node, cls) {
  if (node.classes?.has(cls)) return node
  for (const child of node.children ?? []) {
    const found = find(child, cls)
    if (found) return found
  }
}

const editor = { id: 'org.gnome.TextEditor', name: 'Text Editor', icon: '/icon/aaaaaaaaaaaaaaaaaaaaaa' }
const installed = n => Array.from({ length: n }, (_, i) => ({ id: 'org.app.A' + i, name: 'App ' + i }))

test('the strip names each window and only a free screen shows or closes it', () => {
  const events = []
  const strip = page().windowStrip(e => events.push({ ...e }))
  const list = [{ id: 4, app: 'org.gnome.TextEditor', title: '', focused: true },
    { id: 5, app: 'firefox', title: 'News', focused: false }]
  strip.update(null, [editor], true)
  assert(strip.hidden)
  strip.update([], [editor], true)
  assert(strip.hidden)
  strip.update(list, [editor], true)
  assert(!strip.hidden)
  assert.equal(strip.attrs['aria-label'], 'ai.screen.windows')
  const [first, second] = strip.children
  const [show, close] = first.children
  assert.equal(show.title, 'Text Editor')
  assert.equal(show.children[0].item, editor)
  assert(first.classes.has('focused'))
  assert.equal(second.children[0].title, 'News')
  assert.equal(second.children[0].children[0].item.name, 'firefox')
  assert(!second.classes.has('focused'))
  assert.equal(close.attrs['aria-label'], 'ai.screen.close_window Text Editor')
  second.children[0].click()
  close.click()
  assert.deepEqual(events, [{ type: 'window', id: 5, close: false }, { type: 'window', id: 4, close: true }])
  // An agent, another place or a followed chat keeps the windows out of reach.
  strip.update(list, [editor], false)
  assert(!strip.hidden)
  assert(close.hidden)
  assert.equal(show.attrs['aria-disabled'], 'true')
  second.children[0].click()
  assert.equal(events.length, 2)
  strip.update([list[1]], [editor], true)
  assert.deepEqual(strip.children, [second])
})

test('the empty sheet offers eight apps as tiles and all of them in a menu', () => {
  const events = []
  const sheet = page().emptyScreen(e => events.push({ ...e }), false)
  const empty = { kind: 'on', windows: 0, holder: 'Nobody', list: [] }
  sheet.offer(installed(10))
  sheet.update(empty, true, false)
  const tiles = find(sheet.node, 'screen-apps')
  const grid = find(tiles, 'screen-tiles')
  const more = find(tiles, 'menu-at')
  assert(!tiles.hidden)
  assert.equal(grid.children.length, 8)
  assert.equal(grid.children[2].title, 'App 2')
  grid.children[2].click()
  assert(!more.hidden)
  assert.equal(more.text, 'ai.screen.open_app')
  const entries = more.entries()
  assert.equal(entries.length, 10)
  assert.equal(entries[9].label, 'App 9')
  assert.equal(entries[9].mark.item.id, 'org.app.A9')
  entries[9].run()
  assert.deepEqual(events, [{ type: 'app', id: 'org.app.A2' }, { type: 'app', id: 'org.app.A9' }])
  sheet.offer(installed(3))
  assert.equal(grid.children.length, 3)
  assert(more.hidden)
  for (const data of [{ ...empty, list: null }, { ...empty, holder: 'Agent' }, { ...empty, opening: true }]) {
    sheet.update(data, true, false)
    assert(tiles.hidden, JSON.stringify(data))
  }
  sheet.update(empty, true, true)
  assert(tiles.hidden)
  sheet.update(empty, true, false)
  assert(!tiles.hidden)
  sheet.offer([])
  assert(tiles.hidden)
})

test('the open app button needs windows, a window list, apps and a free screen', () => {
  const events = []
  const menu = page().controls(e => events.push({ ...e }))
  const button = find(menu, 'menu-at')
  const shown = { list: [], opening: false }
  menu.offer([editor], true)
  menu.show(false, shown)
  assert(!button.hidden)
  assert.equal(menu.children.indexOf(button) + 2, menu.children.findIndex(n => n.text === 'ai.screen.address'))
  const [entry] = button.entries()
  assert.equal(entry.label, 'Text Editor')
  assert.equal(entry.disabled, false)
  entry.run()
  assert.deepEqual(events, [{ type: 'app', id: 'org.gnome.TextEditor' }])
  menu.show(false, { ...shown, opening: true })
  assert.equal(button.entries()[0].disabled, true)
  for (const [empty, data, apps, free] of [[true, shown, [editor], true], [false, { list: null }, [editor], true],
    [false, shown, [], true], [false, shown, [editor], false]]) {
    menu.offer(apps, free)
    menu.show(empty, data)
    assert(button.hidden)
  }
})

test('a menu keeps its marks and a long menu scrolls in the room of the screen', () => {
  const dom = page()
  const app = require('node:fs').readFileSync('assets/web/app.js', 'utf8')
  const update = app.slice(app.indexOf('function updateMenu('), app.indexOf("document.addEventListener('pointerdown'"))
  const place = app.slice(app.indexOf('function positionMenu('), app.indexOf('function menuButton('))
  const menu = dom.element('div', 'menu')
  const room = { bottom: 300, top: 0 }
  const opener = Object.assign(dom.element('button'), {
    isConnected: true, closest: cls => cls === '.menu-room' ? { getBoundingClientRect: () => room } : null,
    getBoundingClientRect: () => ({ top: 100, bottom: 130 }),
  })
  menu.scrollHeight = 400
  const check = () => { const n = dom.element('svg'); n.localName = 'svg'; return n }
  const mark = dom.element('span', 'guest-icon', check())
  let entries = [{ id: 'a', label: 'Text Editor', mark, run() {} }]
  const context = {
    popup: { menu, opener, entries: () => entries }, innerHeight: 900, tip: null, bar: { offsetHeight: 40 },
    button: dom.button, attr: dom.attr, text(n, value) { n.children = n.children.filter(c => c === mark); n.text = value },
    icon: check, closeMenu() {},
  }
  vm.runInNewContext(app.slice(app.indexOf('function rows('), app.indexOf('// ----- Connection')), context)
  const run = vm.runInNewContext(update + place + '\nupdateMenu', context)
  for (let i = 0; i < 2; i++) {
    run()
    const [item] = menu.children
    assert.equal(item.children[0], mark)
    assert(item.classes.has('marked'))
    assert(mark.children.length === 1)
  }
  // 170 px below, 60 px above inside the screen: the menu goes down and scrolls.
  assert(!menu.classes.has('up'))
  assert.equal(menu.style.maxHeight, '162px')
  entries = [{ id: 'a', label: 'Text Editor', run() {}, checked: true }]
  menu.scrollHeight = 40
  run()
  assert.equal(menu.style.maxHeight, '')
  assert.equal(menu.children[0].children.length, 1)
})

test('the screen removal row is disabled until completion and shows a failed removal', () => {
  const remove = {}
  const row = load('screen', 'export function removeScreen(', '// Packet boundaries', 'removeScreen', {
    element: (tag, cls, ...children) => ({ children, setAttribute() {} }),
    button: () => remove, label: key => key, attr() {},
    visible: (node, on) => { node.hidden = !on },
    text: (node, value) => { node.text = value },
  })('dev')
  row.update({ screenInstalled: false })
  assert(row.hidden)
  row.update({ screenInstalled: true })
  assert(!row.hidden)
  assert(!remove.disabled)
  row.update({ screenInstalled: true, screenRemoving: true })
  assert(!row.hidden)
  assert(remove.disabled)
  assert.equal(remove.text, 'screen.removing')
  row.update({ screenInstalled: true, screenRemovalError: 'Failed' })
  assert(!remove.disabled)
  assert.equal(remove.text, 'screen.remove')
  assert.equal(row.children.at(-1).text, 'Failed')
  row.update({ screenInstalled: false })
  assert(row.hidden)
})

test('the source notice starts below the installation sizes', () => {
  const details = load('guest-actions', 'export function installDetails(', 'export function meter(', 'installDetails', {
    element: (_, __, value) => ({ value, lines: [], append(p) { this.lines.push(p.value) } }),
  })
  assert.deepEqual(details({summary:'11 GB\nMozilla', gone:[], extra:[]}).lines, ['11 GB', 'Mozilla'])
})

test('a refusal from the sandbox reopens only the sending tab’s question', async () => {
  const questions = []
  const make = load('screen', 'export function removeScreen(', '// Packet boundaries', 'removeScreen', {
    state: { vms: [{ id: 'dev', name: 'dev' }] }, document: { querySelector() { return null } },
    element: (_, cls, ...children) => ({ children, isConnected: true, setAttribute() {} }), button: (_, click) => ({click}),
    attr() {}, label: key => key, visible() {}, text(node, value) { node.text = value },
    dialog(_, cls, title, parts, submit, accept) { questions.push({ problem: parts.at(-1), accept }) },
    request: async () => ({}),
  })
  const first = make('dev')
  const second = make('dev')
  const warning = { screenInstalled: true, screenRefused: true, screenRemovalError: 'In use' }
  first.update({ screenInstalled: true })
  first.children[1].children[1].click(false)
  await questions[0].accept({ close() {} }, null, {})
  for (const item of [first, first, second]) item.update(warning)
  assert.equal(questions.length, 2)
  assert.equal(questions[1].problem.text, 'In use')
})

test('a delayed empty screen leaves the keyboard in the chat', () => {
  const { sheet, elements, doc } = screenSheet()
  doc.activeElement = { tagName: 'TEXTAREA' }
  sheet.update({ kind: 'on', windows: 0 }, true, false)
  assert(!elements.input.focused)
})

test('an unknown window count neither uncovers the sheet nor uses up the first click', () => {
  const { sheet, elements } = screenSheet()
  sheet.update({ kind: 'on' }, false, false)
  sheet.update({ kind: 'on', windows: 0 }, true, false)
  assert(elements.input.focused)
  assert(sheet.update({ kind: 'on' }, false, false))
  assert(!sheet.node.inert)
})

test('opening without an address has a caption even for an agent', () => {
  const { sheet, elements } = screenSheet()
  sheet.update({ kind: 'on', windows: 0, holder: 'Agent', opening: true }, false, false)
  assert.equal(elements['screen-loading'].text, 'ai.screen.opening_any')
})

test('Option and AltGr text release the modifiers before a composed character', () => {
  for (const windows of [false, true]) {
    const { input, events, key } = keyboard(windows ? 'Win32' : 'MacIntel')
    if (windows) input.onkeydown(key('ControlLeft', 'Control', { ctrlKey: true }))
    input.onkeydown(key('AltRight', 'Alt', { altKey: true, ctrlKey: windows }))
    input.onkeydown(key('KeyQ', '@', { altKey: true, ctrlKey: windows, getModifierState: name => windows && name === 'AltGraph' }))
    assert.equal(events.at(-1).text, '@')
    assert(events.slice(windows ? 2 : 1, -1).every(e => e.down === false))
    assert.equal(events.length, windows ? 5 : 3)
    input.onkeydown(key('KeyQ', '@', { altKey: true, ctrlKey: windows }))
    assert.equal(events.at(-1).text, '@')
  }
})

function addressActions() {
  const code = source.slice(source.indexOf('function controls('), source.indexOf('function status('))
  const doc = { documentElement: {} }, timers = new Set(), events = []
  const create = (tag, cls, ...children) => ({
    tag, cls, children, append() {}, addEventListener() {}, classList: { toggle() {} },
    focus() { doc.activeElement = this }, reportValidity() { return true },
  })
  const context = {
    document: doc, sizes: [], element: create,
    label: (key, fields) => fields?.host || key,
    button(label, click) { return { ...create('button'), click } },
    attr(el, name, value) { el[name] = String(value) },
    text(el, value) { el.text = value }, visible(el, value) { el.hidden = !value },
    setTimeout(fn) { timers.add(fn); return fn }, clearTimeout(fn) { timers.delete(fn) },
    menuButton: () => ({ offer() {}, count: () => 0 }), rows() {}, closeMenu() {},
  }
  const { controls, emptyScreen } = vm.runInNewContext(code + '\n({ controls, emptyScreen })', context)
  const send = e => events.push(e)
  const menu = controls(send)
  const sheet = emptyScreen(send, true)
  return { menu, sheet, doc, timers, events }
}

test('both address fields ignore held Enter and wait for acknowledgement before a second open', () => {
  for (const empty of [true, false]) {
    const { menu, sheet, events, timers } = addressActions()
    const state = { kind: 'on', windows: empty ? 0 : 1, holder: 'Nobody' }
    const show = data => empty ? sheet.update(data, false, false) : menu.show(false, data)
    show(state)
    const [field, open] = empty ? sheet.node.children[2].children : menu.children.slice(2)
    if (!empty) open.click()
    field.value = 'example.com'
    const enter = repeat => field.onkeydown({ key: 'Enter', repeat, preventDefault() {} })
    enter(true)
    assert.equal(events.length, 0)
    enter(false)
    enter(false)
    open.click()
    assert.equal(events.length, 1)
    assert.equal(timers.size, 1)
    show({ ...state, problem: 'refused' })
    assert.equal(timers.size, 0)
    if (!empty) open.click()
    enter(false)
    assert.equal(events.length, 2)
    for (const fire of [...timers]) fire()
    if (!empty) open.click()
    enter(false)
    assert.equal(events.length, 3)
  }
})

test('the top address button keeps focus and announces opening, completion and refusal', () => {
  const { menu, doc } = addressActions()
  const [, , field, open, status] = menu.children
  const state = { kind: 'on', windows: 1 }
  menu.show(false, state)
  open.click()
  assert.equal(doc.activeElement, field)
  field.value = '한글.example/path'
  field.onkeydown({ key: 'Enter', preventDefault() {} })
  assert.equal(doc.activeElement, open)
  assert(field.hidden)
  menu.show(false, { ...state, opening: true, host: '한글.example' })
  assert.equal(status.role, 'status')
  assert.equal(status.text, '한글.example')
  assert.equal(open['aria-label'], '한글.example')
  assert.equal(open['aria-busy'], 'true')
  menu.show(false, state)
  assert.equal(open['aria-busy'], 'false')
  assert.equal(status.text, 'scene.auto.done')
  open.click()
  field.onkeydown({ key: 'Escape', stopPropagation() {} })
  assert.equal(doc.activeElement, open)
  open.click()
  open.click()
  menu.show(false, { ...state, problem: 'refused' })
  assert.equal(status.text, 'refused')
})

test('a sandbox with an old kernel opens the new sandbox form', () => {
  const clicks = []
  const unavailable = load('guest-actions', 'function unavailable(', '\n}', '}; unavailable', {
    words: { NEW: 'New sandbox' }, busy() {}, t: key => key,
    element() { return { append(item) { this.last = item } } },
    button(label, click) { return { label, click } },
    details: () => [],
    newSandbox(...args) { clicks.push(args) },
  })
  const line = unavailable({ id: '1' }, { action: 'new', text: 'kernel' })
  assert.equal(line.last.label, 'New sandbox')
  line.last.click(true, line.last)
  assert.deepEqual(clicks, [[true]])
})

test('the Arabic pool diagram keeps each size and version together', () => {
  const source = require('node:fs').readFileSync('assets/web/scene.js', 'utf8')
  const mixed = vm.runInNewContext(source.slice(source.indexOf('function mixedLabels'), source.indexOf('export const Film')) + '\nmixedLabels')
  const line = 'Ubuntu 26.04 · معالج واحد · 512 MB'
  const isolated = '\u2068Ubuntu 26.04\u2069 · \u2068معالج واحد\u2069 · \u2068512 MB\u2069'
  assert.equal(mixed(line), isolated)
  assert.equal(mixed(isolated), isolated)
  assert.equal(mixed('dev · 512 MB\nنعم'), 'dev · 512 MB\nنعم')
})
