import { showMeter } from './meter.js'
import { changeButton, personal, podbagMark } from './icons.js'
import { attr, button, dialog, element, icon, input, mark, menuButton, request, rows, state,
  svg, text, visible, words } from './app.js'
import { busy, events, info, named, panel, rowIssue, size, t, task, toggle, twoLines } from './guest-actions.js'
import { download, firstImages, passwords } from './guest-draft.js'
import { looked } from './sidebar.js'
import { touching } from './ai.js'

function port(item) {
  return item.state === 'running' && item.ports?.find(p => p.protocol === 'tcp')
}

function address(vm, item, browser) {
  const service = port(item)
  if (service) task(vm, { kind: 'address', name: item.name, port: service.outside, browser })
}

function usage(item) {
  if (item.memory == null) return ''
  return (item.cpu / 100).toLocaleString(words.lang) + ' % · ' + size(item.memory)
}

function containerDetails(item) {
  const service = port(item)
  const on = item.state === 'running'
  const health = ['healthy', 'unhealthy'].includes(item.health) ? t('containers.' + item.health) : ''
  const status = on ? t('containers.on') : item.state === 'stopped' ? t('scene.service.off') : item.label
  const address = service ? '127.0.0.1:' + service.outside : ''
  return {
    title: [item.name || item.id, item.image, status, item.since, health, address, usage(item)].filter(Boolean).join(' · '),
    port: service ? String(service.outside) : '',
    problem: item.health === 'unhealthy' ? health : '',
  }
}

function containerRow(vm, context) {
  let item
  const choose = () => context.select(vm, item)
  const act = kind => task(vm, { kind, name: item.name })
  const select = button('', choose, 'guest-select row-name')
  const badge = changeButton(28)
  const image = element('span', 'container-image row-detail')
  const status = element('span', 'container-status row-state')
  const problem = rowIssue(vm, status)
  const main = element('div', 'guest-primary row-action')
  const menu = menuButton(false, () => {
    const on = item.state === 'running'
    const disabled = !item.name || Boolean(busy(vm, item.name))
    return [
      { id: 'terminal', label: t('containers.terminal'), disabled: disabled || !on, run: () => act('terminal') },
      { id: 'restart', label: t('containers.restart'), disabled, run: () => act('restart') },
      { id: 'stop', label: words.TURN_OFF, disabled: disabled || !on, run: () => act('stop') },
      { id: 'log', label: t('containers.log'), disabled: !item.name, run: choose },
      { id: 'copy', label: t('sandbox.copy_address'), disabled: disabled || !port(item),
        run: () => address(vm, item, false) },
      { id: 'icon', label: t('icon.change'), run: () => badge.click() },
      { id: 'remove', label: words.DELETE, disabled, separate: true, run: () => act('remove') },
    ]
  })
  badge.classList.add('row-icon')
  menu.classList.add('row-end')
  const node = element('div', 'guest-container list-row with-picture', badge, select, image, status, problem.show, main, menu, problem.more)
  node.addEventListener('click', event => {
    if (!event.target.closest('button,.menu-at,.guest-primary,.guest-row-error') && !window.getSelection()?.toString()) choose()
  })
  node.update = value => {
    item = value
    const service = port(item)
    const on = item.state === 'running'
    const running = busy(vm, item.name)
    const chosen = context.chosen(vm, item)
    const description = containerDetails(item)
    const taskLabel = touching(vm, 'Container', item.name)
    const failed = events(vm).find(e => !e.action && e.type === 'failed' && e.busyName === (item.name || item.id))
    problem.update(failed)
    const error = failed?.text
    const notice = error || taskLabel || running?.text || description.problem
    const title = [description.title, notice].filter(Boolean).join(' · ')
    attr(select, 'aria-pressed', chosen)
    attr(select, 'aria-label', title)
    node.title = title
    attr(menu.firstChild, 'aria-label', t('word.more_for', { item: item.name || item.id }))
    badge.update('container:' + vm + '/' + (item.name || item.id), item.defaultIcon, on)
    text(select, item.name || item.id)
    text(image, item.image)
    node.classList.toggle('agent-touch', Boolean(taskLabel))
    status.classList.toggle('agent-touch-label', Boolean(taskLabel))
    status.classList.toggle('running', on)
    status.classList.toggle('has-message', Boolean(notice))
    status.classList.toggle('problem', Boolean(error || description.problem))
    text(status, notice || description.port)
    const mode = service ? service.browser ? 'open' : 'copy' : on ? 'log' : 'start'
    const control = panel(main, mode + ':' + service?.outside, () => {
      const title = { open: 'word.open', copy: 'word.copy', log: 'containers.log', start: 'power.on' }
      return button(t(title[mode]), (_, node, clicks) => {
        if (clicks > 1) return
        if (mode === 'start') act('start')
        else if (mode === 'log') choose()
        else address(vm, item, mode === 'open')
      }, 'button')
    })
    control.disabled = Boolean(running) || !item.name || (mode === 'start' && item.state !== 'stopped')
  }
  return node
}

