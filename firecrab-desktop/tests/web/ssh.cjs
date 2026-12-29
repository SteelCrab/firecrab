const assert = require('node:assert/strict')
const { test } = require('node:test')
const vm = require('node:vm')
const source = require('node:fs').readFileSync('assets/web/ssh.js', 'utf8')

function page(version) {
  const state = { ssh: { version, keys: [] } }
  const inputs = []
  let focused, scrolls = 0
  const element = (tag, cls, ...children) => {
    const node = {
      tag, children, classList: { add() {}, remove() {} },
      append(...items) { children.push(...items) },
      addEventListener() {}, removeAttribute() {}, scrollIntoView() { scrolls++ },
      focus() { focused = node },
    }
    if (tag === 'input') inputs.push(node)
    return node
  }
  const api = vm.runInNewContext(source.slice(source.indexOf('function note('), source.indexOf('function remove(')) + '\n;({ editor, keyRow })', {
    state, element, TextEncoder, requestAnimationFrame: cb => cb(), setTimeout() {}, words: { text: {} }, label: key => key,
    icon() {}, menuButton: () => element('menu'), attr() {}, visible() {},
    text(node, value) { node.text = value },
    enabled(node, value) { if (node) node.disabled = !value },
    button(label, click) { return { ...element('button'), click } },
  })
  return { ...api, element, inputs, state, scrolls: () => scrolls, focused: () => focused }
}

test('missing file metadata in a legacy key list does not imply a pasted key', () => {
  for (const version of [0, 2]) {
    const row = page(version).keyRow('work', {})
    row.update({ name: 'work', file: '', on: false })
    assert.equal(row.children[1].children[1].text, version === 2 ? 'pasted' : '')
  }
})

test('a matching passphrase longer than 1023 bytes points to the passphrase field', () => {
  const { editor, element, inputs, focused } = page(2)
  const box = element('div')
  editor(box, element('button')).menu().find(item => item.id === 'new').run()
  const form = box.children[0]
  inputs[0].value = 'Laptop'
  const [first, repeat] = inputs.filter(i => i.type === 'password')
  first.value = repeat.value = '한'.repeat(342)
  form.oninput()
  form.children.at(-1).children[1].click()
  assert.equal(form.children.at(-2).text, 'pass_limit')
  assert.equal(focused(), first)
})

test('reimporting the same key again brings its row back into view once per result', () => {
  const { keyRow, state, scrolls } = page(2)
  const row = keyRow('work', {})
  const key = { uid: 'work', name: 'work', file: 'work', on: true }
  state.ssh.created = 'work'
  for (const revision of [1, 1, 2]) {
    state.ssh.revision = revision
    row.update(key)
    assert.equal(scrolls(), revision)
  }
})

test('the preview keeps the display name separate from the SSH file name', () => {
  const { editor, element, inputs } = page(2)
  const box = element('div')
  editor(box, element('button')).menu().find(item => item.id === 'new').run()
  const form = box.children[0]
  for (const [name, file] of [['work/github', 'work-github'], ['known_hosts', 'known_hosts-2'], ['CON', 'CON-2']]) {
    inputs[0].value = name
    form.oninput()
    assert.equal(form.children.at(-3).children[1].text, '~/.ssh/' + file)
    assert.equal(inputs[0].value, name)
  }
})
