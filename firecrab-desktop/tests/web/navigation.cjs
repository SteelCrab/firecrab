const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const fs = require('node:fs')

function part(file, start, end) {
  const src = fs.readFileSync('assets/web/' + file + '.js', 'utf8')
  return src.slice(src.indexOf(start), src.indexOf(end)).replaceAll('export ', '')
}

function page(answer) {
  const visits = []
  const current = { id: 'a', on: true }
  const globals = {
    side: { turn: 1 }, selected: 'a', current, page: 'sandbox', column: {}, draftVM: 'a',
    state: { vms: [current, { id: 'b' }], inside: { events: [] } },
    document: { addEventListener() {} }, failure: assert.fail,
    request: async () => answer, action: async () => answer,
    openTerminal: target => visits.push(target.vm), open: id => visits.push(id),
  }
  const app = part('app', 'const sending =', 'function seenFilm(')
  vm.runInNewContext(app, globals)
  const guest = part('guest-actions', 'const waiting =', "document.addEventListener('close'")
  const actions = vm.runInNewContext(guest + '\n({ task, hear })', { ...globals })
  const send = vm.runInNewContext(part('ai', '  async function send(', '  function watchScreen(') + '\nsend', globals)
  function leave() {
    ++globals.side.turn
    globals.current = { id: 'b', on: true }
    globals.selected = globals.draftVM = 'b'
  }
  return { ...actions, act: globals.act, send, visits, leave, globals }
}

for (const source of ['folder', 'application', 'container']) {
  test('a late ' + source + ' terminal respects a later sandbox selection', async () => {
    for (const move of [true, false]) {
      const { act, task, hear, visits, leave, globals } = page(source === 'container'
        ? { id: 4 } : { terminal: { vm: 'a', id: 8 } })
      const request = source === 'folder' ? act('terminal', { vm: 'a', folder: 'src' })
        : task('a', { kind: source === 'application' ? 'launch' : 'terminal', name: 'web' })
      if (source === 'container') await request
      if (move) leave()
      await request
      if (source === 'container') {
        globals.state.inside.events.push({ type: 'terminal', id: 4, vm: 'a', terminal: 8 })
        hear()
      }
      assert.deepEqual(visits, move ? [] : ['a'])
    }
  })
}

test('a chat can finish sending without moving back to its sandbox', async () => {
  for (const move of [true, false]) {
    const { send, visits, leave, globals } = page({ chat: 3 })
    const result = send(globals.current, null, { text: 'hello' })
    if (move) leave()
    assert.equal(await result, true)
    assert.deepEqual(visits, move ? [] : ['a'])
  }
})

test('changing the sandbox removes the old container fields before the next preview', async () => {
  let change, values, show, submit, answer
  const picker = { value: 'a', addEventListener(_, run) { change = run } }
  const calls = []
  const add = vm.runInNewContext(part('guest-draft', 'export function addContainer(', 'export function firstImages(') + '\naddContainer', {
    state: { vms: [{ id: 'a', on: true }, { id: 'b', on: true }] },
    picker: () => picker, named() {}, t: key => key, text() {}, attr() {}, clearTimeout() {},
    element: () => ({
      isConnected: true, addEventListener() { values = this },
      querySelector: () => ({ focus() {} }), replaceChildren() { this.name = null },
    }),
    fields(node, fields) { node.name = fields.name; return () => fields },
    button(_, run) { show = run; return {} }, visible(node, yes) { node.hidden = !yes },
    imageField: () => ({ field: { focus() {} }, close() {} }),
    dialog(_, kind, title, contents, label, run, update) { submit = run; return () => update({}) },
    request: () => new Promise(resolve => { answer = name => resolve({ fields: { name }, problems: [] }) }),
    task(vm, cmd) { calls.push([vm, cmd.fields.name]); return { id: 1 } },
    lastSandbox: null,
  })
  add(false, ['a', 'b'], () => {}, 'web')
  answer('first')
  await new Promise(setImmediate)
  show()
  assert.equal(values.hidden, false)
  assert.equal(values.name, 'first')
  picker.value = 'b'
  change()
  assert.ok(values.hidden || !values.name)
  await submit({})
  assert.deepEqual(calls, [])
  answer('second')
  await new Promise(setImmediate)
  await submit({ close() {} })
  assert.deepEqual(calls, [['b', 'second']])
})