function transcript(vm, name) {
  const output = element('pre')
  output.tabIndex = 0
  attr(output, 'aria-label', t('containers.log'))
  const error = element('p', 'guest-problem')
  const empty = element('p', 'guest-problem', t('containers.empty_logs'))
  empty.hidden = true
  const node = element('div', '', output, empty, error)
  let from = 0, dropped = 0, offset = 0, revision = null, reading = false, target

  async function read() {
    reading = true
    try {
      await looked()
      if (!node.isConnected) return
      const part = await request('log', { vm, container: name, from, offset, revision })
      if (!node.isConnected) return
      const follow = output.scrollHeight - output.scrollTop <= output.clientHeight + 2
      if (part.reset) output.replaceChildren()
      else if (part.dropped > dropped && output.firstChild) {
        const node = output.firstChild
        let start = 0
        for (let i = dropped; i < part.dropped; i++) start = node.data.indexOf('\n', start) + 1
        node.deleteData(0, start)
      }
      dropped = part.dropped
      if (output.firstChild) output.firstChild.appendData(part.text)
      else output.append(part.text)
      visible(empty, !part.more && !output.textContent && !target?.error)
      visible(output, output.textContent)
      if (follow) output.scrollTop = output.scrollHeight
      from = part.from
      offset = part.more ? part.offset : 0
      revision = part.revision
      reading = false
      if (target && (part.more || target.revision > revision)) read()
    } catch (err) {
      reading = false
      if (err.status !== 409) text(error, words.changed)
    }
  }
  node.update = () => {
    target = state.inside.logs.find(log => log.vm === vm && log.container === name)
    if (!target) return
    text(error, target.error || '')
    if (!reading && target.revision !== revision) read()
  }
  return node
}

function details(vm, item, context) {
  const tab = element('div', 'guest-tabs container-tabs')
  const body = element('div')
  const title = element('bdi', 'guest-log-title', item.name || item.id)
  const node = element('section', '', tab, element('section', 'guest-log', title, body))
  const sections = ['log', 'info', 'processes']
  const keys = ['containers.log', 'word.details', 'containers.processes']
  let reading
  const latest = () => events(vm).findLast(e => e.busyName === 'processes:' + item.name)
  async function processes() {
    if (processResult()?.type === 'busy') return context.select(vm, item, 'processes')
    // Either the action reply or the next state can arrive first.
    const mine = reading = { after: latest()?.id ?? 0 }
    context.select(vm, item, 'processes')
    const answer = await task(vm, { kind: 'processes', name: item.name })
    if (reading !== mine) return
    mine.id = answer?.id
    mine.failed = mine.id == null
    if (context.detail() === 'processes') node.update(item)
  }
  function processResult() {
    const last = latest()
    if (!reading) return last
    if (last && last.id > reading.after && last.id >= (reading.id ?? 0)) {
      reading = null
      return last
    }
    if (reading.failed || reading.id <= state.inside.serial) return
    return { type: 'busy' }
  }
  const options = sections.map((name, i) => button(t(keys[i]),
    name === 'processes' ? processes : () => context.select(vm, item, name)))
  const retry = button(t('word.try_again'), processes, 'button')
  tab.append(...options, retry)
  node.update = current => {
    item = current
    const view = item.name ? context.detail() : 'info'
    options.forEach((b, i) => {
      attr(b, 'aria-pressed', sections[i] === view)
      b.disabled = !item.name
    })
    text(title, item.name || item.id)
    retry.hidden = true
    if (view === 'log') {
      panel(body, view, () => transcript(vm, item.name)).update()
    } else if (view === 'info') {
      const content = panel(body, view, () => element('pre'))
      const facts = [
        ['option.--template.label', item.image],
        ['column.vm list.STATE', item.label],
        ['containers.ports', ports(item)],
        ['group.volume.name', item.volumes.map(v => v.name + ' → ' + v.path).join(', ')],
        ['group.network.name', item.networks.join(', ')],
        ['containers.projects', item.project],
      ]
      text(content, facts.filter(([, value]) => value)
        .map(([key, value]) => t(key) + '  ' + value).join('\n'))
    } else {
      const content = panel(body, view, () => element('pre'))
      const result = processResult()
      if (result?.type === 'busy') text(content, words.LOADING)
      else if (result?.type === 'processes') text(content, result.lines.join('\n') || t('containers.empty_processes'))
      else {
        text(content, result?.text || words.changed)
        retry.hidden = false
      }
    }
  }
  return node
}

