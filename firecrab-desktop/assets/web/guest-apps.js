import { act, attr, button, element, input, menuButton, rows, state, svg, text, visible, words } from './app.js'
import { busy, events, info, issue, meter, size, t, task, toggle, twoLines, unavailable } from './guest-actions.js'
import { touching } from './ai.js'

function launcher() {
  return t({ macos: 'apps.launchpad', windows: 'apps.start_menu', linux: 'apps.desktop_menu' }[state.inside.system])
}

export function where() {
  return t({ macos: 'apps.system_mac', windows: 'apps.system_windows', linux: 'apps.system_linux' }[state.inside.system])
}

// The shelf uses the same Simple Icons marks as the design (CC0).
const marks = {
  gimp: 'M15.496 8.608a2.175 2.385 0 0 0-2.175 2.384 2.175 2.385 0 0 0 2.175 2.385 2.175 2.385 0 0 0 2.175-2.385 2.175 2.385 0 0 0-2.175-2.384zm0 .15a.934.934 0 0 1 .933.935.934.934 0 0 1-.933.934.934.934 0 0 1-.934-.934.934.934 0 0 1 .934-.934zm4.903 9.433a.314.314 0 0 0-.094.014c-.278.08-.642.735-.563 1.013.079.278.356.152.524.245.149.083.196.33.4.329-.033.446.125.903.398 1.231.464.564 1.173.576 1.627.68.453.103.789.38.955.683h-.01c.14.253.413-.965.313-1.81-.199-1.692-1.827-2.294-2.657-1.856-.095-.218-.349-.112-.507-.2-.147-.082-.195-.323-.39-.329zM2.01 8.207a2.938 2.279 78.561 0 0-.296.036 2.938 2.279 78.561 0 0-1.637 3.343 2.938 2.279 78.561 0 0 2.824 2.412 2.938 2.279 78.561 0 0 1.637-3.343A2.938 2.279 78.561 0 0 2.01 8.207zm.02.182a1.24 1.24 89.982 0 1 1.24 1.24 1.24 1.24 89.982 0 1-1.24 1.241 1.24 1.24 89.982 0 1-1.24-1.24 1.24 1.24 89.982 0 1 1.24-1.24zm7.296.619a1.61 1.957 0 0 0-1.61 1.957 1.61 1.957 0 0 0 1.61 1.957 1.61 1.957 0 0 0 1.61-1.957 1.61 1.957 0 0 0-1.61-1.957zm.01.142a.734.734 0 0 1 .733.733.734.734 0 0 1-.733.734.734.734 0 0 1-.734-.734.734.734 0 0 1 .734-.733zm13.785-7.57c-.082.01-.178.056-.278.184-2.255 3.385-5.54 4.902-7.936 5.521a3.513 3.586 0 0 1 3.25 3.576 3.513 3.586 0 0 1-3.513 3.586 3.513 3.586 0 0 1-3.375-2.595 2.676 2.998 0 0 1-2.52 2 2.676 2.998 0 0 1-2.676-2.998 2.676 2.998 0 0 1 2.675-2.999 2.676 2.998 0 0 1 2.517 2.037 3.513 3.586 0 0 1 1.878-2.27c-1.887.246-2.89-.025-4.335-.649-1.024-.56-1.722-1.173-2.48-2.359-.036-.055-.11-.086-.16-.025-.18.241-.97 5.723-.98 6.227-.033 1.632-.706 3.593-2.73 3.661 1.864 3.799 5.919 5.465 10.586 5.397 1.404.01 3.329-.332 5.171-1.243a213.84 213.84 0 0 1-1.568-.996c-1.347.788-2.935 1.09-4.674 1.019-2.217-.09-1.847-.732-1.36-.667 3.574.506 5.82-.624 7.315-2.547a34.596 34.596 0 0 1-.556-.377c-.164-.114.032-.291.385-.304h.04c.205-.002.458.056.722.206.757.433.783.965.535 1.081-.08.037-.263-.048-.439-.151-.255.329-.53.622-.818.887h.01c.668.29 1.568.684 2.005.89a9.634 9.634 0 0 0 3.017-3.574c2.18-4.449.652-12.176.614-12.29-.039-.112-.15-.211-.242-.226h-.076z',
  inkscape: 'M7.666 14.871c.237.147 3.818.875 4.693 1.02.303.064.088.376-.33.587-.943.251-5.517-1.607-4.363-1.607zm5.647-13.264l3.505 3.56c.333.34.328.998.142 1.187l-1.74-1.392-.342 2.061-1.455-.767-2.328 1.47-.771-3.1L9.073 6.79H7.16c-.78 0-.871-.99-.163-1.698 1.237-1.335 2.657-2.696 3.429-3.485.776-.793 2.127-.77 2.887 0zM9.786.97l-8.86 9.066c-2.993 3.707 2.038 3.276 4.194 4.343.774.791-2.965 1.375-2.191 2.166.773.791 4.678 1.524 5.453 2.314.773.791-1.584 1.63-.81 2.42.773.792 2.563.042 2.898 1.868.238 1.304 3.224.56 4.684-.508.774-.791-1.48-.717-.706-1.508 1.923-1.967 3.715-.714 4.373-2.686.325-.974-2.832-1.501-2.057-2.292 2.226-1.3 9.919-2.146 6.268-5.796L13.85.97c-1.123-1.078-2.998-1.09-4.063 0zm10.177 17.475c0 .45 3.314.745 3.314-.106-.472-1.366-2.922-1.274-3.314.106zm-14.928 2.39c.784.679 1.997-.169 2.36-1.116-.76-1.01-3.607.037-2.36 1.116zm14.512-1.466c-1.011.908.114 1.828 1.111 1.242.222-.225-.006-1.016-1.11-1.242Z',
  libreoffice: 'M16.365 0a.597.597 0 00-.555.352.582.582 0 00.128.635l4.985 4.996a.605.605 0 00.635.133.59.59 0 00.363-.53V.577A.605.605 0 0021.335 0zM2.661 0a.59.59 0 00-.582.59v22.82a.59.59 0 00.582.59h18.67a.59.59 0 00.59-.59V8.716a.59.59 0 00-.17-.42L13.674.182a.59.59 0 00-.42-.181zm.59 1.184h9.754l7.733 7.77v13.863H3.251z',
}

