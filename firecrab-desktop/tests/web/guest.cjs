const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const fs = require('node:fs')

function element(tag, style, ...children) {
  return { tag, style, children: children.flat(), append(...nodes) { this.children.push(...nodes) } }
}

function issue() {
  const src = fs.readFileSync('assets/web/guest-actions.js', 'utf8')
  const code = src.slice(src.indexOf('function details('), src.indexOf('export function events(')).replace(/export /g, '')
  const context = {
    element, attr() {}, task() {}, words: { CLOSE: 'Close' },
    t: key => ({ 'word.details': 'Details' })[key],
    iconButton: (name, label) => element('button', name, label),
  }
  return vm.runInNewContext(code + '\nissue', context)
}

test('a failure shows one sentence and folds the program lines under Details', () => {
  const lines = Array.from({ length: 20 }, (_, n) => 'Gtk-WARNING ' + (n + 1))
  const node = issue()('1', { id: 7, text: 'The task did not finish.', details: lines })
  const [sentence, details, close] = node.children
  assert.deepEqual(sentence.children, ['The task did not finish.'])
  assert.equal(details.tag, 'details')
  assert.deepEqual(details.children[0].children, ['Details'])
  assert.equal(details.children[1].tag, 'pre')
  assert.equal(details.children[1].children[0], lines.join('\n'))
  assert.equal(close, node.children.at(-1))
  assert.equal(close.tag, 'button')
})

test('a short failure has no Details', () => {
  const node = issue()('1', { id: 8, text: 'cannot open display' })
  assert.deepEqual(node.children.map(child => child.tag), ['p', 'button'])
})

test('copy notices name the address and keep other values private', async () => {
  const src = fs.readFileSync('assets/web/app.js', 'utf8')
  const code = src.slice(src.indexOf('export async function copy('), src.indexOf('function copyButton(')).replace('export ', '')
  const notes = []
  const copy = vm.runInNewContext(code + '\ncopy', {
    navigator: { clipboard: { writeText: async () => {} } },
    words: { text: { 'copy.done': 'Copied' } }, announce: line => notes.push(line), failure: assert.fail,
  })
  await copy('127.0.0.1:8000', null, true)
  assert.equal(await copy('private sample'), true)
  assert.deepEqual(notes, ['Copied · 127.0.0.1:8000', 'Copied'])
})

test('a failed clipboard write never announces success or reveals the value', async () => {
  const src = fs.readFileSync('assets/web/app.js', 'utf8')
  const code = src.slice(src.indexOf('export async function copy('), src.indexOf('function copyButton(')).replace('export ', '')
  for (const clipboard of [undefined, { writeText: async () => { throw new Error('denied') } }]) {
    const notes = []
    const copy = vm.runInNewContext(code + '\ncopy', {
      navigator: { clipboard },
      words: { copyError: 'Copy failed' }, announce: assert.fail, failure: line => notes.push(line),
    })
    assert.equal(await copy('private sample'), false)
    assert.deepEqual(notes, ['Copy failed'])
  }
})

test('the sandbox restores the chosen container, detail tab and scroll position', () => {
  const src = fs.readFileSync('assets/web/inside.js', 'utf8')
  const vms = [{ id: 'a' }, { id: 'b' }]
  const items = ['web', 'db'].map(name => ({ id: name, name, state: 'running' }))
  let context, scroll, frame
  const area = { scrollY: 0, scrollTo(x, y) { this.scrollY = y }, addEventListener(key, fn) { scroll = fn } }
  const inside = vm.runInNewContext(src.slice(src.indexOf('export function inside(')).replace('export ', '') + '\ninside', {
    controlWidth: () => '72px',
    element: () => ({ style: { setProperty() {} }, replaceChildren() {}, querySelectorAll: () => [], classList: { toggle() {} } }),
    events: () => [], noticesFor() {},
    offGroup: () => ({update() {}}), clearPasswords() {}, hear() {}, visible() {}, attr() {},
    state: { vms, inside: { vms: { a: {containers: {state:'known', rows: items}}, b: { containers: {state:'known', rows: items}} } } },
    rows: (node, vms, key, row) => vms.forEach(vm => row(key(vm))), sandboxGroup: (id, ctx) => { context = ctx },
    window: area, requestAnimationFrame: fn => { frame = fn },
  })({ look() {} })
  inside.show('sandbox', 'a', 'containers')
  frame()
  context.select('a', items[1], 'info')
  area.scrollY = 160
  scroll?.()
  const previous = vms.shift()
  inside.show('sandbox', 'b', 'containers')
  vms.unshift(previous)
  area.scrollY = 0
  inside.show('sandbox', 'a', 'containers')
  scroll()
  frame()
  assert.ok(context.chosen('a', items[1]))
  assert.equal(context.detail(), 'info')
  assert.equal(area.scrollY, 160)
})

