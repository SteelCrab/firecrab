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

test('a failed send releases all input once', async () => {
  const batches = []
  const context = { performance, label: x => x, failure() {}, request: async (_, { events }) => {
    batches.push(Array.from(events, e => e.type))
    if (batches.length === 1) throw Error()
  }}
  const send = vm.runInNewContext(code + '\nsender', context)('1')
  send({ type: 'key', key: 99, down: true })
  await new Promise(resolve => setImmediate(resolve))
  assert.deepEqual(batches, [['key'], ['release']])
})

function load(path, start, end, extra, globals) {
  const source = require('node:fs').readFileSync('assets/web/' + path + '.js', 'utf8')
  const piece = source.slice(source.indexOf(start), source.indexOf(end, source.indexOf(start)))
  return vm.runInNewContext(piece.replaceAll('export ', '') + '\n' + extra, globals)
}

test('a screen and a state request do not hold two connections open', async () => {
  const headers = {}
  const request = load('app', 'async function request(', '\n}', '}; request', {
    screenActive: true, tabHeaders: () => headers, secret: null, AbortSignal, performance, Blob,
    fetch: async () => ({ ok: true, status: 204 }),
  })
  await request('state?seen=7', null, new AbortController())
  assert.equal(headers.Prefer, undefined)
})

test('refresh keeps the identity of the viewing tab', () => {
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
    document: { activeElement: size }, stepIcon() {}, button() {}, attr() {}, label: s => s, menuButton: () => ({ offer() {}, count: () => 0 }),
    element: tag => tag === 'select' ? size : {},
    sizes: [['small', 1280, 800], ['large', 1920, 1200], ['phone', 390, 844]],
    clearTimeout: id => timers.delete(id),
    setTimeout(fn, delay) { assert.equal(delay, 400); timers.set(fn, fn); return fn },
  }
  const controls = source.slice(source.indexOf('function controls('), source.indexOf('function status('))
  const menu = vm.runInNewContext(controls + '\ncontrols', scope)(e => events.push(e))
  size.value = '1280 × 800'
  menu.update(1280, 800)
  assert.equal(size.title, '1280 × 800')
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
  const agent = { replaceChildren(mark, text) { this.mark = mark; this.text = text } }
  const draft = {}
  const symbols = require('node:fs').readFileSync('assets/web/scene.svg', 'utf8')
  const globals = {
    draft, agent, head: null, vm: { id: '1' }, state: { ai: { vms: {} } },
    context: { agent() {} }, provider: () => draft.provider,
    attr() {}, element: (_, __, name) => name, label: () => 'Default',
    document: { querySelectorAll: () => Array.from(symbols.matchAll(/<symbol id="(film-\w+)"[^>]*data-models="([^"]*)"/g),
      ([, id, models]) => ({ id, dataset: { models } })) },
    svg: (_, attrs) => ({ ...attrs, append(use) { this.href = use.href } }),
  }
  load('ai', 'export function providerMark(', 'export async function action(', '', globals)
  const refresh = load('chat', 'function refresh()', '    text(preset,', '}; refresh', globals)
  for (const [provider, model, href] of [
    ['Codex', 'gPt-5', '#film-codex'], ['Codex', null, '#film-codex'],
    ['Codex-2', null, '#film-codex'], ['Grok-2', 'qwen3-coder', '#film-qwen'],
    ['Claude', 'GPT', '#film-codex'], ['OpenCode', 'o3-mini', '#film-opencode'],
    ['OpenRouter', 'openrouter/anthropic/SoNNeT-5', '#film-claude'],
    ['Cursor', 'openrouter/magistral-small', '#film-mistral'],
    ['Copilot', 'groking', '#film-copilot'], ['Custom', 'gptish', '#film-custom'],
    ['Codex', 'qwen3-coder', '#film-qwen'], ['Codex', 'qwen2.5-coder:7b', '#film-qwen'],
    ['Codex', 'Qwen-3', '#film-qwen'], ['Claude', 'glm-5', '#film-glm'],
  ]) {
    Object.assign(draft, { provider, model })
    refresh()
    assert.equal(agent.mark.href, href)
    assert.equal(agent.mark.width, 14)
  }
  globals.context.agent = () => ({
    models: [{ id: 'auto', name: 'GPT-6.3-Astra', standard: true, efforts: [] }],
    defaultModel: 'Default',
  })
  Object.assign(draft, { provider: 'Claude', model: null })
  refresh()
  assert.equal(agent.mark.href, '#film-codex')
  assert.equal(agent.text, 'GPT-6.3-Astra')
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
  assert.equal(agent.title, 'Claude')
})