const shapes = {
  editor: 'M5 3h10l4 4v14H5zM15 3v5h4M9 12h6M9 16h4',
  calculator: 'M5 3h14v18H5zM8 6h8v3H8zM9 13h.1m3 0h.1m3 0h.1M9 17h.1m3 0h.1m3 0h.1',
  files: 'M3 6h7l2 2h9v11H3zM3 11h18',
  viewer: 'M3 4h18v16H3zM3 18l6-6 4 4 3-3 5 5M15 8a1 1 0 1 0 2 0 1 1 0 1 0-2 0',
  globe: 'M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0M3 12h18M12 3a5 9 0 0 1 0 18 5 9 0 0 1 0-18',
  libre: 'M4 3h10l6 6v12H4zM14 3v6h6M8 12h8M8 16h8M12 12v4',
  terminal: 'M3 5h18v14H3zM7 9l3 3-3 3M12 15h4',
  graphics: 'M4 18l-1 3 4-1 13-13-3-3zM14 7l3 3M6 6h4M8 4v4',
  app: 'M3 4h18v16H3zM3 9h18M6 6.5h.1M9 6.5h.1',
}

function fallback(item) {
  const name = [item.logo, item.package, item.categories?.join(' ')].join(' ').toLowerCase()
  const brand = Object.keys(marks).find(key => name.includes(key))
  const shelf = { folder: 'files', doc: 'editor', pdf: 'editor', pic: 'viewer', calc: 'calculator' }
  const type = brand || shelf[item.logo] || Object.keys(shapes).find(key => name.includes(key)) || 'app'
  const node = svg('svg', { width: 20, height: 20, viewBox: '0 0 24 24', 'aria-hidden': true })
  if (brand) node.append(svg('path', { d: marks[type], fill: 'currentColor', stroke: 'none' }))
  else node.append(svg('path', { d: shapes[type], 'stroke-width': 1.7 }))
  return element('span', 'guest-sign ' + type, node)
}

export function appIcon() {
  const box = element('span', 'guest-icon')
  let old
  box.update = item => {
    const key = item.icon || item.package || item.id || item.name
    if (old === key) return
    old = key
    if (!/^\/icon\/[\w-]{22}$/.test(item.icon)) return box.replaceChildren(fallback(item))
    const image = new Image()
    image.alt = ''
    image.addEventListener('error', () => image.replaceWith(fallback(item)))
    image.src = item.icon
    box.replaceChildren(image)
  }
  return box
}