test('a container keeps state, health, uptime and address in its accessible name', () => {
  const src = fs.readFileSync('assets/web/guest-containers.js', 'utf8')
  const code = src.slice(src.indexOf('function port('), src.indexOf('function containerRow('))
  const details = vm.runInNewContext(code + '\ncontainerDetails', {
    words: {lang:'en'}, t: key => ({'containers.on':'On','containers.healthy':'Healthy','containers.unhealthy':'Unhealthy','scene.service.off':'Off'})[key],
  })
  const item = {name:'db',image:'postgres:17.7',state:'running',since:'3 hours',health:'healthy',ports:[{protocol:'tcp',outside:5432}]}
  const status = details(item)
  for (const part of ['db','postgres:17.7','On','Healthy','3 hours','127.0.0.1:5432']) assert.ok(status.title.includes(part))
  assert.equal(status.port, '5432')
  assert.equal(details({...item,health:'unhealthy'}).problem,'Unhealthy')
  assert.equal(details({...item,state:'stopped'}).port,'')
})

test('the engine panel offers one action only when it needs attention', () => {
  const src = fs.readFileSync('assets/web/guest-containers.js', 'utf8')
  const code = src.slice(src.indexOf('function engineAction('), src.indexOf('export function aboutPodbag('))
  const action = vm.runInNewContext(code + '\nengineAction')
  assert.equal(action({state:'known', rows:{version:'0.6.1'}}), null)
  assert.equal(action({state:'lack',action:'prepare',version:null}), 'containers.install')
  assert.equal(action({state:'lack',action:'prepare',version:'0.6.0'}), 'ai.update')
})

test('a container being made uses the same six columns until its real row arrives', () => {
  const src = fs.readFileSync('assets/web/guest-containers.js', 'utf8')
  const code = src.slice(src.indexOf('function pendingRow('), src.indexOf('function engineAction(')) +
    src.slice(src.indexOf('function containers('), src.indexOf('function usedBy('))
  const dom = (tag, cls, ...children) => ({
    ...element(tag, cls, ...children), classList: { toggle() {} }, replaceChildren() {},
  })
  const containers = vm.runInNewContext(code + '\ncontainers', {
    element: dom, icon() {}, button: () => dom('button'), attr() {}, visible() {}, passwords() {},
    enginePanel: () => ({ update() {} }), t: key => key === 'cell.failed' ? 'Failed' : key,
    text(node, value) { node.text = value },
    showMeter(node, value, line) { node.text = value; node.line = line },
    personal(node, key, original, size, on) { node.children.unshift({ key, original, size, on }) },
    containerRow: () => ({ update(item) { this.name = item.name } }),
    rows(node, items, identify, make) {
      node.children = items.map(item => {
        const row = make(identify(item))
        row.update(item)
        return row
      })
    },
  })
  const page = containers('1', { chosen: () => false })
  const list = page.children.find(node => node.style === 'container-list')
  const item = { name: 'api', image: 'nginx:1', defaultIcon: 'logo:nginx', text: 'Creating', id: 7 }
  const data = { pending: [item], containers: { rows: [{ name: 'db', id: 'a' }] } }
  page.update({}, data)
  assert.equal(list.children.length, 2)
  const pending = list.children[0]
  assert.match(pending.style, /\bguest-container\b/)
  assert.equal(pending.children.length, 6)
  assert.deepEqual(pending.children[0], { key: 'container:1/api', original: 'logo:nginx', size: 28, on: false })
  assert.deepEqual(pending.children.slice(1).map(n => n.text), ['api', 'nginx:1', 'Creating', undefined, undefined])
  assert.match(pending.children[3].style, /\bcontainer-status\b/)
  assert.deepEqual(pending.children.slice(4).map(n => n.style), ['guest-primary row-action', 'menu-at row-end'])
  item.install = { text: '2 / 6 layers', fraction: 2 / 6 }
  page.update({}, data)
  assert.equal(list.children[0].children[3].text, '2 / 6 layers')
  assert.equal(list.children[0].children[3].line.fraction, 2 / 6)
  item.error = 'Failed'
  page.update({}, data)
  assert.equal(list.children[0].children[3].text, 'Failed')
  data.containers.rows.unshift({ ...item, id: 'b' })
  page.update({}, data)
  assert.deepEqual(Array.from(list.children, row => row.name), ['api', 'db'])
})

