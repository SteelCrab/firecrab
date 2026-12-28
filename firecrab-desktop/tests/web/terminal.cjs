const assert = require('node:assert/strict')
const { test } = require('node:test')
const vm = require('node:vm')
const source = require('node:fs').readFileSync('assets/web/terminal.js', 'utf8')
const code = source.slice(source.indexOf('// ----- Keys -----'), source.indexOf('// ----- End of keys -----'))
const loaded = vm.runInNewContext(code + '\n({ route, keyboard, mayFocus, tabFocus, leaveKey, emptyButton })', { TextEncoder })
// Objects of the other context compare as plain data.
const plain = value => value && typeof value === 'object' ? JSON.parse(JSON.stringify(value)) : value
const route = (e, mac) => plain(loaded.route(e, mac))
const { keyboard, mayFocus, tabFocus, leaveKey, emptyButton } = loaded

function key(code, name, fields = {}) {
  return { code, key: name, keyCode: 0, isComposing: false, shiftKey: false, ctrlKey: false, altKey: false,
    metaKey: false, getModifierState: () => false, prevented: false, preventDefault() { this.prevented = true },
    stopped: false, stopPropagation() { this.stopped = true }, ...fields }
}

function field(mac = true) {
  const input = { value: '', addEventListener(type, run) { this[type] = run } }
  const sent = [], hooks = { left: 0, copied: 0, long: 0, ended: 0, preedit: [], selected: null }
  keyboard(input, event => sent.push(plain(event)), {
    preedit: value => hooks.preedit.push(value),
    leave: () => hooks.left++,
    copy: () => hooks.copied++,
    selection: () => hooks.selected,
    tooLong: () => hooks.long++,
    end: () => hooks.ended++,
  }, mac)
  return { input, sent, hooks }
}

test('Cmd+Enter leaves the command terminal running until Stop is pressed', async () => {
  const commands = require('node:fs').readFileSync('assets/web/commands.js', 'utf8')
  const body = commands.slice(commands.indexOf('async function run('), commands.indexOf('async function submit('))
  const active = { id: 7, running: true, terminal: { id: 3 } }
  const calls = []
  const run = vm.runInNewContext(body + '\nrun', {
    path: 'shell', state: { runs: { shell: active } }, preview: { match: 7, valid: true },
    current: () => true, pending: false, request: (name, data) => calls.push([name, data.id]),
  })
  const terminal = field()
  const enter = key('Enter', 'Enter', { metaKey: true })
  terminal.input.keydown(enter)
  if (!enter.stopped) await run()
  assert.deepEqual(terminal.sent, [])
  assert.deepEqual(calls, [])
  await run(true)
  assert.deepEqual(calls, [['stop', 7]])
  active.running = false
  await run()
  assert.deepEqual(calls, [['stop', 7]])
  active.running = true
  active.terminal = null
  await run()
  assert.deepEqual(calls, [['stop', 7], ['stop', 7]])
})

test('keys go to the program, to the field or to the browser', () => {
  const mac = (e) => route(e, true), other = (e) => route(e, false)
  assert.equal(mac(key('KeyT', 't', { metaKey: true })), 'browser')
  assert.equal(mac(key('KeyW', 'w', { metaKey: true })), 'browser')
  assert.equal(mac(key('KeyV', 'v', { metaKey: true })), 'browser')
  assert.equal(mac(key('KeyC', 'c', { metaKey: true })), 'copy')
  assert.deepEqual(mac(key('ArrowLeft', 'ArrowLeft', { metaKey: true })),
    { type: 'key', name: 'ArrowLeft', shift: false, ctrl: false, alt: false, meta: true })
  assert.equal(mac(key('KeyE', 'é', { altKey: true })), 'text')
  assert.equal(mac(key('KeyA', 'a')), 'text')
  assert.equal(mac(key('Escape', 'Escape', { ctrlKey: true, shiftKey: true })), 'leave')
  // Windows keeps Ctrl+Shift+Esc for itself: there Shift+F6 leaves.
  assert.equal(other(key('F6', 'F6', { shiftKey: true })), 'leave')
  assert.equal(other(key('Escape', 'Escape', { ctrlKey: true, shiftKey: true })).name, 'Escape')
  assert.equal(mac(key('F6', 'F6', { shiftKey: true })).name, 'F6')
  assert.equal(other(key('F6', 'F6', { shiftKey: true, ctrlKey: true })).name, 'F6')
  assert.deepEqual([leaveKey(true), leaveKey(false)], ['Ctrl+Shift+Esc', 'Shift+F6'])
  for (const name of ['Escape', 'Tab', 'F5', 'Enter']) {
    assert.equal(mac(key(name, name)).name, name)
  }
  // Ctrl+C on a Korean layout is still Ctrl+C.
  assert.deepEqual(mac(key('KeyC', 'ㅊ', { ctrlKey: true })),
    { type: 'key', char: 'c', text: 'ㅊ', shift: false, ctrl: true, alt: false, meta: false })
  assert.equal(other(key('KeyC', 'C', { ctrlKey: true, shiftKey: true })), 'copy')
  for (const letter of ['V', 'T', 'W']) {
    assert.equal(other(key('Key' + letter, letter, { ctrlKey: true, shiftKey: true })), 'browser')
  }
  assert.equal(other(key('KeyK', 'K', { ctrlKey: true, shiftKey: true })).char, 'k')
  assert.equal(other(key('KeyQ', 'q', { ctrlKey: true })).char, 'q')
  assert.equal(other(key('KeyB', 'b', { altKey: true })).char, 'b')
  assert.equal(other(key('KeyQ', '@', { ctrlKey: true, altKey: true, getModifierState: k => k === 'AltGraph' })), 'text')
  assert.equal(other(key('ShiftLeft', 'Shift', { shiftKey: true })), 'browser')
  assert.equal(other(key('Quote', 'Dead')), 'text')
  assert.equal(other(key('KeyG', 'g', { keyCode: 229 })), 'text')
})