function openButton(vm, tile) {
  let id
  const label = element('span')
  const image = appIcon()
  const node = button(tile ? image : '', (_, control, clicks) => {
    if (clicks < 2) task(vm, { kind: 'launch', name: id })
  }, tile ? 'guest-tile' : 'button')
  node.append(label)
  node.update = item => {
    id = item.id
    const opening = busy(vm, 'app:' + id)
    node.disabled = Boolean(opening)
    const action = item.runs ? t('apps.window') : t('word.open')
    text(label, opening ? t('apps.opening') : tile ? item.name : action)
    if (tile) {
      image.update(item)
      image.classList.toggle('running', Boolean(item.runs))
    }
    node.title = [item.name, item.about, where()].filter(Boolean).join('\n')
    attr(node, 'aria-label', [item.name, opening ? t('apps.opening') : action, where()].join(' · '))
  }
  return node
}

function install(vm) {
  const label = twoLines()
  const image = appIcon()
  const amount = element('span', 'guest-size')
  let item
  const bar = meter()
  label.append(bar)
  const add = button(t('guest.install'), (_, node, clicks) => {
    if (item.added) {
      if (item.desktop && clicks < 2) task(vm, { kind: 'launch', name: item.desktop })
      return
    }
    if (clicks < 2) task(vm, item.key ? { kind: 'shelf', key: item.key } : { kind: 'install', name: item.package })
  }, 'button')
  const row = element('div', 'guest-row guest-install', image, label, amount, add)
  row.update = value => {
    item = value
    image.update(item)
    const note = item.snap ? t('apps_snap') : item.hasWindow === false ? t('apps_no_window') : ''
    const progress = busy(vm, 'app:' + (item.key ?? item.package))
    bar.update(progress?.install)
    const detail = item.added ? t('apps.installed') : progress?.text || [item.about, note].filter(Boolean).join(' · ')
    label.update(item.name, detail)
    info(amount, size(item.bytes))
    visible(amount, item.bytes && !progress && !item.added)
    add.disabled = Boolean(item.snap || progress || (item.added && !item.desktop))
    visible(add, !progress && (!item.added || item.desktop))
    text(add, item.added ? t('word.open') : t('guest.install'))
  }
  return row
}

