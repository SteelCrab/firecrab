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
