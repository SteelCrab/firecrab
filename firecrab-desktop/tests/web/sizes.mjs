import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { readAmount, stepAmount, displayAmount, selectedSize, fitsSize } from '../../assets/web/amount.js'

const tests = JSON.parse(readFileSync(new URL('../data/sizes.json', import.meta.url)))
const rules = {
  roundedLimit: { min: 512, max: 2047, service: true, memory: true },
  volume: { min: 1, max: 65535, disk: true },
  cpu: { min: 1, max: 32 },
  disk: { min: 16, max: 500 },
  ram: { min: 128, max: 32768, memory: true },
  limitedRam: { min: 128, max: 3968, memory: true },
  serviceDisk: { min: 64, max: 65536, service: true, disk: true },
  serviceRam: { min: 512, max: 24576, service: true, memory: true },
}
test('the window and the page accept and step through the same numbers', () => {
  for (const [kind, lang, input, value, ...steps] of tests) {
    const rule = rules[kind]
    assert.equal(readAmount(rule, input, lang), value, kind + ' ' + input)
    steps.forEach((step, i) => assert.equal(stepAmount(rule, value, !!i), step, kind + ' ' + input))
  }
})
test('a rounded display preserves the original MiB and both values select a size', () => {
  const rule = { ...rules.serviceRam, original: 8000 }
  assert.equal(readAmount({ ...rules.ram, max: 7936 }, '7.8', 'en'), 7936)
  assert.equal(displayAmount(rule, 8000, 'de'), '7,8')
  assert.equal(readAmount(rule, '7,8', 'de', 8000), 8000)
  assert.equal(selectedSize(4, 8000, true), -1)
  assert.equal(selectedSize(4, 8192, true), 1)
  assert.equal(selectedSize(2, 8192, true), -1)
  assert.deepEqual([0,1,2,3].map(i => fitsSize(i, [{max:2}, {max:4096}], true)), [true,false,false,false])
})