test('a container in a chat uses the same icon key and running state as the container list', () => {
  const src = fs.readFileSync('assets/web/work.js', 'utf8')
  const code = src.slice(src.indexOf('function containerCard('), src.indexOf('export function stepDetail('))
  const badges = []
  const card = vm.runInNewContext(code + '\ncontainerCard', {
    stateText: () => '', element: (...args) => ({ ...element(...args), dataset: {} }),
    personal(node, ...args) { badges.push(args) },
  })
  for (const state of ['stopped', 'running']) {
    card({ id: '3' }, { container: { name: 'web' } }, { name: 'web', state, defaultIcon: 'line:box' }, false)
  }
  assert.deepEqual(badges, [
    ['container:3/web', 'line:box', 18, false],
    ['container:3/web', 'line:box', 18, true],
  ])
})

test('leaving or replacing a package check discards replies even before their request returns', async () => {
  const src = fs.readFileSync('assets/web/guest-actions.js', 'utf8')
  const code = src.slice(src.indexOf('const waiting ='), src.indexOf("document.addEventListener('close'")).replace(/export /g, '')
  const state = { vms: [{ id: 'a' }], inside: { events: [], serial: 0 } }
  const shown = [], cancelled = []
  const listeners = {}
  const document = { querySelector() {}, addEventListener(name, fn) { listeners[name] = fn } }
  let release, count = 0
  const request = async (_, { task }) => {
    if (task.kind === 'cancel') { cancelled.push(task.id); return }
    if (++count === 1) return new Promise(resolve => { release = () => resolve({ id: 1 }) })
    return { id: count }
  }
  const actions = vm.runInNewContext(code + '\n({ task, hear })', {
    state, document, request, confirm: entry => shown.push(entry.id), failure: assert.fail,
  })
  const first = actions.task('a', {kind: 'shelf', key: 'terminal'})
  const next = actions.task('a', {kind: 'install', name: 'draw'})
  release()
  await Promise.all([first, next])
  listeners.keydown?.({key:'Escape'})
  await actions.task('a', {kind: 'upgrade'})
  state.inside.events = [1, 2, 3].map(id => ({ vm:'a', id, ticket:id, type:'plan' }))
  actions.hear()
  assert.deepEqual(shown, [3])
  assert.deepEqual(cancelled.sort(), [1, 2])
})

test('package updates use the box for libraries and the installed icon for apps', () => {
  const src = fs.readFileSync('assets/web/guest-apps.js', 'utf8')
  const code = src.slice(src.indexOf('function upgrade('), src.indexOf('export function programs('))
  const app = { package: 'gimp', icon: '/icon/a' }
  let mark
  const upgrade = vm.runInNewContext(code + '\nupgrade', {
    state: { inside: { vms: { dev: { apps: { rows: [app] } } } } },
    program: () => ({
      node: { classList: { add() {} }, append() {} }, name: {},
      render: item => { mark = item },
    }),
    button: () => ({}), t() {}, text() {}, busy() {}, events: () => [], checkingPackages: () => false,
  })
  const row = upgrade('dev')
  row.update({ name: 'libc6' })
  assert.equal(mark.logo, 'box')
  row.update({ name: 'gimp' })
  assert.equal(mark.icon, app.icon)
})

