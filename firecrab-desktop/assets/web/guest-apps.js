import { meter } from './meter.js'
import { act, attr, button, element, input, menuButton, rows, state, text, visible, words } from './app.js'
import { busy, cancelCheck, checkingPackages, events, info, issue, rowIssue, size, t, task, unavailable } from './guest-actions.js'
import { glyph } from './icons.js'
import { touching } from './ai.js'

function launcher() {
  return t({ macos: 'apps.launchpad', windows: 'apps.start_menu', linux: 'apps.desktop_menu' }[state.inside.system])
}

export function where() {
  return t({ macos: 'apps.system_mac', windows: 'apps.system_windows', linux: 'apps.system_linux' }[state.inside.system])
}

function fallback(item) {
  return glyph(words.programs[item.logo] ?? words.programs.window, 28)
}

export function appIcon(placeholder = fallback) {
  const box = element('span', 'guest-icon')
  let old
  box.update = item => {
    const key = item.icon || item.logo || item.package || item.id || item.name
    if (old === key) return
    old = key
    if (!/^\/icon\/[\w-]{22}$/.test(item.icon)) return box.replaceChildren(placeholder(item))
    const image = new Image()
    image.alt = ''
    image.addEventListener('error', () => image.replaceWith(placeholder(item)))
    image.src = item.icon
    box.replaceChildren(image)
  }
  return box
}

function program(vm) {
  const image = appIcon()
  image.classList.add('row-icon')
  const name = element('span', 'row-name')
  const version = element('span', 'row-detail')
  const line = element('span')
  const bar = meter()
  const status = element('span', 'row-state', line, bar)
  const error = rowIssue(vm, status, appError)
  const node = element('div', 'guest-app list-row with-picture', image, name, version, status, error.show)
  const render = (item, label, detail, state, progress, failure) => {
    image.update(item)
    text(name, label)
    text(version, detail || '')
    info(line, state || '')
    bar.update(progress)
    error.update(failure)
    if (!error.more.parentNode) node.append(error.more)
  }
  return { node, name, status, render }
}

function install(vm) {
  const { node, name, render } = program(vm)
  let item
  const add = button(t('guest.install'), (_, node, clicks) => {
    if (checkingPackages(busy(vm, 'app:' + (item.key ?? item.package)))) return cancelCheck()
    if (item.added) {
      if (item.desktop && clicks < 2) task(vm, { kind: 'launch', name: item.desktop })
      return
    }
    if (clicks < 2) task(vm, item.key ? { kind: 'shelf', key: item.key } : { kind: 'install', name: item.package })
  }, 'button')
  add.classList.add('row-action')
  node.append(add)
  node.update = value => {
    item = value
    const note = item.snap ? t('apps_snap') : item.hasWindow === false ? t('apps_no_window') : ''
    const progress = busy(vm, 'app:' + (item.key ?? item.package))
    const status = item.added ? t('apps.installed') : progress?.text || note
    const failed = events(vm).find(e => e.type === 'failed' && e.busyName === 'app:' + (item.key ?? item.package))
    render(item, item.name, item.about, status, progress?.install, failed)
    name.title = [item.name, item.about, note, size(item.bytes)].filter(Boolean).join('\n')
    const cancel = checkingPackages(progress)
    add.disabled = !cancel && Boolean(item.snap || progress || (item.added && !item.desktop))
    visible(add, cancel || (!progress && (!item.added || item.desktop)))
    text(add, cancel ? t('word.cancel') : item.added ? t('word.open') : t('guest.install'))
  }
  return node
}

function addApps(vm) {
  const list = element('div', 'guest-cards list-rows')
  const entry = input('')
  entry.placeholder = t('apps.find')
  attr(entry, 'aria-label', entry.placeholder)
  const message = element('p', 'guest-muted')
  const node = element('div', 'guest-add', entry, message, list)
  let data, found, reading = false, timer

  async function search() {
    const name = entry.value.trim()
    if (!name || reading || !node.isConnected) return
    reading = true
    const answer = await task(vm, { kind: 'find', name }, event => {
      reading = false
      if (!node.isConnected) return
      if (name !== entry.value.trim()) return search()
      found = event.rows ?? []
      show()
    })
    if (reading && name === entry.value.trim() && answer?.preview?.length) {
      found = answer.preview
      show()
    }
    if (!answer) {
      reading = false
      found = []
      show()
    }
  }
  entry.addEventListener('input', () => {
    clearTimeout(timer)
    found = null
    show()
    timer = setTimeout(search, 260)
  })
  function show() {
    const packages = new Map(data.apps.rows.map(a => [a.package, a]))
    const search = entry.value.trim()
    const items = (search ? found ?? [] : data.shelf).flatMap(item => {
      const app = packages.get(item.package)
      const logo = item.logo ?? (item.key && data.shelf.find(choice => choice.key === item.key)?.logo)
      if (data.added.includes(item.package)) {
        return [{ ...item, logo, added: true, desktop: app?.id, icon: app?.icon }]
      }
      return app ? [] : [{ ...item, logo }]
    })
    visible(message, search && !items.length)
    text(message, found ? t('apps.not_found') : words.LOADING)
    rows(list, items, item => item.package, () => install(vm))
  }
  node.update = snapshot => {
    data = snapshot
    show()
  }
  return node
}

