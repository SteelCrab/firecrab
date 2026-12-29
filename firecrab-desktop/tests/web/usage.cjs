const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const fs = require('node:fs')

const source = fs.readFileSync('assets/web/usage.js', 'utf8').replace(/^import .*$/gm, '').replaceAll('export ', '')
const { order, trace } = vm.runInNewContext(source + '\n({ order, trace })')

test('only a click changes the order and unknown values follow a measured zero', () => {
  for (const count of [1, 12, 60]) {
    const rows = Array.from({ length: count }, (_, i) => ({ id: String(i) }))
    const values = Object.fromEntries(rows.map(({ id }) => [id, [{ amount: +id }]]))
    values[0][0].amount = null
    const sort = order()
    sort.click(rows, values, 0)
    values[0][0].amount = 100
    assert.deepEqual(Array.from(sort.rows(rows)), [...rows].reverse())
    sort.click(rows, values, 0)
    assert.deepEqual(sort.rows(rows), rows)
  }
})

test('the line has a fixed scale and stops between samples', () => {
  const path = trace([{ percent: 0 }, { percent: 100 }, null, { percent: 50 }])
  assert.match(path, /^M0 26L1 2M3 14/)
  assert.equal(trace([]), '')
})

function components() {
  const element = (tag, name, ...children) => ({
    tag, name, children, style: {}, append(child) { children.push(child) },
    classList: { toggle(key, on) { this[key] = on } },
  })
  return vm.runInNewContext(source + '\n({ bar, tile })', {
    element, attr() {}, text(node, value) { node.textContent = value },
    words: { text: { 'usage.high': 'High' } },
  })
}

test('a bar moves only between known readings', () => {
  const bar = components().bar()
  for (const [ratio, moving] of [[undefined, false], [0.7, false], [0.1, true], [null, false], [0, false], [0.5, true]]) {
    bar.update({ ratio })
    assert.equal(!!bar.classList.moving, moving)
    if (ratio != null) assert.equal(bar.children[0].style.width, ratio * 100 + '%')
  }
})

test('the host warning follows the capacity and clears when the level drops', () => {
  const tile = components().tile('Disk', 2)
  const label = () => tile.children[1].children.map(child => child.textContent).join(' ').trim()
  tile.update({ now: '463 GB', size: '500 GB', full: true })
  assert.equal(label(), '463 GB / 500 GB High')
  tile.update({ now: '5 GB', size: '500 GB', full: false })
  assert.equal(label(), '5 GB / 500 GB')
})
