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
  const code = src.slice(src.indexOf('function engineAction('), src.indexOf('export function enginePanel('))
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
