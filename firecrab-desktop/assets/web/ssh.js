import { act, attr, button, copy, copyButton, dialog, element, enabled, films, icon, iconButton, mark, menuButton, rows, state, text, visible, words } from './app.js'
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

function keyRow(id) {
  const name = element('bdi')
  const kind = stateCell()
  let key
  const toggle = button('', () => send(key.action.op, id), 'row-switch row-end')
  attr(toggle, 'role', 'switch')
  toggle.title = label('private')
  const node = element('div', 'list-row', element('span', 'row-icon', icon('key', 18)), element('span', 'row-title', name), kind, toggle, kind.more)
  node.update = value => {
    key = value
    text(name, key.name)
    name.title = [key.name, key.detail, key.fingerprint].filter(Boolean).join('\n')
    attr(toggle, 'aria-checked', key.on)
    attr(toggle, 'aria-label', key.name + ' · ' + toggle.title)
    enabled(toggle, key.usable && !state.ssh.busy)
    status(kind, id, key.error !== label('config') && key.error, key.kind)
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
  const badge = element('span', 'row-icon')
  const name = element('bdi')
  const suffix = element('small', '', '.firecrab')
  const command = copyButton(label('copy_command'), () => vm.command)
  const address = element('span', 'ssh-alias', name, suffix)
  address.dir = 'ltr'
  const host = element('div', 'row-title ssh-name', address, command)
  const account = stateCell()
  const notice = element('p', 'ssh-note')
  attr(notice, 'role', 'status')
  const make = button(label('make'), () => send('make', id), 'button row-action')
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
    { id: 'check', label: label(vm.connected ? 'again' : 'check'), run: () => send('check', id) },
    { id: 'copy', label: label('copy_public'), run: () => copy(vm.public) },
    { id: 'remove', label: label('remove'), run: byKey => remove(vm, byKey) },
  ] : [])
  menu.classList.add('row-end')
  const node = element('div', 'list-row with-picture', badge, host, account, make, add, menu, notice, account.more)
  node.update = value => {
    if (vm?.public !== value.public || value.connected || !value.running) note(notice, '')
    vm = value
    const sandbox = state.vms.find(row => row.id === id)
    if (sandbox) mark(badge, sandbox, 28)
    text(name, vm.name)
    name.title = vm.name
    visible(command, vm.running && vm.command)
    visible(suffix, vm.running && vm.command)
    command.title = [label('copy_command'), vm.command, label('vscode')].join('\n')
    node.classList.toggle('ssh-off', !vm.running)
    visible(account, vm.running)
    status(account, id, vm.error, vm.public ? vm.account || label('unchecked') : '',
      vm.connected ? vm.status + '\n' + label('git') : vm.public ? label('check') : '',
      vm.connected ? 'ssh-connected' : vm.public ? 'ssh-unchecked' : '')
    visible(make, vm.running && !vm.public)
    visible(menu, vm.running && vm.public)
    visible(add, vm.running && vm.public && !vm.connected)
    for (const control of [make, add, menu.firstChild]) enabled(control, !state.ssh.busy)
  }
  return node
}

export function sshPage() {
  const title = element('h1', '', label('title'))
  const film = element('div', 'ai-scene')
  const create = iconButton('plus', label('new'), () => send('new'))
  const head = element('div', 'ssh-head', title)
  const trigger = playButton(head)
  head.append(create)
  const empty = element('p', 'ssh-note', label('empty'))
  const keys = element('div', 'ssh-rows')
  const error = element('p', 'ssh-error')
  const notice = element('p', 'ssh-note')
  attr(notice, 'role', 'status')
  const config = element('div', 'ssh-config', element('code', '', state.ssh.config), copyButton(words.COPY, () => state.ssh.config))
  const git = element('span', 'row-state', 'GitHub')
  git.title = label('warning')
  const header = element('h2', 'list-row', element('span', 'row-title', words.text['scene.all.sandbox']), git)
  const boxes = element('div', 'ssh-sandboxes')
  const none = element('p', 'ssh-note', words.text['plan.vm logs.none'])
  const node = element('section', 'list-rows', head, film, empty, keys, error, config, notice, header, boxes, none)
  let played, stop
  function update() {
    if (films && played !== films) {
      stop?.()
      film.replaceChildren()
      stop = illustration('guide/ssh', film, undefined, trigger)
      played = films
    }
    const data = state.ssh
    rows(keys, data.keys, k => k.id, keyRow)
    visible(empty, !data.keys.length && !data.busy)
    enabled(create, !data.busy)
    create.classList.toggle('ssh-progress', data.busy?.id === 'new')
    const issue = data.error || data.keys.find(key => key.error === label('config'))?.error
    note(error, issue)
    visible(config, issue === label('config'))
    note(notice, data.notice)
    rows(boxes, data.vms, v => v.id, githubRow)
    visible(none, !data.vms.length)
  }
  return { node, update, dispose: () => stop?.() }
}