test('the container form only converts decimal digits to ports and memory limits', () => {
  const src = fs.readFileSync('assets/web/guest-draft.js', 'utf8')
  const controls = {}
  const fields = vm.runInNewContext(src.slice(src.indexOf('function optional('), src.indexOf('let lastSandbox')) + '\nfields', {
    element, button() {}, input: value => ({ value }), t: key => key,
    named(key, field) { controls[key] = field },
  })
  const group = { replaceChildren() {}, append() {} }
  const read = fields(group, { name: 'web', ports: [{ inside: 80, outside: 8080 }] })
  const memory = controls['containers.memory']
  assert.equal(read().memory, null)
  for (const value of ['1e2', '+1', '0x10', '1.0', ' ']) {
    memory.value = controls['containers.outside'].value = value
    assert.ok(Number.isNaN(read().memory), value)
    assert.ok(Number.isNaN(read().ports[0].outside), value)
  }
  memory.value = '0256'
  assert.equal(read().memory, 256)
  controls['containers.data'].value = ' '
  assert.equal(read().dataAt, ' ')
})

function processPane() {
  const src = fs.readFileSync('assets/web/guest-containers.js', 'utf8')
  const actions = fs.readFileSync('assets/web/guest-actions.js', 'utf8')
  const code = actions.slice(actions.indexOf('export function panel('), actions.indexOf('export function info(')) +
    actions.slice(actions.indexOf('export function events('), actions.indexOf('export function busy(')) +
    src.slice(src.indexOf('function details('), src.indexOf('function pendingRow('))
  const state = { inside: { events: [] } }
  const calls = []
  const details = vm.runInNewContext(code.replaceAll('export ', '') + '\ndetails', {
    state, words: { LOADING: 'Loading', changed: 'Try again' }, t: key => key, attr() {},
    element: (...args) => ({
      ...element(...args), get firstChild() { return this.children[0] },
      replaceChildren(...nodes) { this.children = nodes },
    }),
    button: (label, click) => ({ label, click }),
    visible(node, on) { node.hidden = !on }, text(node, text) { node.text = text },
    task(vm, action) { return new Promise(resolve => calls.push({ vm, action, resolve })) },
  })
  let tab
  const item = { name: 'web', id: '1' }
  const node = details('a', item, { detail: () => tab, select(vm, item, name) { tab = name; node.update(item) } })
  const [tabs, pane] = node.children
  const output = () => pane.children[1].firstChild.text
  const show = (...entries) => {
    state.inside.events = entries.map(e => ({ vm: 'a', name: 'web', busyName: 'processes:web', ...e }))
    node.update(item)
    return output()
  }
  return { calls, show, output, read: () => tabs.children[2].click(), retry: () => tabs.children.find(b => b.label === 'word.try_again') }
}

test('only the newest process request for this sandbox and container supplies the list', () => {
  const page = processPane()
  page.read()
  const first = { type: 'processes', id: 1, lines: ['PID 123'] }
  assert.equal(page.show(first), 'PID 123')
  page.read()
  assert.equal(page.output(), 'Loading')
  assert.equal(page.show(first, { type: 'busy', id: 2 }), 'Loading')
  const failed = { type: 'failed', id: 2, text: 'Stopped' }
  assert.equal(page.show(first, failed, { ...first, id: 3, vm: 'b' }, { ...first, id: 4, busyName: 'processes:db', name: 'db' },
    { type: 'failed', id: 5, busyName: 'web', text: 'Unrelated' }), 'Stopped')
  assert.equal(page.retry().hidden, false)
  page.retry().click()
  assert.equal(page.calls.length, 3)
  assert.equal(page.calls[2].vm, 'a')
  assert.equal(page.calls[2].action.kind, 'processes')
  assert.equal(page.calls[2].action.name, 'web')
  assert.equal(page.show(first, failed, { ...first, id: 6, lines: ['PID 456'] }), 'PID 456')
  assert.equal(page.retry().hidden, true)
})