// The order in which each browser gives the events of "안녕", a space, "확인" and Enter.
const browsers = {
  Chrome(f, word, end) {
    f.input.keydown(key('KeyD', 'ㅇ', { keyCode: 229 }))
    f.input.compositionstart({})
    f.input.compositionupdate({ data: word.slice(0, 1) })
    f.input.input({ inputType: 'insertCompositionText', data: word.slice(0, 1), isComposing: true })
    f.input.compositionupdate({ data: word })
    f.input.input({ inputType: 'insertCompositionText', data: word, isComposing: true })
    const e = key(end.code, end.key, { keyCode: 229, isComposing: true, ...end.fields })
    f.input.keydown(e)
    f.input.compositionend({ data: word })
    if (!e.prevented && end.input) f.input.input(end.input)
    f.input.keyup(key(end.code, end.key, end.fields))
  },
  // Chrome on some systems gives the key once more after the end of the composition.
  'Chrome, with the key again'(f, word, end) {
    browsers.Chrome({ ...f, input: { ...f.input, keyup() {} } }, word, end)
    if (end.input) return f.input.keyup(key(end.code, end.key, end.fields))
    const again = key(end.code, end.key, end.fields)
    f.input.keydown(again)
    f.input.keyup(key(end.code, end.key, end.fields))
  },
  Safari(f, word, end) {
    f.input.compositionstart({})
    f.input.compositionupdate({ data: word.slice(0, 1) })
    f.input.input({ inputType: 'insertCompositionText', data: word.slice(0, 1), isComposing: true })
    f.input.keydown(key('KeyD', 'ㅇ', { keyCode: 229, isComposing: true }))
    f.input.compositionupdate({ data: word })
    f.input.input({ inputType: 'insertCompositionText', data: word, isComposing: true })
    // Safari ends the composition before the key that ends it, and then types it again.
    f.input.compositionend({ data: word })
    f.input.input({ inputType: 'insertText', data: word })
    const e = key(end.code, end.key, { keyCode: 229, ...end.fields })
    f.input.keydown(e)
    if (!e.prevented && end.input) f.input.input(end.input)
    f.input.keyup(key(end.code, end.key, end.fields))
  },
  Firefox(f, word, end) {
    f.input.keydown(key('KeyD', 'Process', { keyCode: 229 }))
    f.input.compositionstart({})
    f.input.compositionupdate({ data: word.slice(0, 1) })
    f.input.input({ inputType: 'insertCompositionText', data: word.slice(0, 1), isComposing: true })
    f.input.compositionupdate({ data: word })
    f.input.input({ inputType: 'insertCompositionText', data: word, isComposing: true })
    f.input.keydown(key(end.code, end.key, { keyCode: 229, isComposing: true, ...end.fields }))
    f.input.compositionend({ data: word })
    // Firefox tells the end of the composition once more, as input that no longer composes.
    f.input.input({ inputType: 'insertCompositionText', data: word, isComposing: false })
    if (end.input) f.input.input(end.input)
    f.input.keyup(key(end.code, end.key, end.fields))
  },
}

