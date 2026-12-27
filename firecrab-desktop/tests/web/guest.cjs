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
