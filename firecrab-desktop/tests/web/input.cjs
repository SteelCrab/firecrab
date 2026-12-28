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
  assert(elements.strong.hidden)
  assert(sheet.update(state,true))
  sheet.dismiss()
  assert(!sheet.update(state,false))
})

test('the chip for a new tab has no close control when no window is open', () => {
  const events = []
  const strip = page().windowStrip(e => events.push(e))
  strip.update([{id:0,newTab:true,title:'New tab',focused:true}], [], true)
  assert.equal(strip.children[0].children[1].hidden,true)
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
  const { look, chatContainer, done } = load('sidebar','let queue =','document.addEventListener','({ look, chatContainer, done:looked })', {
    document: {hidden:false}, request: async (_, fields) => visits.push(fields),
  })
  look({page:'sandbox',vm:'dev',tab:'apps'})
  chatContainer('dev')
  look({page:'sandbox',vm:'other',tab:'apps'})
  chatContainer(null)
  await done()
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
