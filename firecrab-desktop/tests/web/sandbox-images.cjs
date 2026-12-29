const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const fs = require('node:fs')

test('retry after cleanup asks about the failed image only and respects a new user', () => {
  const src = fs.readFileSync('assets/web/sandbox-images.js', 'utf8')
  const code = src.slice(src.indexOf('function imageRow('), src.indexOf('function downloadRow('))
  let retry
  let asked
  const row = vm.runInNewContext(code + '\nimageRow()', {
    element: () => ({}),
    menuButton: () => ({ classList: { add() {} } }),
    text() {}, logo() {}, attr() {}, title: item => item.name,
    visible(node, value) { node.visible = Boolean(value) },
    button(label, run) { return retry = { run } },
    words: { text: { 'word.try_again': 'Try again' } },
    remove(_key, items) { asked = items.map(item => item.alias).join() },
  })
  const item = { alias: 'fedora-44', error: 'Failed' }
  row.update(item)
  assert.equal(retry.visible, true)
  retry.run()
  assert.equal(asked, 'fedora-44')
  row.update({ ...item, blocked: 'In use' })
  assert.equal(retry.visible, false)
})

test('a changing download leaves the selected Linux card in place', () => {
  const src = fs.readFileSync('assets/web/sandbox.js', 'utf8')
  const code = src.slice(src.indexOf('function imageCard('), src.indexOf('export function createSandbox('))
  const make = vm.runInNewContext(code + '\nimageCard', {
    element: () => ({}), mark() {},
    button: () => ({ dataset: {}, append(node) { this.bar = node } }),
    meter: () => ({ update(line) { this.line = line } }),
  })
  const card = make({ key: 'download:fedora:44', name: 'Fedora' })
  card.bar.update({ fraction: 0.4 })
  assert.equal(card.bar.line.fraction, 0.4)
  card.bar.update({ fraction: 0.7 })
  assert.equal(card.bar.line.fraction, 0.7)
  assert.equal(card.dataset.key, 'download:fedora:44')
})
