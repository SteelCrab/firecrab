const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const fs = require('node:fs')
const document = {}

function element(tag, style, ...children) {
  return {
    tag, children, dataset: {},
    get childNodes() { return this.children },
    addEventListener() {},
    append(...nodes) { this.children.push(...nodes) },
    replaceChildren(...nodes) { this.children = nodes },
    contains(node) { return this === node || this.children.some(c => c?.contains?.(node)) },
    focus() { document.activeElement = this },
    querySelector(tag) {
      if (this.tag === tag) return this
      for (const c of this.children) {
        const match = c?.querySelector?.(tag)
        if (match) return match
      }
    },
  }
}

function load(file, first, last, context) {
  const src = fs.readFileSync('assets/web/' + file + '.js', 'utf8')
  const code = src.slice(src.indexOf('function ' + first + '('), src.indexOf('function ' + last + '(')).replace(/(async|export)\s*$/, '')
  const button = name => element('button', '', name)
  const attr = (node, key, value) => { node[key] = value }
  return vm.runInNewContext(code + '\n' + first, { document, button, attr, element, icon: name => name, sign: page => page, ...context })
}

test('checking again keeps the keyboard on the update card and the notes open', () => {
  const node = element('section')
  const group = { key: 'update' }
  const detail = { querySelector: () => node }
  const ready = { title: 'Ready', buttons: [{ path: 'check' }, { path: 'notes' }], notes: [] }
  const state = { updatePanel: ready }
  const panel = load('commands', 'panel', 'show', { state, detail, group })
  panel()
  node.querySelector('button').focus()
  node.querySelector('details').open = true
  state.updatePanel = { title: 'Checking', buttons: [] }
  panel()
  assert.equal(document.activeElement, node.querySelector('b'))
  assert.equal(document.activeElement.role, 'status')
  state.updatePanel = ready
  panel()
  assert.equal(document.activeElement, node.querySelector('button'))
  assert.equal(node.querySelector('details').open, true)
})

test('a new version is announced and the search icons are silent', () => {
  const state = { hasUpdate: true }
  const t = { 'scene.update.new': 'New version' }
  const groupRow = load('sidebar', 'groupRow', 'read', {
    state, t, sign() {}, text() {}, commands: {}, active: '',
  })
  const row = groupRow('update')
  row.update({ name: 'Update' })
  assert.equal(row['aria-label'], 'Update · New version')
  state.hasUpdate = false
  row.update({ name: 'Update' })
  assert.equal(row['aria-label'], 'Update')
  const actions = load('commands', 'actions', 'panel', { group: null, state: { vms: [] } })
  for (const hit of [{ page: 'apps' }, { vm: '1' }, { path: 'service resorce', display: 'service resource', groupName: 'Service' }]) {
    const list = actions([{ ...hit, name: 'Item' }])
    assert.equal(list.querySelector('b').querySelector('span')['aria-hidden'], true)
    if (hit.page) assert.equal(list.querySelector('span').children[0], hit.page)
    if (hit.path) {
      assert.equal(list.querySelector('code'), undefined)
      assert.equal(list.querySelector('button').title, 'firecrab service resource\nService')
    }
  }
})

test('an installed screen with only a memory warning starts with one press', () => {
  const status = load('screen', 'status', 'screenView', {
    visible() {}, label: key => key,
    button: (name, run) => ({ name, run }),
  })
  const info = element('div')
  info.classList = { toggle() {} }
  const sent = []
  for (const start of [false, true]) {
    status(info, { kind: 'missing', prepare: true, start }, e => sent.push(e.type), {}, 'dev')
    info.children.find(c => c.name === 'screen.setup').run()
  }
  assert.deepEqual(sent, ['preview', 'prepare'])
})

test('the browser only requests the screen check once per running sandbox in scope', () => {
  const sandbox = { id: 'dev', running: false }
  const calls = []
  const state = { vms: [sandbox], ai: { vms: { dev: { rights: {} } } } }
  const permissions = load('ai-pages', 'permissions', 'management', {
    state, action: task => calls.push(task.vm), label: key => key,
    visible() {}, text() {}, mark() {}, rows() {},
  })
  const page = permissions()
  page.update()
  assert.deepEqual(calls, [])
  sandbox.running = true
  for (let i = 0; i < 10; i++) page.update()
  assert.deepEqual(calls, ['dev'])
  sandbox.running = false
  page.update()
  sandbox.running = true
  page.update()
  assert.deepEqual(calls, ['dev', 'dev'])
})

test('the tooltip keeps the group and path even for a raw catalog row', () => {
  const commands = new Map([['vm list', { groupName: 'Sandboxes' }]])
  const actions = load('commands', 'actions', 'panel', { group: null, commands })
  const row = { name: 'List sandboxes', path: 'vm list', display: 'vm list' }
  assert.equal(actions([row]).querySelector('button').title, 'firecrab vm list\nSandboxes')
})

test('each search section has one heading and no repeated type on the right', () => {
  const actions = load('commands', 'actions', 'panel', { group: null, state: { vms: [] } })
  const list = actions([
    { kind: 'Sandboxes', vm: 'one', name: 'One' },
    { kind: 'Sandboxes', vm: 'two', name: 'Two' },
    { kind: 'Screens', page: 'apps', name: 'Linux apps' },
    { kind: 'Recent commands', path: 'vm list', groupName: 'Sandboxes', display: 'vm list', name: 'List' },
  ], true)
  assert.deepEqual(list.children.map(section => section['aria-label']), ['Sandboxes', 'Screens', 'Recent commands'])
  assert.equal(list.children[0].children.length, 3)
  assert.equal(list.querySelector('code'), undefined)
})
