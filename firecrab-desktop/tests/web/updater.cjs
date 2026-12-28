const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const source = require('node:fs').readFileSync('assets/web/updater.js', 'utf8')

function player(reduced) {
  const events = {}, scheduled = new Map(), drawn = []
  let next = 1
  const listen = (name, run) => { events[name] = run }
  const play = vm.runInNewContext(
    source.slice(source.indexOf('function newer('), source.indexOf('let edition,')) + '\nplay',
    {
      window: { addEventListener: listen }, document: { addEventListener: listen },
      innerHeight: 600, AbortController,
      ResizeObserver: class {
        constructor(run) { events.resize = run }
        observe() {}
        disconnect() {}
      },
      matchMedia: () => ({ matches: reduced, addEventListener() {} }),
      requestAnimationFrame: run => { scheduled.set(++next, run); return next },
      cancelAnimationFrame: id => scheduled.delete(id),
      Film: { draw: (canvas, _, time) => drawn.push([canvas, time]) },
      attr() {}, words: { text: {} },
    },
  )
  const items = [0, 200, 400].map((top, i) => ({
    canvas: i, time: 0, film: { scene: { length: 8 } },
    node: {
      top, getBoundingClientRect() { return { top: this.top, bottom: this.top + 200 } },
      addEventListener(name, run) { this[name] = run },
    },
  }))
  const stop = play(items)
  events.resize()
  function frame(at) {
    assert.equal(scheduled.size, 1)
    const [id, tick] = scheduled.entries().next().value
    scheduled.delete(id)
    tick(at)
    return drawn.at(-1)
  }
  return { items, events, scheduled, drawn, frame, stop }
}

test('only the film nearest the middle runs, and a click pauses and resumes it', () => {
  const p = player(false)
  assert.deepEqual(p.frame(100), [1, 0])
  assert.deepEqual(p.frame(200), [1, 0.1])
  p.items[1].node.click()
  assert.equal(p.scheduled.size, 0)
  p.items[1].node.click()
  assert.deepEqual(p.frame(300), [1, 0.1])
  for (const item of p.items) item.node.top -= 200
  p.events.scroll()
  assert.deepEqual(p.frame(400), [2, 0])
  p.stop()
  assert.equal(p.scheduled.size, 0)
})

test('reduced motion leaves all three films at the last step', () => {
  const p = player(true)
  assert.deepEqual(p.drawn, [[0, 8], [1, 8], [2, 8]])
  p.events.scroll()
  assert.equal(p.scheduled.size, 0)
  p.stop()
})

test('a version dot compares the full numbers and marks every skipped release', () => {
  const newer = vm.runInNewContext(source.slice(source.indexOf('function newer('), source.indexOf('function play(')) + '\nnewer')
  assert.equal(newer('0.5.10', '0.5.9'), true)
  assert.equal(newer('0.5.3', '0.5.1'), true)
  assert.equal(newer('0.5.2', '0.5.1'), true)
  assert.equal(newer('0.5.1', '0.5.1'), false)
  assert.equal(newer('0.5.0', '0.5.1'), false)
})

test('a terminal link opens the explanation even without a local service', () => {
  const buttons = new Map()
  const element = () => ({ append() {}, replaceChildren() {} })
  const code = source.slice(source.indexOf('let edition,'), source.indexOf('customElements.define'))
  const Update = vm.runInNewContext(code + '\nUpdatePage', {
    HTMLElement: class {}, element, attr() {}, play() {}, newer: () => false, scrollY: 0,
    words: { text: { 'update.go': 'Open' } },
    state: { terminalsHere: false, updates: {}, updatePanel: { notes: [] } },
    button(label, click) { buttons.set(label, click); return element() },
  })
  let place
  const page = new Update()
  page.features = element()
  page.tablist = element()
  page.list = [{ version: '0.5.2', features: [{ place: 'terminal' }] }]
  page.go = target => { place = target }
  page.show(0)
  assert.ok(buttons.has('Open'))
  buttons.get('Open')()
  assert.equal(place, 'terminal')
})

test('the icon story stays under Other changes and opens the overview', () => {
  const element = (tag, cls, ...children) => ({
    tag, children, append(child) { this.children.push(child) }, replaceChildren() { this.children = [] },
  })
  const code = source.slice(source.indexOf('let edition,'), source.indexOf('customElements.define'))
  const Update = vm.runInNewContext(code + '\nUpdatePage', {
    HTMLElement: class {}, element, attr() {}, play() {}, newer: () => false, scrollY: 0,
    words: { text: { 'update.go': 'Open' } }, state: { updates: {}, updatePanel: { notes: [] } },
    button(label, click) { return { label, click } },
  })
  const page = new Update()
  page.features = element()
  page.tablist = element()
  page.list = [{ version: '0.5.3', features: [{ title: 'Chat' }], other: { title: 'Icon', place: 'overview' } }]
  let place
  page.go = target => { place = target }
  page.show(0)
  const [notes, first] = page.features.children
  assert.equal(first.tag, 'div')
  assert.equal(notes, page.notes)
  assert.equal(notes.hidden, true)
  notes.children[0].children[1].click()
  assert.equal(place, 'overview')
})


test('uninstalled features show their explanation only as help and never offer a jump', () => {
  const element = (tag, cls, ...children) => ({
    tag, children, append(child) { this.children.push(child) }, replaceChildren() { this.children = [] },
  })
  const code = source.slice(source.indexOf('let edition,'), source.indexOf('customElements.define'))
  const Update = vm.runInNewContext(code + '\nUpdatePage', {
    HTMLElement: class {}, element, attr() {}, play() {}, newer: () => true, scrollY: 0,
    words: { text: {} }, state: { updates: {}, updatePanel: { notes: [] } },
    button: label => element('button', '', label),
  })
  const page = new Update()
  page.features = element()
  page.tablist = element()
  page.list = [{ version: '0.5.3', features: [{ title: 'Tabs', sentence: 'Open new tabs', place: 'work' }] }]
  page.show(0)
  const row = page.features.children[0]
  assert.equal(row.children.length, 1)
  assert.equal(row.children[0].title, 'Open new tabs')
})