function pendingRow(vm) {
  const name = element('span', 'guest-select row-name')
  const image = element('span', 'container-image row-detail')
  const progress = element('span', 'container-status has-message row-state')
  const node = element('div', 'guest-container pending list-row with-picture', name, image, progress,
    element('span', 'guest-primary row-action'), element('span', 'menu-at row-end'))
  node.update = item => {
    const notice = item.error || item.install?.text || item.text || words.LOADING
    personal(node, 'container:' + vm + '/' + item.name, item.defaultIcon, 28, false)
    text(name, item.name)
    text(image, item.image)
    showMeter(progress, item.error ? t('cell.failed') : notice, item.error ? null : item.install)
    progress.classList.toggle('problem', Boolean(item.error))
    node.title = [item.name, item.image, notice].join(' · ')
  }
  return node
}

function engineAction(view) {
  if (view?.action !== 'prepare') return null
  return view.version ? 'ai.update' : 'containers.install'
}

export function aboutPodbag() {
  const question = button('▷ ' + t('about.what'), () => {}, 'about-link')
  const film = document.createElement('scene-card')
  film.key = 'podbag'
  film.trigger = question
  const ubuntu = element('span')
  mark(ubuntu, { logo: 'ubuntu', on: true }, 20)
  const cube = svg('svg', { width: 20, height: 20, viewBox: '0 0 24 24', 'aria-hidden': true })
  cube.append(svg('path', { d: 'M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9' }))
  const meaning = (logo, name, key) => element('div', '', logo, element('b', '', name), element('span', '', t(key)))
  const legend = element('div', 'about-legend',
    meaning(ubuntu, t('scene.all.sandbox'), 'about.sandbox'),
    meaning(podbagMark(20), 'Podbag', 'about.podbag'),
    meaning(cube, t('scene.ctl.container'), 'about.container'))
  film.fold = (_, folded) => {
    attr(question, 'aria-expanded', String(!folded))
    visible(legend, !folded)
  }
  film.fold('', true)
  return { question, film, legend }
}

export function enginePanel(vm, context) {
  let view
  const version = element('span', 'row-detail')
  const prepare = button('', () => task(vm, { kind: 'prepare' }), 'button row-action')
  const menu = menuButton(false, () => {
    const disabled = Boolean(busy(vm, '@engine')) || view.state !== 'known'
    return [
      { id: 'update', label: t('command.update.name'), disabled, run: () => task(vm, { kind: 'update' }) },
      { id: 'storage', label: t('containers.storage'), disabled, run: () => context.engine(vm, 'images') },
      { id: 'settings', label: t('containers.settings'), disabled, run: () => context.engine(vm, 'engine') },
    ]
  })
  menu.firstChild.title = t('containers.settings')
  attr(menu.firstChild, 'aria-label', menu.firstChild.title)
  menu.classList.add('row-end')
  const { question, film, legend } = aboutPodbag()
  const name = element('span', 'row-title', element('b', '', 'Podbag'), version, question)
  const progress = element('span', 'row-state')
  const node = element('section', 'engine-panel list-row', podbagMark(28), name, progress, prepare, menu)
  attr(node, 'aria-label', t('containers.engine'))
  const panel = element('div', 'engine-area', node, film, legend)
  panel.update = value => {
    view = value
    text(version, view.rows?.version || view.version || t('about.engine'))
    const action = engineAction(view)
    const doing = busy(vm, '@engine')
    visible(prepare, action && !doing)
    showMeter(progress, doing?.text || '', doing?.install)
    text(prepare, action ? t(action) : '')
  }
  return panel
}

