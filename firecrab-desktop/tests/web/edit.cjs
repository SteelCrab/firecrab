const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const vm = require('node:vm')

function mount(file, component, overrides = {}) {
  const calls = []
  const document = {}
  function element(tag, style, ...children) {
    return {
      tag, style, children, dataset: {},
      classList: { add() {}, toggle(name, on) { this[name] = on } },
      focus() { document.activeElement = this }, select() {}, setAttribute() {},
      append(...nodes) { this.children.push(...nodes) },
      replaceChildren(...nodes) { this.children = nodes },
      add() {}, addEventListener() {}, matches: () => tag === 'input' || tag === 'select',
      insertBefore(node, before) {
        node.remove()
        node.parent = this
        this.children.splice(before ? this.children.indexOf(before) : this.children.length, 0, node)
      },
      remove() {
        if (this.parent) this.parent.children.splice(this.parent.children.indexOf(this), 1)
        this.parent = null
      },
    }
  }
  function button(label, run, cls) {
    const node = element('button', cls)
    node.click = (count = 0) => run(count === 0, node, count)
    node.text = node.textContent = label
    return node
  }
  const context = {
    document, element, button, clearTimeout, setTimeout, queueMicrotask, state: { vms: [] },
    attr(node, key, val) { node[key] = val },
    text(node, label) { node.text = node.textContent = label },
    enabled(node, value) { node.disabled = !value },
    visible(node, value) { node.hidden = !value },
    svg: element, mark() {}, input: value => Object.assign(element('input'), { value }),
    iconButton: (icon, label, run) => button(label, run, icon),
    Option: class {}, menuButton: (_, actions) => Object.assign(element('menu'), { actions }),
    words: { logos: { linux: {} }, text: new Proxy({}, { get: (_, key) => key }) },
    t: key => key,
    changeButton() { return Object.assign(button('', () => {}, 'change-icon'), { update(key) { this.key = key } }) },
    validName: name => /^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,62}$/.test(name),
    window: { open() { calls.push(['open']) } },
    act(action, fields, control) { calls.push([action, control, fields]) },
    task() { calls.push(['task']) },
    ...overrides,
  }
  const app = fs.readFileSync('assets/web/app.js', 'utf8')
  vm.runInNewContext(app.slice(app.indexOf('function rows('), app.indexOf('// ----- Connection')), context)
  const src = fs.readFileSync('assets/web/' + file + '.js', 'utf8')
    .replace(/^import .*$/gm, '').replace(/export /g, '')
  const controls = ['edit','sandbox','plan'].includes(file) ? ['amount','numbers', 'meter', 'kernels'].map(name =>
    fs.readFileSync('assets/web/' + name + '.js', 'utf8').replace(/^import .*$/gm, '').replace(/export /g, '')
  ).join('\n') : ''
  const section = vm.runInNewContext(controls + '\n' + src + '\n' + '(' + component + ')()', context)
  return { section, calls, document }
}

const edit = {
  ready: true, pending: true, now: [2, 4096, 16], wish: [], rules: [{min:1,max:8},{min:128,max:8192,memory:true},{min:16,max:64,disk:true}],
  draft: { id: '1', name: 'web', cpu: 2, ram: 4096, diskGb: 16,
    opened: { name: 'web', cpu: 2, ram: 4096, diskGb: 16 } },
}
const sandbox = { id: '1', running: true, name: 'web', edit, facts: Array(4).fill(['label', 'value']) }

test('a double click opens, connects or retries a port only once', () => {
  const rule = { hostPort: 8080, guestPort: 80, protocol: 'tcp' }
  for (const [item, action] of [[{ rule, http: true }, 'open'], [{ local: '::1' }, 'task'],
    [{ free: 8080 }, 'publish'], [{ retry: rule }, 'publish']]) {
    const { section, calls } = mount('ports', 'portSection')
    section.update({ ...sandbox, ports: [{ guest: 80, ...item }] })
    const use = section.children[1].children[0].children[3]
    use.click(1)
    use.click(2)
    assert.deepEqual(calls.map(c => c[0]), [action])
    if (action === 'publish') assert.equal(calls[0][1], use)
  }
})

