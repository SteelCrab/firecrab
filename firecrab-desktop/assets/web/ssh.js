import { act, attr, button, copy, copyButton, dialog, element, enabled, films, icon, mark, menuButton, rows, state, text, visible, words } from './app.js'
import { illustration } from './ai.js'
import { playButton } from './scenes.js'

const send = (op, target) => act('ssh', { task: { op, target } })
const label = key => words.text['ssh.' + key]

function note(node, value) {
  visible(node, value)
  text(node, value || '')
}

function status(node, id, error, word, title = '', cls = '') {
  const pending = state.ssh.busy?.id === id
  const message = !pending && error || ''
  if (message !== node.reason) {
    node.reason = message
    node.more.hidden = true
    text(node.more, message)
  }
  node.disabled = !message
  if (message) attr(node, 'aria-expanded', !node.more.hidden)
  else node.removeAttribute('aria-expanded')
  node.className = 'row-state ' + (pending ? 'ssh-progress' : error ? 'ssh-error' : cls)
  node.title = pending ? state.ssh.busy.word : error || title
  text(node, pending ? state.ssh.busy.word : error ? words.text['cell.failed'] : word)
}

function stateCell() {
  const node = button('', () => {
    node.more.hidden = !node.more.hidden
    attr(node, 'aria-expanded', !node.more.hidden)
  }, 'row-state')
  node.more = element('p', 'ssh-error ssh-note')
  return node
}

const t = key => words.text[key]
const task = target => send('edit', target)

function inputField(value, title, type = 'text') {
  const node = element('input')
  node.type = type
  node.value = value
  node.autocomplete = type === 'password' ? 'new-password' : 'off'
  node.spellcheck = false
  attr(node, 'aria-label', title)
  return node
}

function scope(key, byKey) {
  const all = inputField('', label('future'), 'checkbox')
  all.checked = key.sandboxes == null
  const line = element('label', '', all, label('future'))
  const list = element('div', 'ssh-choices')
  const selected = new Set(key.sandboxes ?? [])
  let refresh
  for (const vm of state.ssh.vms) {
    const badge = element('span', 'row-icon')
    const sandbox = state.vms.find(v => v.id === vm.id)
    if (sandbox) mark(badge, sandbox, 22)
    const tick = inputField('', vm.name, 'checkbox')
    tick.checked = selected.has(vm.id)
    tick.onchange = () => {
      all.checked = false
      if (tick.checked) selected.add(vm.id)
      else selected.delete(vm.id)
      refresh()
    }
    list.append(element('label', '', tick, badge, element('bdi', '', vm.name)))
  }
  all.onchange = () => {
    if (all.checked) {
      selected.clear()
      for (const tick of list.querySelectorAll('input')) tick.checked = false
    }
    refresh()
  }
  refresh = dialog(byKey, 'ssh-scope', label('scope'), [line, list], t('edit.save'), node => {
    node.close()
    task({ mode: 'scope', target: key.id, all: all.checked, sandboxes: [...selected] })
  }, ok => {
    enabled(ok, all.checked || selected.size > 0)
    return state.ssh.keys.some(k => k.id === key.id)
  })
}

