const { test } = require('node:test')
const assert = require('node:assert/strict')
const vm = require('node:vm')
const fs = require('node:fs')
const src = fs.readFileSync('assets/web/sidebar.js', 'utf8')

test('the sidebar keeps busy and open chats before newer ones', () => {
  const rank = vm.runInNewContext(src.slice(src.indexOf('function sidebarChats('), src.indexOf('function sandboxRow(')) + '\nsidebarChats')
  const heads = [5, 4, 3, 2, 1].map(id => ({ id, priority: id === 2 || id === 3 }))
  assert.deepEqual(Array.from(rank(heads, 1), h => h.id), [3, 2, 1])
  assert.deepEqual(Array.from(rank(heads), h => h.id), [3, 2, 5])
  assert.equal(heads[0].id, 5)
})

test('the shell prompt opens the selected sandbox and the tab explains both chat marks', () => {
  const code=fs.readFileSync('assets/web/app.js','utf8')
  const called=[]
  const element=(tag, cls, ...children)=>({ tag,cls,children,append() {},contains(){return false},classList:{toggle(){}},style:{setProperty(){}} })
  const button=(label,run,cls)=>({ ...element('button',cls,label), run })
  const current={id:'1',name:'dev',logo:'ubuntu',defaultIcon:'logo:ubuntu',on:true,state:'On',can:{terminal:true},prompt:true,edit:{},facts:[]}
  const context={
    current, selected:'1', restore:null, document:{activeElement:null}, state:{ai:{vms:{1:{heads:[{running:true,questions:[{}]}]}}}},
    changeButton:()=>({ update(...args){ this.choice=args } }),
    attachMenu:node=>{node.updateMenu=()=>{}},card:(menu,terminal,badge,shell,log)=>({
      ...element('section','screen',menu,element('div','card-top',badge),element('div','prompt',shell,log,terminal)),
      show(){},
    }),
    words:{logos:{ubuntu:{ dark:'#f0683a' }},TERMINAL:'Terminal',text:{'sandbox.ring':'Ring: working','sandbox.dot':'Dot: waiting'}},side:{active:'sandbox'},
    menuButton:()=>({firstChild:{}}), mark(){}, attr(node,k,v){node[k]=v}, element, button,
    visible(node,b){node.hidden=!b}, enabled(){}, text(node,value){node.text=value},
    act(action,{vm}){called.push([action,vm])},
  }
  const screen=vm.runInNewContext(code.slice(code.indexOf('function makeScreen('),code.indexOf('function folderRow('))+'\nmakeScreen()',context)
  screen.update(current)
  assert.deepEqual(screen.children[1].children[0].choice, ['vm:1', 'logo:ubuntu', true])
  const prompt=screen.children.at(-1).children.find(n=>n.text==='dev:~$')
  assert.equal(prompt.tag,'button')
  prompt.run(true,prompt,1)
  assert.deepEqual(called,[['terminal','1']])
  const tab=vm.runInNewContext(code.slice(code.indexOf('function tabFor('),code.indexOf('const tabResize'))+"\ntabFor('1')",context)
  tab.update(current)
  assert.match(tab.title,/Ring: working/)
  assert.match(tab.title,/Dot: waiting/)
})

test('a failure can gain a boot log action when the next snapshot arrives', () => {
  const source = fs.readFileSync('assets/web/app.js', 'utf8')
  const element = (tag, cls, ...children) => ({
    tag, children, classList: { add() {} }, append(n) { children.push(n) },
    prepend(n) { children.unshift(n) }, replaceChildren(...items) { children.splice(0, children.length, ...items) },
  })
  const context = {
    attr() {}, enabled() {}, words: {}, element, text(node, t) { node.textContent = t },
    iconButton() {}, remedies(item) { return element('div', '', item.repair?.action) },
  }
  const code = source.slice(source.indexOf('function updateRemedies('), source.indexOf('let localFailure'))
  const node = vm.runInNewContext(code + '\nmessage(3)', context)
  const issue = { text: 'Boot failed', failed: true, title: 'dev' }
  node.update(issue)
  assert.ok(!JSON.stringify(node).includes('boot'))
  node.update({ ...issue, repair: { action: 'boot', vm: '1' } })
  assert.ok(JSON.stringify(node).includes('boot'))
})

test('the small sandbox mark warns through icon refreshes and restores the current choice', () => {
  const app = fs.readFileSync('assets/web/app.js', 'utf8')
  const icons = fs.readFileSync('assets/web/icons.js', 'utf8')
  const code = app.slice(app.indexOf('function mark('), app.indexOf('// Keep the same controls')) +
    icons.slice(icons.indexOf('export function personal('), icons.indexOf('export function changeButton(')).replace(/export /g, '')
  const node = {
    dataset: {}, children: [],
    get firstElementChild() { return this.children[0] },
    prepend(n) { this.children.unshift(n) },
  }
  const picture = value => ({
    value, localName: value.startsWith('png:') ? 'img' : 'svg',
    matches(selector) {
      const kind = value === 'warning' ? 'svg.attention' : '.personal'
      return selector.split(',').some(s => s === kind || s === this.localName || s === this.localName + kind)
    },
    replaceWith(next) { node.children[0] = next },
  })
  const state = { icons: { 'vm:1': 'png:sample' } }
  const { mark, refreshIcons } = vm.runInNewContext(code + '\n({mark, refreshIcons})', {
    state, icon: picture, drawing: picture, pictures: new Map(),
    document: { querySelectorAll: () => node.dataset.iconKey ? [node] : [], querySelector: () => null },
  })
  const sandbox = { id: '1', on: true, defaultIcon: 'logo:ubuntu' }
  mark(node, sandbox, 14)
  assert.equal(node.firstElementChild.value, 'png:sample')
  mark(node, { ...sandbox, error: true }, 14)
  assert.deepEqual(node.children.map(n => n.value), ['warning'])
  state.icons['vm:1'] = 'logo:nginx'
  refreshIcons()
  assert.deepEqual(node.children.map(n => n.value), ['warning'])
  mark(node, sandbox, 14)
  assert.deepEqual(node.children.map(n => n.value), ['logo:nginx'])
  mark(node, { ...sandbox, error: true }, 28)
  assert.deepEqual(node.children.map(n => n.value), ['logo:nginx'])
})