test('a failed first process read and a successful empty list both finish loading', () => {
  const page = processPane()
  page.read()
  assert.equal(page.show({ type: 'failed', id: 1, text: 'Stopped' }), 'Stopped')
  assert.equal(page.show({ type: 'processes', id: 2, lines: [] }), 'containers.empty_processes')
})

test('a rejected process request cannot bring back an old list or replace a newer reply', async () => {
  const page = processPane()
  page.read()
  const first = { type: 'processes', id: 1, lines: ['PID 123'] }
  page.show(first)
  const request = page.read()
  page.calls[1].resolve()
  await request
  assert.equal(page.show(first), 'Try again')
  page.read()
  page.show(first, { ...first, id: 4, lines: ['PID 456'] })
  page.calls[0].resolve({ id: 1 })
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(page.output(), 'PID 456')
})

test('selecting Processes while it is loading follows the same request', async () => {
  const page = processPane()
  const first = page.read()
  page.read()
  assert.equal(page.calls.length, 1)
  page.calls[0].resolve({ id: 2 })
  await first
  assert.equal(page.output(), 'Loading')
  page.show({ type: 'busy', id: 2 })
  page.read()
  assert.equal(page.calls.length, 1)
  assert.equal(page.show({ type: 'processes', id: 2, lines: ['PID 456'] }), 'PID 456')
})

test('Manage puts the guide under each container group and keeps the engine panel out of the list', () => {
  const inside = fs.readFileSync('assets/web/inside.js', 'utf8')
  const containers = fs.readFileSync('assets/web/guest-containers.js', 'utf8')
  const script = inside.slice(inside.indexOf('function sandboxGroup('), inside.indexOf('function noticesFor('))
    + containers.slice(containers.indexOf('function containers('), containers.indexOf('function usedBy('))
  const data = { engine: { rows: { version: '0.6.1' } }, containers: { state: 'known', rows: [{}] }, pending: [] }
  const node = (...args) => ({ ...element(...args), toggleAttribute() {}, replaceChildren(...items) { this.children = items } })
  const about = { question: node('button'), film: node('scene-card'), legend: node('div') }
  const render = vm.runInNewContext(script + '\nfunction podbag(id, tab, ctx) { return containers(id, ctx) }\nsandboxGroup', {
    kernelFoot: () => ({ update() {} }),
    state: { inside: { vms: { dev: data } } }, element: node, button: () => node('button'),
    meter: () => ({ update() {} }), t: key => key, source: tab => tab, podbagMark: () => node('svg'),
    busy() {}, checkingPackages() {}, text() {}, attr() {}, mark() {}, visible(n,on) { n.hidden = !on }, info() {},
    icon() {}, passwords() {}, rows() {}, panel: (_, key, create) => create(),
    enginePanel: () => assert.fail('unexpected engine panel'), aboutPodbag: () => about,
  })
  const group = render('dev', { manage: true, tab: 'containers', chosen() {} })
  group.update({ id: 'dev', can: {} })
  assert.ok(group.children[0].children.includes(about.question))
  assert.equal(group.children[1], about.film)
  assert.equal(group.children[2], about.legend)
  const engine = render('dev', { manage:true, tab:'engine' })
  data.engine.state = 'known'
  engine.update({ id:'dev', can:{}, kernel:{foot:{accept:'Update now'}} })
  assert.equal(engine.children[0].hidden,false)
  data.containers = { state: 'lack', action: 'prepare', text: 'Missing engine' }
  group.update({ id: 'dev', can: {} })
  assert.ok(group.children[0].children.includes(about.question))
})