function containers(vm, context) {
  const engine = context.manage ? null : enginePanel(vm, context)
  const count = element('small')
  const create = button(icon('plus'), key => context.add(key, vm), 'icon')
  attr(create, 'aria-label', t('containers.add'))
  create.title = t('containers.add')
  const head = element('h3', 'container-head', t('sidebar.containers'), count, create)
  const secrets = element('div')
  const empty = element('div')
  const list = element('div', 'container-list')
  const detail = element('div')
  const node = element('div', 'guest-containers list-rows', ...(engine ? [engine] : []), head, secrets, empty, list, detail)
  node.update = (sandbox, data) => {
    const items = data.containers.rows
    const first = !items.length && !data.pending.length
    visible(head, !context.manage)
    engine?.update(data.engine)
    text(count, String(items.length))
    passwords(vm, secrets)
    if (first && !empty.firstChild) {
      empty.append(firstImages(vm, 'containers.empty', (key, image) => context.add(key, vm, image)))
    }
    visible(empty, first)
    const pending = new Map(data.pending.map(item => [item.name, item]))
    for (const item of items) pending.delete(item.name)
    const identify = item => pending.has(item.name) ? item.name : [item.id, item.name].join('\n')
    rows(list, [...pending.values(), ...items], identify, key => pending.has(key) ? pendingRow(vm) : containerRow(vm, context))
    const chosen = items.find(item => context.chosen(vm, item))
    if (chosen) panel(detail, identify(chosen), () => details(vm, chosen, context)).update(chosen)
    else detail.replaceChildren()
  }
  return node
}

function usedBy(names) {
  return names.length ? t('cimages.used_by', { names: names.join(', ') }) : t('cimages.unused')
}

function remove(vm, kind, item, users) {
  return {
    id: 'delete', label: users.length ? usedBy(users) : words.DELETE,
    disabled: users.length > 0 || !item.name || Boolean(busy(vm, item.name)),
    run: () => task(vm, { kind, name: item.name }),
  }
}

function imageRow(vm, context) {
  let item
  const badge = element('span', 'row-icon')
  const name = element('span', 'row-name')
  const users = element('span', 'row-detail')
  const amount = element('span', 'row-state')
  const problem = rowIssue(vm, amount)
  const start = byKey => context.add(byKey, vm, item.name)
  const menu = menuButton(false, () => [
    { id: 'start', label: t('containers.add'), disabled, run: start },
    { id: 'pull', label: t('cimages.again'), disabled,
      run: () => task(vm, { kind: 'pull', name: item.name }) },
    remove(vm, 'removeImage', item, item.usedBy),
  ])
  menu.classList.add('row-end')
  let disabled = true
  const node = element('div', 'guest-image list-row with-picture', badge, name, users, amount, problem.show, menu, problem.more)
  node.update = value => {
    item = value
    mark(badge, { logo: item.logo, on: true }, 28)
    const untagged = !item.name || item.name.includes('<none>')
    const use = usedBy(item.usedBy)
    text(name, untagged ? t('containers.untagged') : item.name)
    info(amount, size(item.bytes))
    info(users, use)
    name.title = [untagged ? item.id : item.name, use, size(item.bytes)].join(' · ')
    disabled = untagged || Boolean(busy(vm, item.name))
    problem.update(events(vm).find(e => !e.action && e.type === 'failed' && e.busyName === (item.name || item.id)))
  }
  return node
}