for (const [name, type] of Object.entries(browsers)) {
  test('Korean text goes out once in ' + name, () => {
    const f = field()
    const space = { code: 'Space', key: ' ', input: { inputType: 'insertText', data: ' ' } }
    const enter = { code: 'Enter', key: 'Enter', input: { inputType: 'insertLineBreak', data: null } }
    type(f, '안녕', space)
    type(f, '확인', enter)
    const typed = f.sent.map(e => e.type === 'text' ? e.text : e.type === 'key' && e.name === 'Enter' ? '\n' : '?').join('')
    assert.equal(typed, '안녕 확인\n')
    assert.ok(f.hooks.preedit.includes('안녕'))
    assert.equal(f.hooks.preedit.at(-1), '')
  })

  test('a key that ends a Korean composition goes out after it in ' + name, () => {
    for (const [end, sent] of [
      [{ code: 'Escape', key: 'Escape' }, { type: 'key', name: 'Escape' }],
      [{ code: 'ArrowLeft', key: 'ArrowLeft' }, { type: 'key', name: 'ArrowLeft' }],
      [{ code: 'Tab', key: 'Tab' }, { type: 'key', name: 'Tab' }],
      [{ code: 'KeyC', key: 'ㅊ', fields: { ctrlKey: true } }, { type: 'key', char: 'c', ctrl: true }],
    ]) {
      const f = field()
      type(f, '안녕', end)
      const keys = f.sent.map(e => e.type === 'text' ? e.text : { type: e.type, name: e.name, char: e.char, ctrl: e.ctrl || undefined })
      assert.deepEqual(plain(keys), ['안녕', plain(sent)], end.code)
    }
  })

  test('the leave key in a Korean composition leaves once in ' + name, () => {
    for (const [mac, end] of [
      [true, { code: 'Escape', key: 'Escape', fields: { ctrlKey: true, shiftKey: true } }],
      [false, { code: 'F6', key: 'F6', fields: { shiftKey: true } }],
    ]) {
      const f = field(mac)
      type(f, '안녕', end)
      assert.deepEqual(f.sent, [{ type: 'text', text: '안녕' }], end.code)
      assert.equal(f.hooks.left, 1, end.code)
    }
  })
}

test('a key that cancels a Japanese composition stays there', () => {
  const f = field()
  f.input.compositionstart({})
  f.input.compositionupdate({ data: 'か' })
  f.input.keydown(key('Escape', 'Escape', { keyCode: 229, isComposing: true }))
  f.input.compositionend({ data: '' })
  f.input.keyup(key('Escape', 'Escape'))
  // An arrow moves inside the composition, which goes on.
  f.input.compositionstart({})
  f.input.compositionupdate({ data: 'かな' })
  f.input.keydown(key('ArrowLeft', 'ArrowLeft', { keyCode: 229, isComposing: true }))
  f.input.keyup(key('ArrowLeft', 'ArrowLeft'))
  assert.deepEqual(f.sent, [])
})

test('a composition shows the end of the history first', () => {
  const f = field()
  f.input.compositionstart({})
  assert.equal(f.hooks.ended, 1)
})

test('a terminal that opens late takes the keys only from where nothing else has them', () => {
  const body = { getAttribute: () => null }
  const inside = { getAttribute: () => null }
  const node = { contains: n => n === inside }
  const tab = { getAttribute: name => name === 'role' ? 'tab' : null }
  const search = { getAttribute: () => null }
  assert.deepEqual([null, body, inside, tab, search].map(a => mayFocus(a, body, node)), [true, true, true, true, false])
  // A click on a tab gives the keys to the terminal; arrows on the tabs keep them there.
  const tabBy = visible => ({ getAttribute: name => name === 'role' ? 'tab' : null, matches: q => q === ':focus-visible' && visible })
  assert.deepEqual([tabBy(false), tabBy(true), search, null].map(tabFocus), [true, false, true, true])
})

test('a key in a composition stays in the composition', () => {
  const f = field()
  f.input.compositionstart({})
  f.input.compositionupdate({ data: '가' })
  f.input.keydown(key('Backspace', 'Backspace', { isComposing: true, keyCode: 229 }))
  f.input.compositionupdate({ data: 'ㄱ' })
  f.input.keydown(key('Backspace', 'Backspace', { isComposing: true, keyCode: 229 }))
  f.input.compositionend({ data: '' })
  assert.deepEqual(f.sent, [])
  f.input.keydown(key('Backspace', 'Backspace'))
  assert.deepEqual(f.sent.map(e => e.name), ['Backspace'])
})