test('unsent messages wait for an explicit retry', async () => {
  const chat = require('node:fs').readFileSync('assets/web/chat.js', 'utf8')
  const code = chat.slice(chat.indexOf('function waiting()'), chat.indexOf('function running('))
  const element = (tag, cls, ...children) => ({ cls, children, hidden: false, classList: { toggle() {} } })
  const button = (label, run) => ({ ...element('button', '', label), run, addEventListener() {} })
  const sent = []
  const state = {}
  const queue = vm.runInNewContext(code + '\nwaiting', {
    state, element, button, label: key => key, rows() {}, iconButton() {}, sign() {}, queueMicrotask,
    visible: (node, on) => { node.hidden = !on }, text: (node, value) => { node.text = value },
    action: async task => { sent.push(task); return {} },
  })()
  const head = { id: 'c', vm: '1', unsent: true, waiting: ['first'] }
  const send = queue.children[0].children[1]
  queue.update(head)
  assert.equal(send.hidden, false)
  assert.equal(sent.length,0)
  await send.run(true,send,0)
  assert.equal(JSON.stringify(sent), JSON.stringify([{ op: 'sendWaiting', chat: 'c', expected: 'first' }]))
})

test('Work stays in place when a sandbox switches off', () => {
  const side = require('node:fs').readFileSync('assets/web/sidebar.js', 'utf8')
  const code = side.slice(side.indexOf('function hasWork('), side.indexOf('function sections('))
  const hasWork = vm.runInNewContext(code + '\nhasWork', { chats: () => [] })
  assert.equal(hasWork({id:'d', on:false}), true)
  assert.equal(hasWork({id:'d', on:true}), true)
  assert.equal(hasWork(null), false)
})

function screenSheet() {
  const p = page(), events = []
  const sheet = p.emptyScreen(e => events.push(e),true,async () => ({ apps: [], first: 0 }), () => {})
  const elements = {}
  function collect(node) {
    elements[node.className || node.tag] = node
    for (const child of node.children) collect(child)
  }
  collect(sheet.node)
  return { sheet, elements, doc:p.document, events }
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
  assert(!elements['screen-address'].hidden)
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
      assert.equal(elements.strong, undefined)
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
    replaceChildren(...nodes) { this.children = []; this.append(...nodes) }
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
    focus() { this.focused = true }
    scrollIntoView() {}
    blur() {this.focused = false}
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
    element, sizes: [], setTimeout, clearTimeout, icon: name => element('i', name),
    stepIcon: name => element('i', name),
    document: { activeElement: null, documentElement: {} },
    attr(n, name, value) { n.attrs[name] = String(value) },
    label: (key, fields) => fields?.name ? key + ' ' + fields.name : fields?.host || key,
    text(n, value) { n.text = value }, visible(n, on) { n.hidden = !on },
    button(content, run, cls) {
      const n = element('button', cls, content)
      n.click = () => { if (n.attrs['aria-disabled'] !== 'true') run(false, n, 1) }
      return n
    },
    iconButton: (name, label, run) => context.button(name, run, 'icon'),
    appIcon() { const n = element('span', 'guest-icon'); n.update = item => { n.item = item }; return n },
    menuButton(app, entries, name = '') { const n = element('div', 'menu-at', name); n.entries = entries; return n },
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
  // Only an outstanding launch disables the buttons.
  strip.update(list, [editor], false)
  assert(!strip.hidden)
  assert(close.hidden)
  assert.equal(show.attrs['aria-disabled'], 'true')
  second.children[0].click()
  assert.equal(events.length, 2)
  strip.update([list[1]], [editor], true)
  assert.deepEqual(strip.children, [second])
})

test('all installed apps are tiles and a click opens one without a menu', () => {
  const { sheet, elements, events } = screenSheet()
  sheet.offer(installed(13))
  sheet.update({ kind:'on', windows:0, list:[] }, true)
  const tiles = elements['screen-tiles']
  assert.equal(tiles.children.length,13)
  tiles.children[11].click()
  assert.equal(JSON.stringify(events),JSON.stringify([{ type:'app',id:'org.app.A11' }]))
})

test('a new tab never takes the picture from the guest and closes without a new frame', () => {
  const { sheet, elements } = screenSheet()
  const state = { kind:'on', windows:2, list:[], holder:'Agent' }
  assert(!sheet.update(state,true))
  sheet.open()
  assert(sheet.update(state,false))
  assert(elements.input.focused)
  assert.equal(elements.strong, undefined)
  assert(sheet.update(state,true))
  sheet.dismiss()
  assert(!sheet.update(state,false))
})

