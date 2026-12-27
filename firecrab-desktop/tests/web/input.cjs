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
    document: { activeElement: size }, button() {}, attr() {}, label: s => s,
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

test('the composer uses the default when a model or its effort disappears', () => {
  const chat = require('node:fs').readFileSync('assets/web/chat.js', 'utf8')
  const code = chat.slice(chat.indexOf('  function refresh()'), chat.indexOf('    text(preset,'))
  const draft = {provider:'Claude', model:'old', effort:'high'}
  const data = {modelsReady:true, models:[{id:'old',name:'Old',efforts:['low']}]}
  const agent = {replaceChildren() {}}
  const refresh = vm.runInNewContext(code + '}\nrefresh', {
    draft, agent, head:null, vm:{id:'1'}, state:{ai:{vms:{}}},
    context:{agent:()=>data}, provider:()=>draft.provider,
    attr(){}, element(){}, providerMark(){}, label:()=> 'Default',
  })
  refresh()
  assert.equal(draft.effort, null)
  assert.equal(agent.title, 'Claude · Old')
  data.models=[]
  refresh()
  assert.equal(draft.model, null)
  assert.equal(agent.title, 'Claude · Default')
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
    const [field, open] = empty ? sheet.node.children[2].children : menu.children.slice(1)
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
  const [, field, open, status] = menu.children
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