test('a paste goes out whole up to its limit, a copy gives the selection', () => {
  const f = field(false)
  const pasted = { clipboardData: { getData: () => 'echo 1\necho 2' }, preventDefault() {} }
  f.input.paste(pasted)
  f.input.paste({ clipboardData: { getData: () => 'x'.repeat(1024 * 1024 + 1) }, preventDefault() {} })
  assert.deepEqual(f.sent, [{ type: 'paste', text: 'echo 1\necho 2' }])
  assert.equal(f.hooks.long, 1)
  const data = {}
  let prevented = false
  const copy = { clipboardData: { setData: (kind, value) => { data[kind] = value } }, preventDefault() { prevented = true } }
  f.input.copy(copy)
  assert.equal(prevented, false)
  f.hooks.selected = 'ls -la'
  f.input.copy(copy)
  assert.equal(data['text/plain'], 'ls -la')
  f.input.keydown(key('KeyC', 'C', { ctrlKey: true, shiftKey: true }))
  f.input.keydown(key('F6', 'F6', { shiftKey: true }))
  assert.deepEqual([f.hooks.copied, f.hooks.left], [1, 1])
  assert.equal(f.sent.length, 1)
})

test('Ctrl takes the letter of the layout, and the key position only for other scripts', () => {
  const char = (code, name, fields = {}) => route(key(code, name, { ctrlKey: true, ...fields }), false).char
  assert.equal(char('KeyZ', 'w'), 'w', 'AZERTY Ctrl+W')
  assert.equal(char('KeyW', 'z'), 'z', 'AZERTY Ctrl+Z')
  assert.equal(char('KeyQ', 'a'), 'a', 'AZERTY Ctrl+A')
  assert.equal(char('KeyZ', 'y'), 'y', 'QWERTZ Ctrl+Y')
  assert.equal(char('KeyY', 'z'), 'z', 'QWERTZ Ctrl+Z')
  assert.equal(char('KeyI', 'c'), 'c', 'Dvorak Ctrl+C')
  assert.equal(char('KeyH', 'd'), 'd', 'Dvorak Ctrl+D')
  assert.equal(char('KeyC', 'ㅊ'), 'c', 'Korean Ctrl+ㅊ')
  assert.equal(char('KeyC', 'с'), 'c', 'Russian Ctrl+С')
  assert.equal(char('Digit2', 'é'), '2', 'AZERTY Ctrl+2')
  assert.equal(route(key('KeyI', 'C', { ctrlKey: true, shiftKey: true }), false), 'copy', 'Dvorak Ctrl+Shift+C')
  assert.equal(route(key('KeyZ', 'W', { ctrlKey: true, shiftKey: true }), false), 'browser', 'AZERTY Ctrl+Shift+W')
  assert.equal(route(key('KeyI', 'c', { metaKey: true }), true), 'copy', 'Dvorak ⌘C')
})

test('a key for the program stops there, and the browser keeps its own', () => {
  const f = field(true)
  const stopped = []
  for (const [code, name, fields] of [
    ['KeyK', 'k', { ctrlKey: true }], ['KeyB', 'b', { ctrlKey: true }], ['KeyJ', 'j', { ctrlKey: true }],
    ['Escape', 'Escape', {}], ['Escape', 'Escape', { ctrlKey: true, shiftKey: true }],
    ['KeyC', 'c', { metaKey: true }], ['KeyK', 'k', { metaKey: true }], ['KeyA', 'a', {}],
  ]) {
    const e = key(code, name, fields)
    f.input.keydown(e)
    stopped.push(e.stopped)
  }
  assert.deepEqual(stopped, [true, true, true, true, true, true, false, false])
})

test('a sandbox that turns on shows its line only, without a second button', () => {
  assert.equal(emptyButton({ running: false, terminals: { waiting: true } }), null)
  assert.equal(emptyButton({ running: false, opening: true }), null)
  assert.equal(emptyButton({ running: false, off: true }), 'ON_AND_TERMINAL')
  assert.equal(emptyButton({ running: true }), 'TERMINAL')
})

test('the same letter typed again after a composition goes out again', () => {
  // A Chinese input method in Chrome: l, Shift to Latin letters, l.
  const f = field()
  f.input.keydown(key('KeyL', 'l', { keyCode: 229 }))
  f.input.compositionstart({})
  f.input.compositionupdate({ data: 'l' })
  f.input.input({ inputType: 'insertCompositionText', data: 'l', isComposing: true })
  f.input.keydown(key('ShiftLeft', 'Shift', { keyCode: 229, isComposing: true, shiftKey: true }))
  f.input.compositionend({ data: 'l' })
  f.input.keyup(key('ShiftLeft', 'Shift'))
  f.input.keydown(key('KeyL', 'l', { keyCode: 76 }))
  f.input.input({ inputType: 'insertText', data: 'l' })
  assert.deepEqual(f.sent.map(e => e.text), ['l', 'l'])
})