test('sidebar hover checks the visible label again after each resize', () => {
  const code = src.slice(src.indexOf('function sidebarTip('), src.indexOf('function sandboxRow('))
  const tip = vm.runInNewContext(code + '\nsidebarTip')
  const label = { textContent: 'SSH keys', clientWidth: 80, scrollWidth: 80, getClientRects: () => [1] }
  const row = { classList: { contains: () => false }, querySelector: () => label, getAttribute: () => label.textContent }
  const event = { target: { closest: () => row } }
  tip(event)
  assert.equal(row.title, '')
  label.clientWidth = 40
  tip(event)
  assert.equal(row.title, label.textContent)
  label.clientWidth = 80
  tip(event)
  assert.equal(row.title, '')
  label.getClientRects = () => []
  tip(event)
  assert.equal(row.title, label.textContent)
})

test('the status in the title is readable without announcing every tick', () => {
  const element = (tag, cls, ...children) => ({
    tag, cls, children, append(n) { children.push(n) }, classList: { toggle() {} },
  })
  const create = vm.runInNewContext(src.slice(src.indexOf('function sections('), src.indexOf('const tabId')) + '\nsections', {
    element, words: { text: { 'controls.power': '{name} · {state}' } },
    button: (name, run, cls) => element('button', cls), attr(node, k, v) { node[k] = v },
    text(node, value) { if (node) node.value = value }, mark() {}, enabled() {}, visible() {},
    hasWork() {}, touching() {}, count() {},
  })
  const head = create()
  const [, power, status] = head.node.children[0].children
  for (const progress of ['Stopping 1 s', 'Stopping 2 s']) {
    head.update({ name: 'dev', progress, switch: { on: true, moving: true }, can: {} }, 'overview')
    assert.equal(status.value, progress)
    assert.equal(power['aria-label'], 'dev · ' + progress)
    assert.notEqual(status.role, 'status')
    assert.equal(status['aria-live'], undefined)
  }
})

test('Chat from Manage reports unavailable AI without claiming an open chat', () => {
  const js = fs.readFileSync('assets/web/ai.js', 'utf8')
  const openVMs = new Set()
  const notes = [], visits = []
  const toggle = vm.runInNewContext(js.slice(js.indexOf('  function open(vm, chat)'), js.indexOf('  async function load(older')) + '\ntoggle', {
    page: 'containers', chosen: { id: 'dev' }, state: { ai: null }, openVMs, watchScreen() {},
    label: key => key, failure: key => notes.push(key), choose: id => visits.push(id),
  })
  toggle()
  assert.deepEqual(notes, ['guest.elsewhere'])
  assert.equal(openVMs.size, 0)
  assert.deepEqual(visits, [])
})

test('the tab uses the selected page name even for a new Manage item', () => {
  const code = src.slice(src.indexOf('function pageName('), src.indexOf('export function sidebar('))
  const name = vm.runInNewContext(code + '\npageName', {
    words: { FIND_COMMAND: 'Find a command', COMMANDS: 'Commands', text: { 'usage.all': 'All sandboxes', 'ai.new_chat': 'New chat' } },
  })
  const items = [
    { key: 'image', name: 'Images' }, { key: 'kernel', name: 'Kernels' }, { key: 'ai/all', name: 'At a glance' },
    { key: 'host', name: 'Hosts' }, { key: 'future', name: 'Future page' },
  ]
  for (const item of items) assert.equal(name(item.key, items), item.name)
  assert.equal(name('usage', items), 'All sandboxes')
  assert.equal(name('search', items), 'Find a command')
  assert.equal(name('ai/new', items), 'New chat')
})

test('leaving a fresh rollback clears the running message from the browser', () => {
  const script = src.slice(src.indexOf('const kernelPlace ='), src.indexOf('const terminals = !guide'))
  const leave = []
  vm.runInNewContext(script, {
    main: {kernelPlace:'sandbox/1/overview'}, active:'containers',
    state:{ kernels:{foot:{log:'1'}}, vms:[{kernel:{foot:{log:'1'}}}] },
    act: (_, {task}) => leave.push(task.kind),
  })
  assert.deepEqual(leave, ['leave'])
})

test('release links open management pages without a sandbox and Back returns to updates', () => {
  const code = src.slice(src.indexOf('  function visit('), src.indexOf('  function manage('))
  for (const [place, key] of [['usage', 'usage'], ['kernels', 'kernel'], ['images', 'image'], ['ssh-keys', 'ssh']]) {
    const pages = []
    let back, pushed = false
    const visit = vm.runInNewContext(code + '\nvisit', {
      shown: null, signal: {}, location: { href: '/' },
      history: { pushState() { pushed = true } },
      window: { addEventListener(event, handler) { if (event === 'popstate') back = handler } },
      manage: page => pages.push(page), newSandbox: () => pages.push('new'),
    })
    visit({ place })
    assert.deepEqual(pages, [key])
    assert.ok(pushed)
    back()
    assert.deepEqual(pages, [key, 'update'])
  }
})