function newKeyFile(value) {
  const name = value.trim().replace(/\s+/g, '-').replace(/[\\/:*?"<>|]/g, '-').replace(/\$\{/g, '-{').replace(/\.+$/, '-')
  const device = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(name.split('.')[0])
  const reserved = /^(config(\.d)?|known_hosts(2|\.old)?|authorized_keys2?|authorized_principals|environment|rc)$/i.test(name)
  const file = device && name.includes('.') ? '-' + name : name
  return reserved || /\.pub$/i.test(name) || (device && file === name) ? file + '-2' : file
}

function editor(local, head) {
  let current, pending
  function close() {
    if (!current) return
    current.stop()
    current = pending = undefined
    head.classList.add('strong')
  }
  function submit(change, done = close) {
    const revision = state.ssh.revision
    pending = { revision, done }
    const sent = pending
    task(change).then(result => {
      if (result === false && pending === sent) {
        pending = undefined
        current?.error(words.changed)
      }
    })
    if (change.passphrase) change.passphrase = ''
  }
  function rename(node, value, mode, target) {
    close()
    const field = inputField(value, label('rename'))
    field.className = 'ssh-rename'
    node.hidden = true
    node.after(field)
    current = { stop() { field.remove(); node.hidden = false }, error(msg) { field.title = msg; field.focus() } }
    field.onkeydown = event => {
      if (event.isComposing) return
      if (event.key === 'Escape') close()
      if (event.key === 'Enter' && !pending) {
        const name = field.value.trim()
        if (!name || [...name].length > 60) {
          field.setCustomValidity(label('name_error'))
          field.reportValidity()
        } else submit({ mode, target, name })
      }
    }
    field.oninput = () => field.setCustomValidity('')
    field.focus()
    field.select()
  }
  function open(mode, vm, container = local) {
    close()
    const creating = mode === 'create' || mode === 'generate'
    const file = mode === 'import' || mode === 'inspect'
    const title = label(creating ? 'new' : file ? 'import' : 'paste_key')
    const form = element('div', 'ssh-form')
    const heading = element('h3', '', vm ? vm.name + ' · ' + title : title)
    form.append(heading)
    function row(word, node) {
      const line = element('label', '', element('span', '', t(word)), node)
      form.append(line)
      return line
    }
    const name = inputField(vm?.name ?? '', t('field.name'))
    row('field.name', name)
    const path = inputField('~/.ssh/', t('scene.ctl.file'))
    const line = inputField('', label('public'))
    const phrase = inputField('', label('pass'), 'password')
    const repeat = inputField('', label('repeat'), 'password')
    const place = element('code')
    let again, rsa = false
    if (creating) {
      const types = element('span', 'ssh-types')
      for (const choice of ['Ed25519', 'RSA 4096']) {
        const option = button(choice, () => {
          rsa = choice !== 'Ed25519'
          for (const item of types.children) attr(item, 'aria-pressed', item === option)
        })
        attr(option, 'aria-pressed', choice === 'Ed25519')
        types.append(option)
      }
      row('ssh.type', types)
      phrase.placeholder = label('optional')
      row('ssh.pass', phrase)
      again = row('ssh.repeat', repeat)
      row('ssh.where', place)
    } else if (file) {
      const paths = element('datalist')
      paths.id = 'ssh-files'
      path.setAttribute('list', paths.id)
      row('scene.ctl.file', path)
      form.append(paths)
      async function complete() {
        const value = path.value
        const result = await act('folders', { path: value, keys: true })
        if (path.isConnected && path.value === value && result?.names) {
          paths.replaceChildren(...result.names.map(name => new Option(name, name)))
        }
      }
      path.addEventListener('input', complete)
      path.addEventListener('focus', complete)
      if (mode === 'import') path.onchange = () => {
        const file = path.value
        if (pending || name.value || !file || /[\\/]$/.test(file) || file === '-') return
        submit({ mode: 'suggest', file }, () => {
          if (path.value === file && !name.value) name.value = state.ssh.suggested || ''
          update()
        })
      }
    } else {
      line.placeholder = 'ssh-ed25519 AAAA…'
      line.title = label('agent')
      row('ssh.public', line)
      line.addEventListener('paste', e => {
        const value = e.clipboardData?.getData('text/plain')?.trim()
        if (value && (/[\r\n]/.test(value) || value.includes('PRIVATE KEY'))) {
          e.preventDefault()
          error(label('invalid'), line)
        }
      })
    }
    const reason = element('p', 'ssh-error')
    attr(reason, 'role', 'alert')
    const cancel = button(words.CANCEL, close, 'button')
    const save = button(t(creating ? 'sandbox.create' : vm ? 'guide.next' : 'ai.add'), start, 'button strong')
    form.append(reason, element('footer', '', cancel, save))
    function error(message, field = file ? path : name) {
      note(reason, message)
      field.focus()
    }
    function update() {
      note(reason, '')
      if (creating) {
        visible(again, !!phrase.value)
        if (!phrase.value) repeat.value = ''
        text(place, vm?.name || '~/.ssh/' + (newKeyFile(name.value) || '…'))
        if (repeat.value && phrase.value !== repeat.value) note(reason, label('mismatch'))
      }
      enabled(save, !state.ssh.busy && !pending && (mode === 'import' || !!name.value.trim()) &&
        (!file || !!path.value.trim()) && (mode !== 'paste' || !!line.value.trim()) && phrase.value === repeat.value)
    }
    function replace(change) {
      if (!vm?.public) return submit(change)
      dialog(true, 'ssh-confirm', label('replace_title').replace('{name}', vm.name), [], t('word.change'), node => {
        node.close()
        submit({ ...change, replace: true })
      }, () => state.ssh.vms.some(v => v.id === vm.id && v.running && v.public === vm.public))
    }
    function start() {
      if (pending || save.disabled) return
      const value = name.value.trim()
      if ([...value].length > 60) return error(label('name_error'), name)
      if (!vm && value && state.ssh.keys.some(k => k.name.toLowerCase() === value.toLowerCase() && k.id !== path.value)) {
        if (!file) return error(label('duplicate'), name)
      }
      if (new TextEncoder().encode(phrase.value).length > 1023) return error(label('pass_limit'), phrase)
      if (phrase.value !== repeat.value) return error(label('mismatch'), repeat)
      if (mode === 'paste' && (line.value.includes('PRIVATE KEY') || new TextEncoder().encode(line.value.trim()).length > 16384)) {
        return error(label('invalid'), line)
      }
      const change = { mode, target: vm?.id ?? '', name: value, rsa }
      if (file) change.file = path.value
      if (mode === 'paste') change.public = line.value.trim()
      if (creating) change.passphrase = phrase.value
      if (mode !== 'inspect') return replace(change)
      submit(change, () => {
        const body = [element('p', '', label('copy_warning'))]
        if (state.ssh.inspected) body.push(element('p', '', label('each_time')))
        dialog(true, 'ssh-confirm', label('copy_title').replace('{name}', vm.name), body, words.COPY, node => {
          node.close()
          replace({ ...change, mode: 'connect', confirmed: true })
        }, () => state.ssh.vms.some(v => v.id === vm.id && v.running))
      })
    }
    form.oninput = update
    form.onkeydown = e => {
      if (e.isComposing) return
      if (e.key === 'Escape') close()
      if (e.key === 'Enter' && e.target.matches('input')) start()
    }
    current = {
      stop() { phrase.value = repeat.value = ''; form.remove() },
      error(message) { error(message, message === label('duplicate') ? name : file ? path : mode === 'paste' ? line : name) },
    }
    head.classList.remove('strong')
    container.append(form)
    update()
    ;(file ? path : name).focus()
    form.scrollIntoView({ block: 'nearest' })
  }
  function menu(vm, container) {
    const remote = !!vm
    const entries = [
      { id: 'import', label: label('import'), run: () => open(remote ? 'inspect' : 'import', vm, container) },
      { id: 'new', label: label('new'), separate: !vm, run: () => open(remote ? 'generate' : 'create', vm, container) },
    ]
    if (!vm) entries.splice(1, 0, { id: 'paste', label: label('paste_key'), run: () => open('paste') })
    return entries
  }
  function refresh(data) {
    if (pending && data.revision !== pending.revision && !data.busy) {
      const { done } = pending
      pending = undefined
      if (data.problem) current?.error(data.problem)
      else done()
    }
  }
  return { close, rename, menu, refresh }
}

function keyRow(id, edit) {
  const name = element('bdi')
  const file = element('small')
  const kind = element('span', 'row-detail')
  const scopeCell = stateCell()
  let key, flashed
  const toggle = button('', () => send(key.action.op, id), 'row-switch ssh-toggle')
  attr(toggle, 'role', 'switch')
  const menu = menuButton(false, () => [
    { id: 'rename', label: label('rename'), run: () => edit.rename(name, key.name, 'rename', id) },
    { id: 'copy', label: label('copy_public'), run: () => copy(key.public), disabled: !key.public },
    { id: 'scope', label: label('scope'), run: byKey => scope(key, byKey), disabled: !key.usable },
    { id: 'forget', label: label('forget'), separate: true, run: () => task({ mode: 'forget', target: id }) },
  ])
  menu.classList.add('row-end')
  const title = element('span', 'row-name ssh-name', name, file)
  const node = element('div', 'list-row with-detail', element('span', 'row-icon', icon('key', 18)), title, kind, scopeCell, toggle, menu, scopeCell.more)
  node.update = value => {
    key = value
    text(name, key.name)
    text(file, key.file === key.name ? '' : key.file || (state.ssh.version >= 2 ? label('pasted') : ''))
    text(kind, key.kind)
    title.title = key.tip
    attr(toggle, 'aria-checked', key.on)
    attr(toggle, 'aria-label', key.name)
    enabled(toggle, key.usable && !state.ssh.busy)
    visible(menu, state.ssh.version >= 2)
    enabled(menu.firstChild, !state.ssh.busy)
    status(scopeCell, id, key.error !== label('config') && key.error, key.scope, key.scope)
    if (key.uid && key.uid === state.ssh.created && flashed !== state.ssh.revision) {
      flashed = state.ssh.revision
      node.classList.add('ssh-flash')
      requestAnimationFrame(() => node.scrollIntoView({ block: 'nearest' }))
      setTimeout(() => node.classList.remove('ssh-flash'), 1800)
    }
    if (key.uid !== state.ssh.created) {
      flashed = undefined
      node.classList.remove('ssh-flash')
    }
  }
  return node
}

function remove(vm, byKey) {
  const link = element('a', '', label('settings'))
  link.href = 'https://github.com/settings/keys'
  link.target = '_blank'
  link.rel = 'noopener noreferrer'
  dialog(byKey, 'delete-ssh', label('remove'), [
    element('p', '', label('confirm').replace('{name}', vm.name)), link,
  ], label('remove'), node => {
    node.close()
    send('remove', vm.id)
  }, () => state.ssh.vms.some(item => item.id === vm.id && item.running && item.public === vm.public))
}


function githubRow(id, edit) {
  let vm
  const badge = element('span', 'row-icon')
  const name = element('bdi')
  const suffix = element('small', '', '.firecrab')
  const command = copyButton(label('copy_command'), () => vm.command)
  const address = element('span', 'ssh-alias', name, suffix)
  address.dir = 'ltr'
  const host = element('div', 'row-name ssh-name', address, command)
  const display = element('bdi')
  const detail = element('div', 'row-detail', display)
  const container = element('div', 'ssh-inline')
  const account = stateCell()
  const notice = element('p', 'ssh-note')
  attr(notice, 'role', 'status')
  const make = state.ssh.version >= 2 ? menuButton(false, () => edit.menu(vm, container), label('connect'))
    : button(label('make'), () => send('make', id), 'button')
  make.classList.add('row-action')
  make.title = [label('push'), label('warning')].join('\n')
  const add = button('+ GitHub ↗', async () => {
    const key = vm.public
    const copied = copy(key)
    window.open('https://github.com/settings/ssh/new', '_blank', 'noopener,noreferrer')
    if (await copied && vm.public === key && !vm.connected) note(notice, label('paste'))
  }, 'button row-action')
  add.title = label('add')
  attr(add, 'aria-label', add.title)
  const menu = menuButton(false, () => vm.running && vm.public && !state.ssh.busy ? [
    ...vm.encrypted ? [] : [{ id: 'check', label: label(vm.connected ? 'again' : 'check'), run: () => send('check', id) }],
    { id: 'copy', label: label('copy_public'), run: () => copy(vm.public) },
    ...state.ssh.version < 2 ? [] : [
      { id: 'rename', label: label('rename'), run: () => edit.rename(display, vm.label, 'label', id) },
      ...edit.menu(vm, container).map((entry, i) => ({ ...entry, separate: i === 0, label: label('replace') + ' · ' + entry.label })),
    ],
    { id: 'remove', separate: true, label: label('remove'), run: byKey => remove(vm, byKey) },
  ] : [])
  menu.classList.add('row-end')
  const node = element('div', 'list-row with-detail with-picture', badge, host, detail, account, make, add, menu, notice, account.more, container)
  node.update = value => {
    if (vm?.public !== value.public || value.connected || !value.running) note(notice, '')
    vm = value
    const sandbox = state.vms.find(row => row.id === id)
    if (sandbox) mark(badge, sandbox, 28)
    text(name, vm.name)
    name.title = vm.name
    text(display, vm.running ? vm.label || label('none') : '')
    display.title = display.textContent
    visible(command, vm.running && vm.command)
    visible(suffix, vm.running && vm.command)
    command.title = [label('copy_command'), vm.command, label('vscode')].join('\n')
    node.classList.toggle('ssh-off', !vm.running)
    visible(account, vm.running)
    status(account, id, vm.error, vm.encrypted ? label('encrypted') : vm.public ? vm.account || label('unchecked') : '',
      vm.connected ? vm.status + '\n' + label('git') : vm.encrypted ? vm.status : vm.public ? label('check') : '',
      vm.connected ? 'ssh-connected' : vm.public ? 'ssh-unchecked' : '')
    visible(make, vm.running && !vm.public)
    visible(menu, vm.running && vm.public)
    visible(add, vm.running && vm.public && !vm.connected)
    for (const control of [make.querySelector("button") || make, add, menu.firstChild]) enabled(control, !state.ssh.busy)
  }
  return node
}

export function sshPage() {
  const title = element('h1', '', label('title'))
  const film = element('div', 'ai-scene')
  const create = menuButton(false, () => edit.menu(), '＋ ' + t('ai.add'))
  const local = element('div', 'ssh-inline')
  const edit = editor(local, create.firstChild)
  create.firstChild.classList.add('strong')
  const head = element('div', 'ssh-head', title)
  const trigger = playButton(head)
  head.append(create)
  const empty = element('p', 'ssh-note', label('empty'))
  const keys = element('div', 'ssh-rows')
  const error = element('p', 'ssh-error')
  const notice = element('p', 'ssh-note')
  attr(notice, 'role', 'status')
  const config = element('div', 'ssh-config', element('code', '', state.ssh.config), copyButton(words.COPY, () => state.ssh.config))
  const header = element('h2', '', label('out'))
  header.title = label('warning')
  const purpose = element('p', 'ssh-note')
  const into = element('h2', '', label('into'))
  const push = element('p', 'ssh-note', label('push'))
  const boxes = element('div', 'ssh-sandboxes')
  const none = element('p', 'ssh-note', words.text['plan.vm logs.none'])
  const node = element('section', 'list-rows', head, film, local, into, purpose, empty, keys, error, config, notice, header, push, boxes, none)
  let played, stop
  function update() {
    if (films && played !== films) {
      stop?.()
      film.replaceChildren()
      stop = illustration('guide/ssh', film, undefined, trigger)
      played = films
    }
    const data = state.ssh
    text(purpose, data.intro)
    visible(create, data.version >= 2)
    edit.refresh(data)
    rows(keys, data.keys, k => k.id, id => keyRow(id, edit))
    visible(empty, !data.keys.length && !data.busy)
    enabled(create.firstChild, !data.busy)
    create.classList.toggle('ssh-progress', data.busy?.id === 'new')
    const issue = data.error || data.keys.find(key => key.error === label('config'))?.error
    note(error, issue)
    visible(config, issue === label('config'))
    note(notice, data.notice)
    rows(boxes, data.vms, v => v.id, id => githubRow(id, edit))
    visible(none, !data.vms.length)
  }
  return { node, update, dispose() { edit.close(); stop?.() } }
}