test('launching an app makes room for the account step until the window starts', () => {
  const src = fs.readFileSync('assets/web/guest-apps.js', 'utf8')
  const code = src.slice(src.indexOf('function appRow('), src.indexOf('function upgrade('))
  const launch = {}
  let opening = { account: true, text: 'Creating your account in the sandbox' }
  let line
  const status = { classList: { toggle() {} } }
  const row = vm.runInNewContext(code + '\nappRow', {
    program: () => ({
      node: { classList: { toggle() {} }, append() {} },
      name: { addEventListener() {} }, status,
      render: (_, name, version, state) => { line = state },
    }),
    busy: () => opening, events: () => [], touching() {}, text() {}, size() {}, where() {},
    button: () => launch, menuButton: () => ({ classList: { add() {} } }),
    attr() {}, visible: (control, shown) => { control.hidden = !shown }, t: key => key,
  })('dev')
  row.update({ id: 'draw', name: 'Draw' })
  assert.equal(line, opening.text)
  assert.equal(launch.hidden, true)
  opening = { text: 'Starting' }
  row.update({ id: 'draw', name: 'Draw' })
  assert.equal(line, 'apps.opening')
  assert.equal(launch.hidden, false)
  assert.equal(launch.disabled, true)
})

test('only a kernel with container support replaces the new sandbox action', () => {
  const source = fs.readFileSync('assets/web/guest-actions.js', 'utf8')
  const code = source.slice(source.indexOf('function unavailable(')).split('\n}')[0] + '\n}\nunavailable'
  const render = vm.runInNewContext(code, {
    element, busy() {}, details: () => [], t: key => key, words: { NEW: 'New' },
    button: text => ({ text }), kernelButton: (text, task) => ({ text, task }),
  })
  const missing = { action: 'new', text: 'Try a new sandbox.' }
  const old = render({ id: '1' }, missing)
  assert.equal(old.children.at(-1).text, 'New')
  const current = render({ id: '1', kernel: { containers: true } }, missing)
  assert.equal(current.children[0].children[0], 'kernels.need')
  assert.equal(current.children.at(-1).text, 'kernels.update')
  assert.equal(current.children.at(-1).task().id, '1')
  const pending = render({ id:'1', kernel: { containerPending:'Next start · 7.3.11' } }, missing)
  assert.equal(pending.children[0].children[0], 'kernels.need')
  assert.equal(pending.children.at(-1).children[0], 'Next start · 7.3.11')
  assert.ok(!pending.children.some(n => n.text === 'New'))
})

test('a stored kernel notice leaves a stopped sandbox in its own group', () => {
  const source = fs.readFileSync('assets/web/inside.js','utf8')
  const grouping = source.slice(source.indexOf('const group = context.manage'),source.indexOf('rows(list, active'))
  const stopped = {id:'dev',off:true,kernel:{foot:{log:'dev'}}}
  const updating = {id:'running',off:true,kernel:{foot:{meter:{}}}}
  const result = vm.runInNewContext(grouping + '\n;({active,stopped})', {
    page:'containers', filters:{containers:{}}, context:{manage:true}, selected:[stopped, updating],
  })
  assert.deepEqual([...result.stopped],[stopped])
  assert.deepEqual([...result.active],[updating])
})

test('a cancelled container repair restores the original usable keyboard action', async () => {
  const source = fs.readFileSync('assets/web/kernels.js', 'utf8').replace(/^import .*$/gm,'').replace(/export /g,'')
  let focused
  const { kernelButton, kernelFoot } = vm.runInNewContext(source + '\n;({kernelButton,kernelFoot})', {
    element: (...args) => ({...element(...args), classList:{toggle(){}}}),
    button(label,run) {
      return { focus() { focused=this }, press() { run(true,this,0) }, classList:{toggle(){}} }
    },
    text() {}, attr() {}, words:{text:{}}, meter:()=>({update(){}}), queueMicrotask,
    enabled(node,can) { node.disabled=!can },
    visible(node,show) { node.hidden=!show },
    act(_command,_data,node) { node.disabled=true; focused=null },
  })
  const origin = kernelButton('Update kernel',()=>({kind:'offer',id:'dev'}))
  const foot = kernelFoot()
  origin.press()
  foot.update({title:'Restart?',accept:'Update now',cancel:true,later:true},'dev')
  const cancel = foot.children[1].children[0]
  assert.equal(focused,cancel)
  cancel.press()
  foot.update(null,'dev')
  await Promise.resolve()
  assert.equal(origin.disabled,false)
  assert.equal(focused,origin)
})