test('a double click sends one restart and disables its own control', () => {
  const { section, calls } = mount('edit', 'card')
  section.show(sandbox)
  const restart = section.children.at(-1).children.find(node => node?.text === 'containers.restart')
  restart.click(1)
  restart.click(2)
  assert.deepEqual(calls.map(c => c[0]), ['restartEdit'])
  assert.equal(calls[0][1], restart)
})

test('a refresh with another name does not enable Save in an untouched form', () => {
  const { section } = mount('edit', 'card')
  section.update = section.show
  section.show(sandbox)
  const bar = section.children.at(-1).children
  bar.find(node => node?.text === 'edit.open').click()
  section.show({ ...sandbox, name: 'api', edit: { ...edit, draft: { ...edit.draft, name: 'api' } } })
  assert.equal(bar.find(node => node?.text === 'edit.save').disabled, true)
})

test('closing the network form returns to the same row or Add', () => {
  const { section, document } = mount('networks', 'networkSection')
  const rows = ['a', 'b'].map(id => ({ id, name: id, address: '', internetEnabled: true }))
  section.update({ ...sandbox, networks: { rows, choices: rows, editable: true, add: true } })
  const [top, list] = section.children
  const plus = top.children[2]
  const change = () => list.children[1].children.find(n => n.text === 'edit.open')
  const escape = () => list.children.find(n => n.onkeydown).onkeydown({ key: 'Escape', preventDefault() {}, stopPropagation() {} })
  change().click()
  escape()
  assert.equal(document.activeElement, change())
  plus.click()
  escape()
  assert.equal(document.activeElement, plus)
})

test('a service warning has its own dismiss button below the network rows', () => {
  const { section, calls } = mount('networks', 'networkSection')
  const warning = 'Security group web rule 1 still refers to 10.0.2.5/32'
  section.update({ ...sandbox, networks: { rows: [], choices: [], warning } })
  const message = section.children.find(n => n.style === 'net-warning')
  assert.equal(message?.children[0].text, warning)
  message.children[1].click()
  assert.equal(calls[0][0], 'dismissNetworkWarning')
})

test('a stack keeps name and disk as plain values and focuses the current CPU', () => {
  const { section, document } = mount('edit', 'card')
  const stack = 'Managed by stack demo'
  const options = [[{ value: 2 }], [{ value: 4096 }], [{ value: 16 }]]
  section.update = section.show
  section.show({ ...sandbox, edit: { ...edit, stack, options } })
  section.children.at(-1).children.find(node => node?.text === 'edit.open').click()
  const cells = section.children[1].children[1].children.filter(node => node.tag === 'dd')
  for (const i of [0, 4]) {
    const [value, input] = cells[i].children
    assert.equal(value.hidden, false)
    assert.equal(value.title, stack)
    assert.equal(input.hidden, true)
  }
  for (const i of [2, 3]) assert.equal(cells[i].children[1].hidden, false)
  assert.equal(document.activeElement, cells[2].children[1].children[0].children[1])
})

test('a network removed during editing returns focus to Add', () => {
  const { section, document } = mount('networks', 'networkSection')
  const rows = ['a', 'b'].map(id => ({ id, name: id, address: '', internetEnabled: true }))
  const networks = { rows, choices: rows, editable: true, add: true }
  section.update({ ...sandbox, networks })
  const [top, list] = section.children
  list.children[1].children.find(n => n.text === 'edit.open').click()
  section.update({ ...sandbox, networks: { ...networks, rows: [rows[0]] } })
  assert.equal(document.activeElement, top.children[2])
})

test('only the first available suggested port has a primary action', () => {
  const { section } = mount('ports', 'portSection')
  section.update({ ...sandbox, ports: [
    { guest: 1000, waiting: true },
    { guest: 2000, free: 2000 },
    { guest: 3000, free: 3000 },
  ] })
  const primary = section.children[1].children.map(row => row.children[3].classList.strong)
  assert.deepEqual(Array.from(primary), [false, true, false])
})

