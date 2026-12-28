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
  const element=(tag, cls, ...children)=>({ tag,cls,children,append() {},contains(){return false},classList:{toggle(){}} })
  const button=(label,run,cls)=>({ ...element('button',cls,label), run })
  const current={id:'1',name:'dev',state:'On',can:{terminal:true},prompt:true,facts:[]}
  const context={
    current, selected:'1', restore:null, document:{activeElement:null}, state:{ai:{vms:{1:{heads:[{running:true,questions:[{}]}]}}}},
    words:{TERMINAL:'Terminal',text:{'sandbox.ring':'Ring: working','sandbox.dot':'Dot: waiting'}},side:{active:'sandbox'},
    menuButton:()=>({firstChild:{}}), mark(){}, attr(node,k,v){node[k]=v}, element, button,
    visible(node,b){node.hidden=!b}, enabled(){}, text(node,value){node.text=value},
    act(action,{vm}){called.push([action,vm])},
  }
  const screen=vm.runInNewContext(code.slice(code.indexOf('function makeScreen('),code.indexOf('function folderRow('))+'\nmakeScreen()',context)
  screen.update(current)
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
