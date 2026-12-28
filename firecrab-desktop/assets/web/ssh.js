import { act, attr, button, copy, dialog, element, enabled, films, mark, menuButton, rows, state, text, visible, words } from './app.js'
import { illustration } from './ai.js'

const send = (op, target) => act('ssh', { task: { op, target } })
const label = key => words.text['ssh.' + key]

function control(id, node, word) {
  const busy = state.ssh.busy
  const pending = busy?.id === id
  text(node, pending ? busy.word : word)
  attr(node, 'aria-busy', pending)
  enabled(node, !busy)
}

function note(node, value) {
  visible(node, value)
  text(node, value ?? '')
}

function copyButton(read) {
  return button(words.COPY, (_, node) => copy(read(), node), 'button quiet')
}

function keyRow(id) {
  const badge = element('span')
  const name = element('bdi')
  const detail = element('small')
  const entry = element('div', 'ssh-key', name, detail)
  const error = element('p', 'ssh-error')
  let key
  const toggle = button('', () => send(key.action.op, id), 'ssh-switch')
  attr(toggle, 'role', 'switch')
  const progress = element('span', 'ssh-progress')
  const node = element('div', 'ssh-row', entry, progress, toggle, error)
  node.update = value => {
    key = value
    text(name, key.name)
    text(detail, key.detail)
    entry.title = key.fingerprint
    attr(toggle, 'aria-checked', key.on)
    attr(toggle, 'aria-label', key.name)
    enabled(toggle, key.usable && !state.ssh.busy)
    const pending = state.ssh.busy?.id === id
    visible(toggle, !pending)
    note(progress, pending && state.ssh.busy.word || '')
    note(error, key.error)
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

function githubRow(id) {
  let vm
  const name = element('bdi')
  const status = element('small')
  const error = element('p', 'ssh-error')
  const notice = element('p', 'ssh-note')
  attr(notice, 'role', 'status')
  const make = button('', () => send('make', id), 'button strong')
  const publicKey = copyButton(() => vm.public)
  const add = button(label('add'), async () => {
    const key = vm.public
    const copied = copy(key)
    window.open('https://github.com/settings/ssh/new', '_blank', 'noopener,noreferrer')
    if (await copied && vm.public === key && !vm.connected) note(notice, label('paste'))
  }, 'button strong')
  const check = button('', () => send('check', id), 'button')
  const menu = menuButton(false, () => [
    { id: 'copy', label: words.COPY, run: () => copy(vm.public) },
    { id: 'remove', label: label('remove'), run: byKey => remove(vm, byKey) },
  ])
  const buttons = element('div', 'ssh-actions', make, publicKey, add, check, menu)
  const node = element('div', 'ssh-row', element('div', 'ssh-key', element('div', 'ssh-name', badge, name), status), buttons, error, notice)
  node.update = value => {
    if (vm?.public !== value.public || value.connected) note(notice, '')
    vm = value
    const sandbox = state.vms.find(row => row.id === id)
    visible(badge, sandbox)
    if (sandbox) mark(badge, sandbox, 16)
    text(name, vm.name)
    text(status, vm.status)
    status.classList.toggle('ssh-public', Boolean(vm.running && vm.public && !vm.connected))
    status.classList.toggle('ssh-connected', vm.connected && vm.running)
    node.classList.toggle('ssh-off', !vm.running)
    visible(buttons, vm.running)
    visible(make, !vm.public)
    visible(menu, vm.public)
    visible(check, vm.public)
    visible(publicKey, vm.public && !vm.connected)
    visible(add, vm.public && !vm.connected)
    enabled(menu.firstChild, !state.ssh.busy)
    enabled(add, !state.ssh.busy)
    control(id, make, label('make'))
    control(id, check, label(vm.connected ? 'again' : 'check'))
    note(error, vm.error)
  }
  return node
}

export function sshOverview() {
  const command = element('code')
  const node = element('div', 'ssh-command', element('b', '', 'SSH'), command, copyButton(() => command.textContent))
  node.update = vm => {
    const value = state.ssh.vms.find(item => item.id === vm.id)?.command
    visible(node, value)
    text(command, value ?? '')
  }
  return node
}

export function sshPage() {
  const title = element('h1', '', label('title'))
  const film = element('div', 'ai-scene')
  const empty = element('p', 'ssh-note', label('empty'))
  const keys = element('div', 'ssh-rows')
  const create = button('', () => send('new'), 'button')
  const error = element('p', 'ssh-error')
  const notice = element('p', 'ssh-note')
  attr(notice, 'role', 'status')
  const local = element('div', 'ssh-box', empty, keys, element('div', 'ssh-row', create, error))
  let selected
  const pick = element('div', 'ssh-pick')
  const menu = element('select')
  attr(menu, 'aria-label', words.tabs)
  menu.onchange = () => { selected = menu.value; update() }
  const command = element('code')
  const access = element('div', '', element('div', 'ssh-command', pick, menu, command, copyButton(() => command.textContent)),
    element('p', 'ssh-note', label('vscode')))
  const boxes = element('div', 'ssh-box')
  const git = element('p', 'ssh-note', label('git'))
  const warn = element('p', 'ssh-note', label('warning'))
  const none = element('p', 'ssh-note', words.text['plan.vm logs.none'])
  const node = element('section', '', title, film, element('h2', '', label('into')), element('p', 'ssh-note', label('private')),
    local, notice, access, element('h2', '', label('out')), element('p', 'ssh-note', label('push')), boxes, none, git, warn)
  let played, stop
  function update() {
    if (films && played !== films) {
      stop?.()
      film.replaceChildren()
      stop = illustration('guide/ssh', film)
      played = films
    }
    const data = state.ssh
    rows(keys, data.keys, k => k.id, keyRow)
    visible(empty, !data.keys.length && !data.busy)
    control('new', create, label('new'))
    create.classList.toggle('strong', !data.keys.length)
    note(error, data.error)
    note(notice, data.notice)
    const vm = data.vms.find(v => v.id === selected) ?? data.vms[0]
    visible(access, vm?.command)
    if (vm?.command) {
      selected = vm.id
      text(command, vm.command)
      visible(menu, data.vms.length > 4)
      visible(pick, data.vms.length <= 4)
      rows(menu, data.vms, v => v.id, id => {
        const item = element('option')
        item.value = id
        item.update = v => text(item, v.name)
        return item
      })
      menu.value = selected
      rows(pick, data.vms, v => v.id, id => {
        const item = button('', () => { selected = id; update() })
        item.update = v => {
          text(item, v.name)
          item.title = v.name
          attr(item, 'aria-pressed', selected === id)
        }
        return item
      })
    }
    rows(boxes, data.vms, v => v.id, githubRow)
    visible(boxes, data.vms.length)
    visible(none, !data.vms.length)
    visible(git, data.vms.some(v => v.connected))
    visible(warn, data.vms.some(v => v.public))
  }
  return { node, update, dispose: () => stop?.() }
}