test('switching network editors saves the second network and keeps its draft across refreshes', () => {
  const { section, document, calls } = mount('networks', 'networkSection')
  const rows = ['a', 'b'].map((id, i) => ({ id, name: id, address: '10.0.' + i + '.5', subnetCidr: '10.0.' + i + '.0/24' }))
  const view = { ...sandbox, networks: { rows, choices: rows, editable: true, add: true } }
  section.update(view)
  const [top, list] = section.children
  const edit = index => list.children[index].editButton.click()
  edit(0)
  edit(1)
  const ip = list.children[1].children[2]
  assert.equal(ip.value, '10.0.1.5')
  ip.value = '10.0.1.6'
  ip.oninput()
  section.update(view)
  assert.equal(list.children[1].children[2], ip)
  assert.equal(document.activeElement, ip)
  list.children[1].children[4].click()
  const { form } = calls[0][2]
  assert.equal(form.old, 'b')
  assert.equal(form.network, 'b')
  assert.equal(form.address, '10.0.1.6')
  top.children[2].click()
  assert.equal(list.children[2].children[2].value, '')
  edit(0)
  assert.equal(list.children[0].children[2].value, '10.0.0.5')
})

test('switching port editors saves the second rule and keeps its draft across refreshes', () => {
  const { section, document, calls } = mount('ports', 'portSection')
  const ports = [8000, 9000].map(hostPort => ({ rule: { hostPort, guestPort: 80, protocol: 'tcp' } }))
  const view = { ...sandbox, ports }
  section.update(view)
  const [header, list] = section.children
  const edit = index => list.children[index].children[4].children[0].actions().find(a => a.id === 'change').run()
  const host = index => list.children[index].children[1].children[0]
  edit(0)
  edit(1)
  const port = host(1)
  assert.equal(port.value, 9000)
  port.value = '9010'
  port.oninput()
  section.update(view)
  assert.equal(host(1), port)
  assert.equal(document.activeElement, port)
  list.children[1].children[2].click()
  assert.equal(calls[0][2].old, ports[1].rule)
  assert.equal(calls[0][2].new.hostPort, 9010)
  header.children[1].click()
  assert.equal(host(0).value, '')
  edit(1)
  assert.equal(host(0).value, 8000)
})

test('late limits keep keyboard focus and typed text, and invalidate an excessive value', () => {
  const { section, document } = mount('edit', 'card')
  section.update = section.show
  section.show(sandbox)
  section.openEdit()
  const cpu = document.activeElement
  cpu.value = '007'
  cpu.oninput()
  const save = section.children.at(-1).children.find(n => n?.text === 'edit.save')
  assert.equal(save.disabled, false)
  section.show({ ...sandbox, edit: { ...edit, rules: [{min:1, max:4}, ...edit.rules.slice(1)] } })
  assert.equal(document.activeElement, cpu)
  assert.equal(cpu.value, '007')
  assert.equal(cpu['aria-invalid'], true)
  assert.equal(save.disabled, true)
})

test('a refusal from an older service returns to the memory field once', () => {
  const { section, document } = mount('edit', 'card')
  section.update = section.show
  section.show(sandbox)
  const reply = { ...sandbox, edit: { ...edit, memoryError: 'RAM must be a power of two' } }
  section.show(reply)
  assert.equal(section.editing, true)
  assert.equal(document.activeElement.value, '4')
  assert.equal(document.activeElement['aria-invalid'], true)
  section.children.at(-1).children.find(n => n?.text === 'word.cancel').click()
  section.show(reply)
  assert.equal(section.editing, false)
})

test('an empty optional command number has its usual hint and stays valid', () => {
  const { section: amount } = mount('plan', '() => numeric(field, () => {})', {
    field: { name: '--cpu', label: 'CPU', rule: { min: 1, max: 32, optional: true } },
  })
  amount.set('')
  assert.equal(amount.control['aria-invalid'], false)
  assert.equal(amount.node.children[2].text, 'sizes.max')
  amount.control.value = '33'
  amount.control.oninput()
  assert.equal(amount.control['aria-invalid'], true)
  assert.equal(amount.node.children[2].text, 'sizes.range')
})