function meter(used, limit, other = 0) {
  const meter = element('div', 'guest-meter', element('i'))
  const percent = limit && used != null ? 100 * used / limit : 0
  meter.firstChild.style.width = Math.min(100, percent) + '%'
  if (other && limit) {
    const unused = element('i')
    unused.style.width = Math.min(100, 100 * other / limit) + '%'
    meter.append(unused)
  }
  return meter
}

function images(vm, context) {
  const clean = button('', () => task(vm, { kind: 'clean', what: 'images' }), 'button')
  const space = element('div', 'guest-space')
  const summary = element('div', 'guest-storage', space, clean)
  const list = element('div', 'list-rows')
  const empty = element('div')
  const node = element('div', 'guest-images', download(vm), summary, list, empty)
  node.update = (sandbox, data) => {
    const items = data.images.rows
    const sum = rows => rows.reduce((n, item) => n + item.bytes, 0)
    const unused = items.filter(item => !item.usedBy.length)
    const total = sum(items)
    const engine = data.engine.rows
    const line = element('div', '', element('span', '', t('cimages.used', { size: size(total) })))
    if (engine?.diskFree != null) line.append(element('span', '',
      t('cimages.free', { size: size(engine.diskFree) })))
    space.replaceChildren(line, meter(total - sum(unused), engine?.limit ?? engine?.diskUsed + engine?.diskFree, sum(unused)))
    text(clean, t('cimages.clean') + (unused.length ? ' · ' + size(sum(unused)) : ''))
    clean.disabled = !unused.length || Boolean(busy(vm, '@clean'))
    visible(summary, items.length)
    rows(list, items, item => item.id + '\n' + item.name, () => imageRow(vm, context))
    if (!items.length && !empty.firstChild) {
      empty.append(firstImages(vm, 'cimages.empty', (_, name) => task(vm, { kind: 'pull', name })))
    }
    visible(empty, !items.length)
  }
  return node
}

function sign(path) {
  const node = svg('svg', { width: 18, height: 18, viewBox: '0 0 24 24', 'aria-hidden': true })
  node.append(svg('path', { d: path, 'stroke-width': 1.6 }))
  return node
}

function diskRow(vm, network) {
  let item
  const label = twoLines()
  const right = element('span', 'guest-use')
  const menu = menuButton(false, () => {
    if (network && ['bridge', 'none', 'host'].includes(item.name)) {
      return [{ id: 'delete', label: t('guest.podbag_protected'), disabled: true }]
    }
    return [network ? remove(vm, 'removeNetwork', item, item.members)
      : remove(vm, 'removeVolume', item, item.usedBy)]
  })
  const shape = network ? changeButton(22) : sign('M4 14h16l-3-10H7L4 14v6h16v-6M7 17h2')
  const node = element('div', 'guest-row', shape, label, right, menu)
  node.update = value => {
    item = value
    if (network) shape.update('net:' + item.id, 'line:globe')
    label.update(item.name, network ? item.subnet : usedBy(item.usedBy))
    info(right, network ? item.members.join(' · ') : size(item.bytes))
  }
  return node
}

function ports(item) {
  return item.ports?.map(p => p.outside + ' → ' + p.inside).join(', ')
}

function projectRow(vm) {
  let item
  const label = twoLines()
  const progress = element('span', 'guest-use')
  const run = kind => task(vm, { kind, name: item.name, file: item.file })
  const menu = menuButton(false, () => [
    { id: 'up', label: t('guest.up'), disabled: !item.file, run: () => run('up') },
    { id: 'down', label: t('guest.down'), disabled: !item.file, run: () => run('down') },
    { id: 'data', label: t('containers.project_data'),
      run: () => task(vm, { kind: 'removeProjectData', name: item.name }) },
  ])
  const stop = button(words.TURN_OFF, () => task(vm, { kind: 'stopProject', name: item.name }), 'button')
  const shape = sign('M5 3h9l5 5v13H5zM14 3v5h5M9 12h6M9 16h4')
  const members = element('div', 'guest-members')
  const node = element('div', '', element('div', 'guest-row', shape, label, progress, stop, menu), members)
  node.update = value => {
    item = value
    const on = item.members.filter(member => member.running).length
    label.update(item.name, item.file || '')
    stop.disabled = !on || Boolean(busy(vm, item.name))
    info(progress, t('containers.running', { on, total: item.members.length }))
    rows(members, item.members, member => member.name, () => {
      const label = element('bdi')
      const state = element('span', 'guest-status')
      const row = element('div', 'guest-row', label, state)
      row.update = member => {
        personal(row, 'container:' + vm + '/' + member.name, member.defaultIcon, 16, member.running)
        text(label, member.service || member.name)
        state.classList.toggle('running', member.running)
        info(state, ports(member) || member.health || t(member.running ? 'state.running' : 'state.off'))
      }
      return row
    })
  }
  return node
}

