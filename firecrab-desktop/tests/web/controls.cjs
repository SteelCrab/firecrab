const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const vm = require('node:vm')

const code = fs.readFileSync('assets/web/controls.js','utf8')
function load(fn, context) {
  return vm.runInNewContext(code.replace(/^import .*$/gm, '').replace(/export /g, '') + '\n' + fn, context)
}

test('the menu follows the order and permissions received from the session', () => {
  const model = { menu: [{name:'resources',key:'resources',enabled:true,separate:true},
    {name:'start',key:'start',enabled:false}] }
  const entries = load('entries',{ words:{ text:{} }, element:()=>({}), svg:()=>({append(){}}) })(model)
  assert.deepEqual(Array.from(entries, e => e.id), ['resources','start'])
  assert.ok(entries[1].disabled && entries[0].separate)
})

test('a second click never turns the sandbox back off', () => {
  const asked = []
  const flip = load('flip', { act: action => asked.push(action) })
  const vm = { id: '1', switch: { enabled:true, on:false } }
  flip(vm,false,1)
  vm.switch.on=true
  flip(vm,false,2)
  vm.switch.enabled=false
  flip(vm,false,1)
  assert.deepEqual(asked,['start'])
})