export function appError(vm, item) {
  const node = issue(vm, item)
  const sandbox = state.vms.find(v => v.id === vm)
  if (item.tools || item.action || item.text === t('apps.repair_needed')) {
    const help = unavailable(sandbox, item)
    help.append(node.lastChild)
    return help
  }
  if (sandbox?.can.terminal) {
    node.append(button(words.TERMINAL, (_, control) => act('terminal', { vm }, control), 'button'))
  }
  return node
}

function appRow(vm) {
  let item
  const { node, name, status, render } = program(vm)
  const launch = button(t('word.open'), (_, control, clicks) => {
    if (clicks < 2) task(vm, { kind: 'launch', name: item.id })
  }, 'button row-action')
  const action = kind => task(vm, { kind, name: item.id })
  const pin = () => task(vm, { kind: 'launcher', name: item.id, put: !item.inLauncher })
  const menu = menuButton(false, () => [
    ...item.terminal ? [{ id: 'launchWindow', label: t('apps.open_window'),
      disabled: Boolean(busy(vm, 'app:' + item.id)), run: () => action('launchWindow') }] : [],
    { id: 'launcher', label: launcher(), checked: item.inLauncher, run: pin },
    { id: 'close', label: words.TURN_OFF, disabled: !item.runs, run: () => action('close') },
    { id: 'upgrade', label: t('command.update.name'), disabled: !item.package || !item.update,
      run: () => task(vm, { kind: 'upgrade', name: item.package }) },
    { id: 'uninstall', label: t('guest.uninstall'), disabled: !item.package, separate: true,
      run: () => task(vm, { kind: 'uninstall', name: item.package }) },
  ])
  menu.classList.add('row-end')
  name.addEventListener('click', () => launch.click())
  node.append(launch, menu)
  node.update = value => {
    item = value
    const verb = item.runs && !item.terminal ? t('apps.window') : t('word.open')
    const opening = busy(vm, 'app:' + item.id)
    const progress = item.package && busy(vm, 'app:' + item.package)?.install
    const taskLabel = touching(vm, 'App', item.id)
    const failed = events(vm).find(e => e.type === 'failed' &&
      (e.busyName === 'app:' + item.id || (item.package && e.busyName === 'app:' + item.package)))
    const since = item.runs?.since ? new Date(item.runs.since * 1000)
      .toLocaleTimeString(words.lang, { hour: '2-digit', minute: '2-digit' }) : ''
    const working = progress || opening || taskLabel
    const state = progress?.text || taskLabel || (opening?.account ? opening.text : opening ? t('apps.opening') : '')
    render(item, item.name, item.version, state, progress, failed)
    name.title = [item.name, item.about, item.package, item.version, item.launcherNote, since,
      size(item.bytes), size(item.runs?.memory), item.update && t('apps.update_available'), where()].filter(Boolean).join('\n')
    node.classList.toggle('agent-touch', Boolean(taskLabel))
    status.classList.toggle('agent-touch-label', Boolean(taskLabel))
    status.classList.toggle('app-running', Boolean(!working && item.runs))
    status.classList.toggle('working', Boolean(working))
    status.classList.toggle('preparing-account', Boolean(opening?.account))
    visible(launch, !opening?.account)
    status.title = state || (item.runs ? t('state.running') : '')
    attr(menu.firstChild, 'aria-label', t('word.more_for', { item: item.name }))
    launch.disabled = Boolean(opening || progress)
    launch.title = [item.name, verb, where()].join(' · ')
    attr(launch, 'aria-label', launch.title)
  }
  return node
}

function upgrade(vm) {
  const { node, name, render } = program(vm)
  let target
  const update = button(t('command.update.name'), () => {
    if (checkingPackages(busy(vm, 'app:' + target))) return cancelCheck()
    task(vm, { kind: 'upgrade', name: target })
  }, 'button row-action')
  node.classList.add('with-detail')
  node.append(update)
  node.update = item => {
    target = item.name
    const app = state.inside.vms[vm].apps.rows?.find(row => row.package === target)
    const job = busy(vm, 'app:' + target)
    const progress = job?.install
    const failed = events(vm).find(e => e.type === 'failed' && e.busyName === 'app:' + target)
    render(app ?? { ...item, logo: 'box' }, item.title, item.versions, job?.text, progress, failed)
    name.title = [item.title, item.versions, item.bytes != null && t('containers.download', { size: size(item.bytes) })].filter(Boolean).join('\n')
    text(update, checkingPackages(job) ? t('word.cancel') : t('command.update.name'))
    update.disabled = !checkingPackages(job) && Boolean(job || busy(vm, 'app:@packages'))
  }
  return node
}

export function programs(vm, tab, context) {
  const node = element('div', 'guest-programs')
  const sandbox = tab === 'apps'
  const updates = tab === 'updates'
  const empty = element('div', 'guest-empty')
  const list = element('div', 'list-rows')
  if (tab === 'add') {
    const add = addApps(vm)
    node.append(add)
    node.update = (sandbox, data) => add.update(data)
    return node
  }
  const key = updates ? 'apps.no_updates' : tab === 'running' ? 'apps.none_running' : 'apps.empty'
  empty.append(element('p', '', t(key)))
  if (sandbox) {
    empty.append(button(t('apps.add'), () => context.addApps(vm), 'button'))
  }
  node.append(empty, list)
  node.update = (sandbox, data) => {
    let items = updates ? data.updates.rows : data.apps.rows
    if (tab === 'running') items = items.filter(item => item.runs)
    visible(empty, !items.length)
    rows(list, items, row => updates ? row.name : row.id, () => updates ? upgrade(vm) : appRow(vm))
  }
  return node
}