function compose(vm) {
  const file = input('')
  const name = input('')
  file.placeholder = t('containers.compose')
  attr(file, 'aria-label', file.placeholder)
  name.placeholder = t('containers.compose_name')
  attr(name, 'aria-label', name.placeholder)
  const up = button(t('guest.up'), () => task(vm, { kind: 'up', file: file.value.trim(),
    name: name.value.trim() }), 'button')
  const node = element('div', 'guest-compose', file, name, up)
  node.addEventListener('input', check)
  let touched = false
  name.addEventListener('input', () => { touched = true })
  file.addEventListener('input', () => {
    if (!touched) name.value = file.value.trim().split('/').at(-2) ?? ''
  })
  function check() {
    up.disabled = !file.value.trim().startsWith('/') || !name.value.trim()
  }
  check()
  return node
}

function volume(vm, byKey) {
  const name = input('')
  const label = t('command.volume create.name')
  const refresh = dialog(byKey, 'guest-volume', label, [named('field.name', name)], label, node => {
    node.close()
    task(vm, { kind: 'createVolume', name: name.value.trim() })
  }, ok => {
    ok.disabled = !name.value.trim()
    return state.vms?.some(v => v.id === vm && v.on)
  })
  name.addEventListener('input', refresh)
}

function collection(vm, tab) {
  const disks = tab === 'volumes'
  const projects = tab === 'projects'
  const list = element('div')
  const empty = element('p', 'guest-empty', t('containers.no_' + tab))
  const node = element('div')
  if (disks) node.append(element('div', 'guest-intro',
    button(t('containers.measure'), () => task(vm, { kind: 'measure' }), 'button'),
    button(t('command.volume create.name'), key => volume(vm, key), 'button')))
  node.append(empty, list)
  if (projects) node.append(compose(vm))
  node.update = (sandbox, data) => {
    const items = data[tab].rows
    visible(empty, !items.length)
    rows(list, items, item => item.name, () => projects ? projectRow(vm) : diskRow(vm, !disks))
  }
  return node
}

function engine(vm) {
  let item
  const label = twoLines()
  const disk = element('div', 'guest-space')
  const switcher = toggle(t('containers.starts'), true, () =>
    task(vm, { kind: 'autoStart', on: !item.startsWithSandbox }))
  const result = element('p', 'guest-muted')
  attr(result, 'role', 'status')
  const check = button(t('containers.check'), () => {
    text(result, '')
    task(vm, { kind: 'check' }, reply => {
      if (reply.type === 'done') text(result, t('guest.podbag_checked'))
    })
  }, 'button')
  const update = button(t('command.update.name'), () => task(vm, { kind: 'update' }), 'button')
  const row = element('div', 'guest-row guest-engine', podbagMark(18), label, disk, switcher, check, update)
  const node = element('div', '', row, result)
  node.update = (sandbox, data) => {
    item = data.engine.rows
    label.update(sandbox.name, t('containers.service', item))
    const total = item.limit || item.diskUsed + item.diskFree
    disk.replaceChildren(element('small', '', [size(item.diskUsed), size(total)].filter(Boolean).join(' / ')),
      meter(item.diskUsed, total))
    visible(disk, item.diskUsed != null)
    attr(switcher, 'aria-checked', item.startsWithSandbox)
    check.disabled = switcher.disabled = update.disabled = Boolean(busy(vm, '@engine'))
  }
  return node
}

export function podbag(vm, tab, context) {
  if (tab === 'containers') return containers(vm, context)
  if (tab === 'images') return images(vm, context)
  if (tab === 'engine') return engine(vm)
  return collection(vm, tab)
}