test('the chip for a new tab has no close control when no window is open', () => {
  const events = []
  const strip = page().windowStrip(e => events.push(e))
  strip.update([{id:0,newTab:true,title:'New tab',focused:true}], [], true)
  assert.equal(strip.children[0].children[1].hidden,true)
  const plus = strip.children[0].children[0].children[1]
  assert.equal(plus.className, 'screen-plus')
  assert.equal(plus.hidden, false)
  strip.update([{id:1,app:'x',title:'Test',used:'Agent'}, {id:0,newTab:true,title:'New tab',focused:true}], [], true)
  assert.equal(strip.children[1].children[1].hidden,false)
  assert(strip.children[0].children[0].attrs['aria-label'].includes('ai.screen.used'))
  strip.children[1].children[1].click()
  assert.equal(events[0].id,0)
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
  first.children[0].children[1].click(false)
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

test('the first app wins over its address and arrows can choose that address instead', async () => {
  for (const globe of [true, false]) {
    const p = page(), events = []
    const search = async () => ({ apps: [editor.id], address:'https://example.com/', first:1 })
    const sheet = p.emptyScreen(e => events.push(e),false,search,()=>{})
    sheet.offer([{ ...editor, name:'example.com' }])
    sheet.update({kind:'on', windows:0, list:[]},true)
    const field = find(sheet.node,'screen-address').children[0]
    field.value = 'example.com'
    await field.oninput()
    const key = (key, repeat = false) => field.onkeydown({key,repeat,preventDefault(){},stopPropagation(){}})
    if (globe) key('ArrowUp')
    key('Enter', true)
    assert.equal(events.length,0)
    key('Enter')
    key('Enter')
    assert.equal(events.length,1)
    assert.equal(events[0].type,globe?'open':'app')
    sheet.update({kind:'on',windows:0,opening:true},false)
    sheet.update({kind:'on',windows:0,problem:'Retry',list:[]},false)
    assert.equal(field.value,'example.com')
    assert.equal(find(sheet.node,'screen-error').text,'Retry')
  }
})

test('the last search wins and enter waits for that search', async () => {
  const p=page(), events=[], calls=[]
  const sheet=p.emptyScreen(e=>events.push(e),false,()=>new Promise(resolve=>calls.push(resolve)),()=>{})
  sheet.offer([editor])
  sheet.update({kind:'on',windows:0,list:[]},true)
  const input=find(sheet.node,'screen-address').children[0]
  input.value='x'
  const first=input.oninput()
  input.value='xyz'
  const last=input.oninput()
  input.onkeydown({key:'Enter',preventDefault(){},stopPropagation(){}})
  calls[1]({apps:[],first:0})
  await last
  calls[0]({apps:[editor.id],first:0})
  await first
  assert.equal(events.length,0)
  assert.equal(find(sheet.node,'screen-error').text,'ai.screen.no_match')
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

test('steps stay between messages and folding never hides failures or refusals', () => {
  const chat = require('node:fs').readFileSync('assets/web/chat.js', 'utf8')
  const render = vm.runInNewContext(chat.slice(chat.indexOf('function transcriptRows('),chat.indexOf('function stepRun('))+'\ntranscriptRows')
  const steps = Array.from({length:9},(_,i)=>({type:'Step',index:i+4,state: i===1?'Failed':i===2?'Refused':'Done'}))
  const first = {type:'Agent',index:3}, last = {type:'Person',index:13}
  const entries = render([first,...steps,last],new Set())
  assert.equal(entries.length,3)
  assert.equal(entries[0],first)
  assert.equal(entries[2],last)
  assert.equal(entries[1].count,4)
  assert.equal(entries[1].steps.map(s=>s.index).join(','),'5,6,10,11,12')
  assert.equal(render(steps,new Set([4]))[0].steps.length,9)
  assert.equal(render(steps.slice(0,4),new Set())[0].count,0)
})

test('the chat divider protects the page and restores the saved width', () => {
  const side = require('node:fs').readFileSync('assets/web/sidebar.js', 'utf8')
  const fit = vm.runInNewContext(side.slice(side.indexOf('function chatWidth('),side.indexOf('function resize('))+'\nchatWidth')
  assert.equal(fit(640,1000,212,480),308)
  assert.equal(fit(640,1500,212,480),640)
  assert.equal(fit(200,1500,212,480),304)
  assert.equal(fit(999,1500,212,480),640)
})

test('another opening window leaves a chosen new tab and its draft visible', () => {
  const { sheet, elements } = screenSheet()
  const state = { kind: 'on', windows: 1, list: [editor] }
  sheet.update(state, true)
  sheet.open()
  assert(sheet.update(state, true))
  elements.input.value = 'draft'
  assert(sheet.update({ ...state, opening: true }, false))
  assert(!elements['screen-address'].hidden)
  assert.equal(elements.input.value, 'draft')
  assert(sheet.update({ ...state, windows: 2 }, true))
  assert.equal(elements.input.value, 'draft')
})

test('first screen use also counts a finished step between two page updates', () => {
  const started = load('ai', 'function screenStarted(', 'export function agents(', 'screenStarted', {})
  const head = { id: 'chat', loaded: true, count: 5, last: [{ index: 4, screen: true }] }
  const open = { id: head.id }
  assert(!started(open, head, []))
  assert(!started(null, head, []))
  assert(!started({ id: 'other', from: 1 }, head, []))
  const updated = { ...head, count: 6, last: [{ index: 5, screen: true }] }
  assert(started(open, updated, []))
  assert(started(open, head, updated.last))
})

test('duplicated browser tabs send screen events with distinct viewer ids', () => {
  let n = 0
  const sessionStorage = { getItem: () => 'original', setItem() {} }
  const tab = () => load('sidebar', 'const tabId =', 'let queue =', 'tabHeaders', {
    sessionStorage, crypto: { randomUUID: () => String(++n) },
  })
  const first = tab(), second = tab()
  const id = (headers, path) => headers(path)['X-Firecrab-Tab']
  assert.equal(id(first,'screen'),id(first,'screen?vm=1'))
  assert.notEqual(id(first,'screen'),id(second,'screen'))
  assert.equal(id(first,'terminal'),id(second,'terminal'))
})

test('a fast successful launch can skip the intermediate loading frame', async () => {
  const p = page()
  const sheet = p.emptyScreen(() => {}, false, async () => ({ apps: [], address: 'https://example.com/', first: 0 }), () => {})
  const state = { kind:'on', windows:1, list:[editor], launch:0 }
  sheet.update(state, true)
  sheet.open()
  sheet.update(state, true)
  const input = find(sheet.node, 'screen-address').children[0]
  input.value = 'example.com'
  await input.oninput()
  input.onkeydown({ key:'Enter', preventDefault(){}, stopPropagation(){} })
  assert(sheet.busy())
  sheet.update({ ...state, launch:1, windows:2 }, true)
  assert(!sheet.busy())
})

test('retrying an address ignores the previous failure on the same frame', async () => {
  const p = page()
  const state = { kind:'on', windows:1, list:[editor], launch:1, problem:'Try again' }
  const sheet = p.emptyScreen(() => {}, false, async () => ({ apps: [], address: 'https://example.com/', first: 0 }), () => sheet.update(state, false))
  sheet.update(state, true)
  sheet.open()
  const input = find(sheet.node, 'screen-address').children[0]
  input.value = 'example.com'
  await input.oninput()
  input.onkeydown({ key:'Enter', preventDefault(){} })
  assert(sheet.busy())
  sheet.update({ ...state, launch:2, problem:null }, true)
  assert(!sheet.busy() && !sheet.added())
})

test('returning during a search reruns it without replaying an old submission', async () => {
  const p = page(), queries = [], events = []
  const findApp = value => new Promise(resolve => queries.push(resolve))
  const sheet = p.emptyScreen(e => events.push(e), false, findApp, () => {})
  sheet.offer([editor])
  const state = { kind:'on', windows:0, list:[] }
  sheet.update(state, true)
  const field = find(sheet.node,'screen-address').children[0]
  field.value = 'edit'
  const first = field.oninput()
  field.onkeydown({ key:'Enter', preventDefault(){} })
  sheet.blur()
  sheet.update(state, true)
  assert.equal(queries.length,2)
  for (const respond of queries) respond({ apps:[editor.id], first:0 })
  await first
  assert(!events.length)
  field.onkeydown({ key:'Enter', preventDefault(){} })
  assert.equal(events[0].id, editor.id)
})

test('opening running output follows its end until the reader scrolls away', async () => {
  const content = { scrollTop:0, scrollHeight:900, clientHeight:160, replaceChildren(){}, append(){}, isConnected:true }
  const detail = load('work', 'export function stepDetail(', 'export function workPage(', 'stepDetail', {
    element(tag, cls) { return cls === 'work-content' ? content : { replaceChildren(){}, append(){} } },
    attr(){}, text(){}, iconButton(){}, words:{}, terminal(){}, queueMicrotask,
  })
  const step = { active:true, state:'Running', output:'first' }
  const node = detail({}, step)
  await Promise.resolve()
  assert.equal(content.scrollTop,900)
  content.scrollTop = 30
  node.update({ ...step, output:'more' })
  assert.equal(content.scrollTop,30)
})

test('the chat reads a container only in the sandbox that shows it', async () => {
  const visits = []
  let cancelled = 0
  const { look, chatContainer, done } = load('sidebar','let queue =','document.addEventListener','({ look, chatContainer, done:looked })', {
    cancelCheck() { cancelled++ }, document: {hidden:false}, request: async (_, fields) => visits.push(fields),
  })
  look({page:'sandbox',vm:'dev',tab:'apps'})
  chatContainer('dev')
  look({page:'sandbox',vm:'other',tab:'apps'})
  chatContainer(null)
  await done()
  assert.equal(cancelled, 2)
  assert.deepEqual(visits.map(v => Boolean(v.chatContainer)).slice(0,3),[false,true,false])
})

test('a failed input before a queued launch restores the field', async () => {
  let attempts = 0, failed = 0
  const context = { performance, label:x => x, failure(){}, request: async () => {
    if (!attempts++) throw Error()
  }}
  const send = vm.runInNewContext(code + '\nsender', context)('1', () => failed++)
  send({ type:'key', key:65, down:true })
  send({ type:'app', id:'editor' })
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(failed,1)
})

test('a screen step selects only its own window and never guesses between identical titles', () => {
  const reveal = load('screen', 'function revealWindow(', 'function owner(', 'revealWindow', {})
  const list = [{ id: 4, title: 'Notes' }, { id: 5, title: 'Firefox', focused: true }]
  assert.equal(reveal({ id:4 }, list), 4)
  assert.equal(reveal({ title:'Notes' }, list), 4)
  assert.equal(reveal({ title:'Firefox' }, list), undefined)
  assert.equal(reveal({ id:17, title:'Notes' }, list), undefined)
  assert.equal(reveal({ title:'Notes' }, [...list, { id:7, title:'Notes' }]), undefined)
})

function modelPicker(agents, draft = { text: 'unsent text' }) {
  const drafts = new Map(), saved = new Map(), document = {}
  const calls = []
  function element(tag, className, ...children) {
    return {
      tag, className, children, value: '', style: {}, scrollTop: 0, clientHeight: 340,
      focus() { document.activeElement = this },
      contains(node) { return node === this || this.children.some(c => c?.contains?.(node)) },
      closest() { return null },
      matches() { return false }, showPopover() {}, hidePopover() { this.closed = true },
      querySelectorAll() { return this.children.flatMap(c => c?.tag === 'button' ? [c] : c?.querySelectorAll?.() ?? []) },
      querySelector() { return this.querySelectorAll().find(el => el['aria-pressed']) },
      getBoundingClientRect() { return { top: 600, left: 40, bottom: 620 } },
      prepend(item) { this.children.unshift(item) },
      append(...values) { this.children.push(...values) },
      replaceChildren(...values) { this.children = values },
      addEventListener(type, fn) { this[type] = fn },
    }
  }
  const globals = {
    getComputedStyle: () => ({ getPropertyValue: name => name === '--row-height' ? '44px' : '' }),
    element, drafts, document, innerWidth: 900, innerHeight: 800, state: { ai: { vms: { dev: { agents } } } },
    attr(node, key, value) { node[key] = value },
    button(name, click, css) { return Object.assign(element('button', css, name), { click }) },
    action(task) { calls.push(task) }, saveDraft(k, v) { saved.set(k, v) }, draftText: k => saved.get(k) ?? '',
    providerMark: () => 'mark', icon: () => '', label: key => key,
  }
  globals.move = load('app', 'function move(', 'function positionMenu(', 'move', globals)
  const show = load('chat', 'export function showPicker(', 'function models(', 'showPicker', globals)
  const build = load('chat', 'function models(', 'export function composer(', 'models', globals)
  const context = {
    selectProvider(provider) { calls.push({ provider }) },
    newChat(vm) { calls.push({ newChat: vm }) },
  }
  const menu = build(context, { id: 'dev' }, draft, () => {})
  const [search, , list] = menu.children
  const anchor = element('button')
  const key = key => menu.keydown({ key, target: document.activeElement, preventDefault() {}, stopPropagation() {} })
  return { menu, search, list, content: list.children[0], drafts, saved, calls, key, document, anchor, open: () => show(anchor, menu) }
}

test('the effort selector follows only the chosen model and moves with the choice', () => {
  const models = ['small', 'large'].map(id => ({ id, name: id, efforts: ['low', 'high'] }))
  const { menu, content, calls, open, key, document } = modelPicker([{ provider: 'Codex', name: 'Codex', models }])
  const current = { id: 'old', provider: 'Codex', model: 'small' }
  menu.refresh(current)
  open()
  assert.equal(content.children[2].className, 'model-levels')
  key('ArrowDown')
  assert.equal(document.activeElement, content.children[3])
  menu.refresh({ ...current, model: 'large' })
  assert.equal(content.children[3].className, 'model-levels')
  content.children[3].children[0].children[1].click()
  assert.deepEqual({ ...calls.at(-1) }, { op: 'selectModel', chat: 'old', model: 'large', effort: 'high' })
})

test('a list of 300 models keeps the current model, filters the whole group and draws only visible rows', () => {
  const models = Array.from({ length: 300 }, (_, i) => ({ id: 'm' + i, name: 'Model ' + i }))
  const { menu, search, list, content } = modelPicker([{ provider: 'OpenRouter', name: 'OpenRouter', models }])
  menu.refresh({ id: 'old', model: 'm299', provider: 'OpenRouter' })
  assert.equal(search.hidden, false)
  assert.equal(content.children.length, 10)
  assert.equal(content.children[0].children[0], "mark")
  assert.equal(content.children[1].children[0].tag, "span")
  assert.equal(content.children[8]['aria-pressed'], true)
  content.children[9].click()
  assert.ok(content.children.length < 20)
  list.scrollTop = 44 * 293
  list.scroll()
  assert.equal(content.children.at(-1)['aria-pressed'], true)
  search.value = 'm276'
  search.input()
  assert.equal(list.scrollTop, 0)
  assert.equal(content.children.length, 2)
})

test('a model from a second account takes the draft to a new chat and leaves the old chat untouched', async () => {
  const agents = ['Codex', 'Codex-2'].map((provider, i) => ({
    provider, id: 'Codex', name: 'Codex', number: i + 1,
    models: [{ id: 'chosen', name: 'Choice', efforts: [] }],
  }))
  const { menu, search, content, drafts, calls } = modelPicker(agents)
  const current = { id: 'old', provider: 'Codex', model: 'chosen' }
  menu.refresh(current)
  assert.equal(search.hidden, true)
  assert.equal(content.children[3].title, 'ai.opens_new')
  await content.children[3].click()
  const next = drafts.get(JSON.stringify(['dev', null]))
  assert.equal(next.text, 'unsent text')
  assert.equal(next.provider, 'Codex-2')
  assert.equal(next.model, 'chosen')
  assert.equal(calls.at(-1).newChat, 'dev')
  assert.equal(current.provider, 'Codex')
  await content.children[1].click()
  assert.equal(calls.at(-1).op, 'selectModel')
  assert.equal(calls.at(-1).chat, 'old')
})

test('a failed model group stays in the picker with a retry for that account', () => {
  const { menu, content, calls } = modelPicker([{provider:'Grok', name:'Grok', models:[], modelsFailed:'Models could not be read'}])
  menu.refresh({ id:'old', provider:'Grok' })
  assert.equal(content.children.length,2)
  content.children[1].click()
  assert.equal(calls[0].op,'refreshModels')
  assert.equal(calls[0].provider,'Grok')
})

test('changing accounts joins both drafts with a blank line and clears the original in storage', async () => {
  const agents = [{ provider: 'Codex', name: 'Codex', models: [{ id: 'chosen', name: 'Choice' }] }]
  const oldKey = JSON.stringify(['dev', 'old']), newKey = JSON.stringify(['dev', null])
  for (const [before, expected] of [['', 'old'], ['first', 'first\n\nold']]) {
    const draft = { text: 'old' }
    const { menu, content, drafts, saved } = modelPicker(agents, draft)
    drafts.set(newKey, { text: before, folder: '/kept', provider: 'Grok', effort: 'low' })
    saved.set(oldKey, draft.text)
    menu.refresh({ id: 'old', provider: 'Claude' })
    await content.children[1].click()
    assert.equal(drafts.get(newKey).text, expected)
    assert.equal(drafts.get(newKey).folder, '/kept')
    assert.equal(drafts.get(newKey).effort, null)
    assert.equal(draft.text, '')
    assert.equal(saved.get(oldKey), '')
    assert.equal(saved.get(newKey), expected)
  }
})

function accountPage(account, reply) {
  const document = {}
  const calls = []
  const agents = [account]
  function element(tag, css, ...children) {
    const el = {
      tag, css, children, style: {}, value: '',
      append(...nodes) { children.push(...nodes) },
      contains(node) { return node === this || children.some(c => c?.contains?.(node)) },
      focus() { document.activeElement = this },
      setSelectionRange(start, end, direction) {
        Object.assign(this, { selectionStart: start, selectionEnd: end, selectionDirection: direction })
      },
      replaceChildren(...nodes) {
        if (this.contains(document.activeElement)) document.activeElement = null
        children.splice(0, children.length, ...nodes)
      },
    }
    return el
  }
  const globals = {
    element, document, state: { vms: [{ id: '1', name: 'test', on: true }], ai: { vms: { 1: { agents } } } },
    attr(el, name, value) { el[name] = value }, icon: () => element('i'), providerMark: () => '',
    mark() {}, offGroup: () => ({ update() {} }), menuButton: () => ({ classList: { add() {} } }),
    iconButton: (_, title, run) => ({ title, click: run, classList: { add() {} } }),
    label: key => key, action: async task => { calls.push(task); return reply?.(task) ?? {} }, Option: function () {},
    openTerminal: target => calls.push({ opened: target.vm }),
    button(label, run, css) {
      const el = element('button', css, label)
      el.click = () => run({}, el)
      return el
    },
  }
  const source = require('node:fs').readFileSync('assets/web/ai-accounts.js', 'utf8')
  const page = vm.runInNewContext(source.slice(source.indexOf('function arrow(')).replaceAll('export ', '') + '\naccounts', globals)({})
  const draw = () => page.update()
  const find = (check, el = page.node) => check(el) ? el : el?.children?.map(c => c && find(check, c)).find(Boolean)
  const click = text => find(el => el?.tag === 'button' && el.children[0] === text).click()
  draw()
  find(el => el?.css === 'provider-line').click()
  return { draw, click, find, agents, calls, document, page, state: globals.state }
}

test('an account keeps the same focused key field across live updates and region and plan changes', () => {
  const account = { provider: 'MiniMax', name: 'MiniMax', state: 'NoLogin', method: 'Key',
    region: true, plan: true, keys: [], gauges: [{ reset: 'later' }], progress: [{ state: 'Done', took: 3 }] }
  const { draw, find, click, document, calls } = accountPage(account)
  const input = () => find(el => el?.type === 'password')
  const original = input()
  original.value = 'example'
  original.focus()
  original.setSelectionRange(1, 3, 'backward')
  const row = find(el => el?.css === 'provider-entry')
  account.gauges[0].reset = 'soon'
  account.progress[0].took = 4
  draw()
  assert.equal(find(el => el?.css === 'provider-entry'), row)
  account.name = 'MiniMax 2'
  draw()
  assert.equal(input(), original)
  assert.equal(document.activeElement, original)
  assert.equal(original.selectionStart, 1)
  assert.equal(original.selectionEnd, 3)
  assert.equal(original.selectionDirection, 'backward')
  click('ai.china')
  click('API')
  assert.equal(input(), original)
  assert.equal(input().value, 'example')
  click('ai.add')
  assert.equal(original.value, '')
  assert.equal(calls.at(-1).value, 'example')
  assert.equal(calls.at(-1).china && calls.at(-1).api, true)
})

test('an account closes and erases its unsent value and a busy row has no Add action', () => {
  const account = { provider: 'MiniMax', name: 'MiniMax', state: 'NoLogin', method: 'Key', keys: [], gauges: [] }
  const { draw, find } = accountPage(account)
  const input = find(el => el?.type === 'password')
  input.value = 'example'
  find(el => el?.css === 'provider-line').click()
  assert.equal(input.value, '')
  account.waiting = true
  draw()
  assert.equal(find(el => el?.title === 'ai.add').disabled, true)
})

test('unchecked accounts can sign in or retry and a pending check keeps the row busy', () => {
  for (const provider of ['Codex', 'Claude']) {
    const agent = { provider, name: provider, state: 'Loading', gauges: [] }
    const { click, calls, find, draw } = accountPage(agent)
    assert.equal(find(el => el?.title === 'ai.add').disabled, true)
    agent.state = 'Unchecked'
    draw()
    assert.equal(calls.some(c => c.op === 'login'), false)
    click('word.try_again')
    assert.equal(calls.at(-1).op, 'refresh')
    assert.equal(calls.at(-1).provider, provider)
    click('ai.login')
    assert.equal(calls.at(-1).op, 'login')
    assert.equal(calls.at(-1).provider, provider)
  }
})

test('updating an old program from the page never asks to sign in', () => {
  const { click, calls } = accountPage({ provider: 'Grok', name: 'Grok', state: 'Old', gauges: [] })
  click('ai.update')
  assert.equal(calls.at(-1).op, 'update')
})

test('arrow keys reach all 300 models and restore the opener after a search', () => {
  const models = Array.from({ length: 300 }, (_, i) => ({ id: 'm' + i, name: 'Model ' + i }))
  const { menu, content, search, list, document, open, anchor, key } = modelPicker([{ provider: 'Grok', name: 'Grok', models }])
  const focused = () => document.activeElement.children[0].children[0]
  menu.refresh({ id: 'old', provider: 'Grok', model: 'm299' })
  open()
  assert.equal(focused(), 'Model 299')
  content.children.at(-1).click()
  key('Home')
  assert.equal(focused(), 'Model 0')
  for (let i = 1; i < 300; i++) {
    key('ArrowDown')
    list.scroll()
    assert.equal(focused(), 'Model ' + i)
  }
  assert.ok(list.scrollTop > 0 && content.children.length < 20)
  for (let i = 298; i >= 0; i--) {
    key('ArrowUp')
    assert.equal(focused(), 'Model ' + i)
  }
  key('End')
  assert.equal(focused(), 'Model 299')
  search.focus()
  search.value = 'm276'
  search.input()
  key('Home')
  assert.equal(document.activeElement, search)
  key('ArrowDown')
  assert.equal(focused(), 'Model 276')
  key('Escape')
  assert.ok(menu.closed)
  assert.equal(document.activeElement, anchor)
})

test('the code entry has its own confirmation and the detail indent follows the language', () => {
  const css = require('node:fs').readFileSync('assets/web/ai-accounts.css', 'utf8')
  assert.match(css, /\.provider-detail\s*\{[^}]*padding-inline:/)
  const account = { provider: 'Antigravity', name: 'Antigravity', state: 'NoLogin', method: 'Paste',
    gauges: [], login: { url: 'https://example.invalid/' }, badCode: 'Try another code' }
  const { find, click, calls } = accountPage(account)
  assert.ok(find(el => el === 'Try another code'))
  const input = find(el => el?.type === 'password')
  input.value = 'first'
  click('ai.confirm_code')
  assert.equal(input.value, '')
  assert.equal(calls.at(-1).op, 'credentials')
})

function terminals() {
  const dom = page()
  const calls = [], frames = [], failures = []
  const src = require('node:fs').readFileSync('assets/web/terminal.js', 'utf8')
  const code = src.slice(src.indexOf('const LINE'), src.indexOf('// ----- Lines')) + src.slice(src.indexOf('// ----- The page'))
  Object.assign(dom.document, { hidden: true, addEventListener() {} })
  const create = vm.runInNewContext(code.replaceAll('export ', '') + '\nterminalPage', {
    ...dom, AbortController, TextEncoder, performance, navigator: {}, window: { addEventListener() {} },
    state: { terminalsHere: true }, words: { text: new Proxy({}, { get: (_, key) => key }) },
    enabled(node, on) { node.disabled = !on },
    ResizeObserver: class { observe() {} disconnect() {} },
    requestAnimationFrame(fn) { frames.push(fn) },
    screenOf(input) {
      input.addEventListener = (type, fn) => { if (type === 'input') input.input = fn }
      return { node: dom.element('div', 'screen', input), reset() {}, waiting(value) { this.node.text = value } }
    },
    failure(message) { failures.push(message) },
    request(path, body) {
      assert.equal(path, 'terminal')
      return new Promise((resolve, reject) => calls.push({ body, resolve, reject }))
    },
  })
  let shown
  const term = create({ render: () => term.show(shown) })
  const get = cls => find(term.node, cls)
  const chips = () => get('term-chips').children
  return {
    calls, failures, get, chips, frame: () => frames.shift()(), plus: () => get('add-tab').click(),
    selected: () => chips().find(row => row.firstChild.attrs['aria-current'] === 'true')?.key,
    show(id, ...ids) {
      const rows = ids.map(id => ({ id, name: 'shell-' + id, state: id === 0 ? 'ended' : 'running' }))
      shown = { id, running: true, can: { terminal: true }, terminals: { rows } }
      term.show(shown)
    },
  }
}

test('opening the first shell keeps the sign-in controls hidden', () => {
  const page = terminals()
  page.show('a')
  assert.equal(page.get('term-sign').hidden, true)
})

test('a new terminal belongs to the sandbox that requested the frame', () => {
  const page = terminals()
  page.show('a', 7)
  page.plus()
  page.show('b', 8)
  page.frame()
  assert.equal(page.calls[0].body.vm, 'a')
  assert.equal(page.calls[0].body.events[0].type, 'open')
  assert.equal(page.selected(), 8)
})

test('a late open selects its terminal only when its own sandbox is shown', async () => {
  const page = terminals()
  page.show('a', 7)
  page.plus()
  page.frame()
  page.show('b', 8)
  const input = page.get('term-input')
  input.focused = false
  page.calls[0].resolve({ id: 9 })
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(page.selected(), 8)
  assert.notEqual(page.get('screen').text, 'term.starting')
  assert.equal(input.focused, false)
  page.show('a', 7, 9)
  assert.equal(page.selected(), 9)
})

test('each sandbox can open a terminal while the other one waits', async () => {
  const page = terminals()
  page.show('a')
  page.show('b')
  assert.equal(page.get('term-empty').hidden, false)
  page.plus()
  page.plus()
  page.frame()
  page.frame()
  assert.deepEqual(page.calls.map(c => c.body.vm), ['a', 'b'])
  page.calls[1].resolve({ id: 8 })
  page.calls[0].resolve({ id: 7 })
  await new Promise(resolve => setImmediate(resolve))
  page.show('b', 8)
  assert.equal(page.selected(), 8)
  page.show('a', 7)
  assert.equal(page.selected(), 7)
})

test('a reopened terminal also leaves the other sandbox selected', async () => {
  const page = terminals()
  page.show('a', 0)
  page.get('term-end').children[1].click()
  page.show('b', 8)
  page.calls[0].resolve({ id: 9 })
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(page.selected(), 8)
  page.show('a', 9, 7)
  assert.equal(page.selected(), 9)
})

for (const queued of [false, true]) {
  test('a ' + (queued ? 'discarded' : 'failed') + ' close restores a running terminal on the next update', async () => {
    const page = terminals()
    page.show('a', 7)
    if (queued) page.get('term-input').input({ data: 'a' })
    page.chips()[0].children[1].click()
    assert.equal(page.calls[0].body.events[0].type, queued ? 'text' : 'close')
    page.calls[0].reject(new Error('offline'))
    await new Promise(resolve => setImmediate(resolve))
    assert.equal(page.calls.length, 1)
    assert.equal(page.failures.length, 1)
    page.show('a', 7)
    assert.equal(page.selected(), 7)
    assert.equal(page.get('term-empty').hidden, true)
    page.show('a', 7, 8)
    page.chips()[1].firstChild.click()
    page.chips()[0].firstChild.click()
    assert.equal(page.selected(), 7)
  })
}

test('only a snapshot of the same sandbox can confirm a closed terminal is gone', async () => {
  for (const conflict of [false, true]) {
    const page = terminals()
    page.show('a', 7)
    page.chips()[0].children[1].click()
    if (conflict) page.calls[0].reject({ status: 409 })
    else page.calls[0].resolve({})
    await new Promise(resolve => setImmediate(resolve))
    page.show('b', 8)
    assert.equal(page.selected(), 8)
    page.show('a', 7)
    assert.equal(page.chips().length, 0)
    page.show('a')
    assert.equal(page.chips().length, 0)
    assert.equal(page.get('term-empty').hidden, false)
    assert.equal(page.failures.length, 0)
  }
})

test('a late sign-in does not open a terminal over another sandbox or a closed account page', async () => {
  for (const move of ['switch', 'close', 'stay']) {
    const account = { provider: 'dev', name: 'Dev', state: 'Unchecked' }
    const { click, calls, page, state } = accountPage(account, task =>
      task.op === 'login' ? { terminal: { vm: task.vm, id: 7 } } : {})
    const answer = click('ai.login')
    if (move === 'switch') {
      state.vms.push({ id: '2', on: true })
      page.update('2')
    }
    if (move === 'close') page.dispose()
    await answer
    assert.equal(calls.some(c => c.opened), move === 'stay')
  }
})

test('another account is offered only on the sandbox that requested it', async () => {
  const account = { provider: 'dev', name: 'Dev', state: 'Ready', gauges: [], models: [] }
  const { find, state, page } = accountPage(account, task => task.op === 'another' ? { provider: 'extra' } : {})
  const answer = find(el => el?.title === 'ai.another').click()
  state.vms.push({ id: '2', on: true })
  state.ai.vms['2'] = { agents: [{ provider: 'extra', name: 'Extra', state: 'Unchecked' }] }
  page.update('2')
  await answer
  assert.equal(find(el => el?.css === 'provider-line')['aria-expanded'], false)
})
