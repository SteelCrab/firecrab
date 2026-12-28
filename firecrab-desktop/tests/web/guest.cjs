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
    element: () => ({ replaceChildren() {}, classList: { toggle() {} } }),
    offGroup: () => ({update() {}}), clearPasswords() {}, hear() {}, visible() {}, attr() {},
    state: { vms, inside: { vms: { a: {containers: {state:'known', rows: items}}, b: { containers: {state:'known', rows: items}} } } },
    rows: (node, vms, key, row) => row(vms[0].id), sandboxGroup: (id, ctx) => { context = ctx },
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