function addApps(vm) {
  const list = element('div', 'guest-cards')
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
    const packages = new Set(data.apps.rows.map(a => a.package))
    const search = entry.value.trim()
    const items = (search ? found ?? [] : data.shelf).flatMap(item => {
      if (data.added.includes(item.package)) {
        const desktop = data.apps.rows.find(a => a.package === item.package)?.id
        return [{ ...item, added: true, desktop }]
      }
      return packages.has(item.package) ? [] : [item]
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

// A notice that the work finished, or a failure, below its app.
function problems(vm, list, items) {
  const failed = events(vm).filter(e => (e.type === 'failed' || e.notice) &&
    items.some(item => e.busyName === 'app:' + item.id))
  rows(list, failed, e => e.id, () => {
    const row = element('div')
    row.update = entry => {
      if (row.firstChild) return
      if (!entry.notice) return row.append(appError(vm, entry))
      const notice = issue(vm, { ...entry, text: entry.notice })
      attr(notice, 'role', 'status')
      notice.classList.add('guest-muted')
      row.append(notice)
    }
    return row
  })
}

function appRow(vm, tab) {
  let item
  const tile = tab === 'apps'
  const running = tab === 'running'
  const launch = openButton(vm, tile)
  const label = twoLines()
  const image = appIcon()
  const bar = meter()
  label.append(bar)
  const status = element('span', 'guest-status')
  const bytes = element('span', 'guest-size')
  const action = kind => task(vm, { kind, name: item.id })
  const pin = () => task(vm, { kind: 'launcher', name: item.id, put: !item.inLauncher })
  const check = toggle(launcher(), false, pin)
  const close = button(words.TURN_OFF, () => action('close'), 'button')
  const menu = menuButton(false, () => [
    { id: 'launcher', label: launcher(), checked: item.inLauncher, run: pin },
    { id: 'close', label: words.TURN_OFF, disabled: !item.runs, run: () => action('close') },
    { id: 'upgrade', label: t('command.update.name'), disabled: !item.package || !item.update,
      run: () => task(vm, { kind: 'upgrade', name: item.package }) },
    { id: 'uninstall', label: t('guest.uninstall'), disabled: !item.package, separate: true,
      run: () => task(vm, { kind: 'uninstall', name: item.package }) },
  ])
  const row = element('div', 'guest-row guest-app', image, label, status, bytes, check, launch, close, menu)
  const errors = element('div')
  const node = element('div', '', tile ? launch : row, errors)
  node.update = value => {
    item = value
    launch.update(item)
    const taskLabel = touching(vm, 'App', item.id)
    node.classList.toggle('agent-touch', Boolean(taskLabel))
    status.classList.toggle('agent-touch-label', Boolean(taskLabel))
    if (tile) {
      if (taskLabel) {
        text(status, taskLabel)
        node.append(status)
      } else status.remove()
    }
    if (!tile) {
      image.update(item)
      const version = [item.package, item.version].filter(Boolean).join(' ')
      const since = running && item.runs.since ? new Date(item.runs.since * 1000)
        .toLocaleTimeString(words.lang, { hour: '2-digit', minute: '2-digit' }) : ''
      const progress = item.package && busy(vm, 'app:' + item.package)?.install
      bar.update(progress)
      label.update(item.name, progress?.text || since || version || item.about)
      status.classList.toggle('running', Boolean(item.runs))
      info(status, taskLabel || (item.runs ? t('state.running') : item.update ? t('apps.update_available') : ''))
      info(bytes, size(running ? item.runs.memory : item.bytes))
      attr(check, 'aria-checked', item.inLauncher)
      attr(check, 'aria-label', item.name + ' · ' + launcher())
      attr(menu.firstChild, 'aria-label', t('word.more_for', { item: item.name }))
      visible(check, !running)
      visible(close, running)
      close.disabled = check.disabled = Boolean(busy(vm, 'app:' + item.id))
    }
    if (!tile) problems(vm, errors, [item])
  }
  return node
}

function upgrade(vm) {
  const label = twoLines()
  const bar = meter()
  label.append(bar)
  const image = appIcon()
  const bytes = element('span', 'guest-size')
  let name
  const update = button(t('command.update.name'), () => task(vm, { kind: 'upgrade', name }), 'button strong')
  const node = element('div', 'guest-row', image, label, bytes, update)
  node.update = item => {
    name = item.name
    const app = state.inside.vms[vm].apps.rows?.find(row => row.package === name)
    image.update(app ?? item)
    const progress = busy(vm, 'app:' + name)?.install
    bar.update(progress)
    label.update(app?.name || name, progress?.text || [app?.version, item.version].filter(Boolean).join(' → '))
    info(bytes, item.bytes != null ? t('containers.download', { size: size(item.bytes) }) : '')
    update.disabled = Boolean(busy(vm, 'app:' + name) || busy(vm, 'app:@packages'))
  }
  return node
}

export function programs(vm, tab, context) {
  const node = element('div', 'guest-programs')
  const tiles = tab === 'apps'
  const updates = tab === 'updates'
  const empty = element('div', 'guest-empty')
  const list = element('div', tiles ? 'guest-tiles' : '')
  // The errors of the tiles go below them, so a long sentence does not break the grid.
  const below = element('div')
  const all = button(t('apps.update_all'), () => task(vm, { kind: 'upgrade' }), 'button')
  if (tab === 'add') {
    const add = addApps(vm)
    node.append(add)
    node.update = (sandbox, data) => add.update(data)
    return node
  }
  const key = updates ? 'apps.no_updates' : tab === 'running' ? 'apps.none_running' : 'apps.empty'
  empty.append(element('p', '', t(key)))
  if (tab === 'installed' || tiles) {
    empty.append(button(t('apps.add'), () => tiles ? context.addApps(vm) : context.switch('add'), 'button'))
  }
  if (tiles) node.append(element('p', 'guest-platform', where()))
  if (updates) node.append(all)
  node.append(empty, list, below)
  node.update = (sandbox, data) => {
    let items = updates ? data.updates.rows : data.apps.rows
    if (tab === 'running') items = items.filter(item => item.runs)
    visible(empty, !items.length)
    visible(all, items.length)
    all.disabled = Boolean(busy(vm, 'app:@packages'))
    rows(list, items, row => updates ? row.name : row.id, () => updates ? upgrade(vm) : appRow(vm, tab))
    if (tiles) problems(vm, below, items)
  }
  return node
}