test('a disk above the limit shows one explanation for the current and invalid values', () => {
  const { section: disk } = mount('edit', "() => amountField('Disk', () => {})")
  const rule = { min: 16, max: 8, original: 16, disk: true }
  disk.update(rule)
  disk.set(16)
  disk.update(rule)
  assert.equal(disk.row.children[2].text, 'edit.limit')
  assert.equal(disk.field['aria-invalid'], false)
  disk.field.value = '17'
  disk.update(rule)
  assert.equal(disk.field['aria-invalid'], true)
  assert.equal(disk.row.children[2].text, 'edit.limit')
})

test('new sandbox options immediately swap the size summary and field errors', () => {
  let contents
  const ok = {}
  mount('sandbox', '() => createSandbox(false, { cpu: 2, memory: 4, disk: 16 })', {
    state: { name: 'demo', vms: [], sandboxRules: [{ min: 1, max: 1 }, ...edit.rules.slice(1)],
      choices: { networks: [], images: [{ key: 'ubuntu' }] } },
    personal() {}, imageSearch() {}, sign() {}, icon() {},
    dialog(byKey, id, title, rows, label, create, update) {
      contents = rows
      update(ok)
      return () => update(ok)
    },
  })
  const [, , , , , , size, toggle, options] = contents
  const summary = size.children[2]
  assert.equal(summary.hidden, false)
  toggle.click()
  assert.equal(options.hidden, false)
  assert.equal(summary.hidden, true)
  assert.equal(ok.disabled, true)
  toggle.click()
  assert.equal(options.hidden, true)
  assert.equal(summary.hidden, false)
  assert.equal(ok.disabled, true)
})

test('a kernel question replaces the prompt and the next start never requests a restart', () => {
  const { section, calls } = mount('edit', 'card')
  const kernel = { version: '7.3.7', update: 'Update to 7.3.11' }
  section.show({ ...sandbox, kernel })
  const [, facts] = section.children[1].children
  facts.children.at(-1).children[1].click(1)
  assert.equal(calls[0][2].task.id, '1')
  kernel.foot = { title: 'Restart', token: 7, later: true, accept: 'Now', cancel: true }
  section.show({ ...sandbox, kernel })
  const [, , foot, prompt] = section.children
  assert.ok(prompt.hidden && !foot.hidden)
  foot.children[1].children.find(n => n.text === 'kernels.later').click(1)
  assert.equal(calls[1][2].task.token, 7)
  assert.equal(calls[1][2].task.restart, false)
  kernel.foot = null
  section.show({ ...sandbox, kernel })
  assert.ok(!prompt.hidden && foot.hidden)
})

test('a kernel notice sits above working controls and a question returns keyboard focus', async () => {
  const { section, document } = mount('edit', 'card')
  section.update = section.show
  const kernel = { version: '7.3.7', update: 'Update', foot: { title: 'Restored', log: '1' } }
  const show = () => section.show({ ...sandbox, kernel })
  show()
  const prompt = section.children.find(n => n?.style === 'prompt')
  const foot = section.children.find(n => n?.style === 'kernel-foot')
  assert.ok(!prompt.hidden && !foot.hidden)
  assert.ok(section.children.indexOf(foot) < section.children.indexOf(prompt))
  prompt.children.find(n => n?.text === 'edit.open').click()
  assert.ok(section.editing)
  prompt.children.find(n => n?.text === 'word.cancel').click()
  const offer = section.children[1].children[1].children.at(-1).children[1]
  offer.focus()
  offer.click()
  kernel.update = null
  kernel.foot = { title:'Restart', token:2, accept:'Now', later:true, cancel:true }
  show()
  const cancel = foot.children[1].children[0]
  assert.equal(document.activeElement, cancel)
  cancel.click()
  kernel.update = 'Update'
  kernel.foot = {title:'Failed',error:true}
  show()
  await Promise.resolve()
  assert.equal(document.activeElement, offer)
  assert.ok(!prompt.hidden && !foot.hidden)
})
