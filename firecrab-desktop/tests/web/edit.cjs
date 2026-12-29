const { test } = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const vm = require('node:vm')

function mount(file, component) {
  const calls = []
  const document = {}
  function element(tag, style, ...children) {
    return {
      tag, style, children, dataset: {},
      classList: { add() {}, toggle(name, on) { this[name] = on } },
      focus() { document.activeElement = this }, select() {}, setAttribute() {},
      append(...nodes) { this.children.push(...nodes) },
      replaceChildren(...nodes) { this.children = nodes },
      add() {},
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
    document, element, button, clearTimeout, setTimeout, state: { vms: [] },
    attr(node, key, val) { node[key] = val },
    text(node, label) { node.text = label },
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
  }
  const app = fs.readFileSync('assets/web/app.js', 'utf8')
  vm.runInNewContext(app.slice(app.indexOf('function rows('), app.indexOf('// ----- Connection')), context)
  const src = fs.readFileSync('assets/web/' + file + '.js', 'utf8')
    .replace(/^import .*$/gm, '').replace(/export /g, '')
  const section = vm.runInNewContext(src + '\n' + component + '()', context)
  return { section, calls, document }
}

const edit = {
  ready: true, pending: true, now: [2, 4096, 16], wish: [], options: [[], [], []],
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
  const restart = section.children[2].children.find(node => node?.text === 'containers.restart')
  restart.click(1)
  restart.click(2)
  assert.deepEqual(calls.map(c => c[0]), ['restartEdit'])
  assert.equal(calls[0][1], restart)
})

test('a refresh with another name does not enable Save in an untouched form', () => {
  const { section } = mount('edit', 'card')
  section.update = section.show
  section.show(sandbox)
  const bar = section.children[2].children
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
  section.children[2].children.find(node => node?.text === 'edit.open').click()
  const cells = section.children[1].children[1].children.filter(node => node.tag === 'dd')
  for (const i of [0, 4]) {
    const [value, input] = cells[i].children
    assert.equal(value.hidden, false)
    assert.equal(value.title, stack)
    assert.equal(input.hidden, true)
  }
  for (const i of [2, 3]) assert.equal(cells[i].children[1].hidden, false)
  assert.equal(document.activeElement, cells[2].children[1].children[0])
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
