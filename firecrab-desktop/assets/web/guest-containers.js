import { attr, button, dialog, element, icon, input, mark, menuButton, request, rows, state,
  svg, text, visible, words } from './app.js'
import { busy, events, info, named, panel, size, t, task, toggle, twoLines } from './guest-actions.js'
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

function containerRow(vm, context) {
  let item
  const choose = () => context.select(vm, item)
  const act = kind => task(vm, { kind, name: item.name })
  const label = twoLines()
  const select = button(label, choose, 'guest-select')
  const prefix = element('span', 'guest-prefix')
  const current = element('span')
  const status = element('span', 'guest-status', prefix, current)
  const since = element('small')
  const resources = element('span', 'guest-size')
  const endpoint = element('code', 'guest-address')
  const main = element('div', 'guest-primary')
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
      { id: 'remove', label: words.DELETE, disabled, separate: true, run: () => act('remove') },
    ]
  })
  const node = element('div', 'guest-row guest-container', select,
    element('div', 'guest-state', status, since), resources, endpoint, main, menu)
  node.addEventListener('click', event => {
    if (!event.target.closest('button,.menu-at,.guest-primary') && !window.getSelection()?.toString()) choose()
  })
  node.update = value => {
    item = value
    const service = port(item)
    const on = item.state === 'running'
    const running = busy(vm, item.name)
    const chosen = context.chosen(vm, item)
    node.classList.toggle('selected', chosen)
    attr(select, 'aria-pressed', chosen)
    attr(menu.firstChild, 'aria-label', t('word.more_for', { item: item.name || item.id }))
    mark(select, { logo: item.logo, on }, context.manage ? 18 : 20)
    label.update(item.name || item.id, item.image)
    const health = item.health === 'healthy' ? t('containers.healthy') : item.health
    const off = t('scene.service.off')
    const labelText = on ? t('containers.on') : item.state === 'stopped' ? off : item.label
    const taskLabel = touching(vm, 'Container', item.name)
    node.classList.toggle('agent-touch', Boolean(taskLabel))
    status.classList.toggle('agent-touch-label', Boolean(taskLabel))
    const showHealth = !taskLabel && on && health && !running?.text
    text(prefix, showHealth ? labelText + ' · ' : '')
    text(current, taskLabel || running?.text || (showHealth ? health : labelText))
    status.title = status.textContent
    status.classList.toggle('running', on)
    info(since, taskLabel ? '' : item.since)
    info(resources, usage(item))
    info(endpoint, service ? '127.0.0.1:' + service.outside : '')
    const mode = service ? service.browser ? 'open' : 'copy' : on ? 'log' : 'start'
    const control = panel(main, mode + ':' + service?.outside, () => {
      const title = { open: 'word.open', copy: 'sandbox.copy_address', log: 'containers.log', start: 'power.on' }
      const action = button(t(title[mode]), (_, node, clicks) => {
        if (clicks > 1) return
        if (mode === 'start') act('start')
        else if (mode === 'log') choose()
        else address(vm, item, mode === 'open')
      }, 'button')
      if (mode === 'open') action.append(sign('M13 4h7v7M20 4 10 14M9 5H5v14h14v-4'))
      return action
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
  const tab = element('div', 'guest-tools')
  const body = element('div')
  const node = element('section', 'guest-log', tab, body)
  const title = element('bdi', '', item.name || item.id)
  tab.append(title)
  const following = element('span', 'guest-follow', t('containers.following'))
  const sections = ['log', 'info', 'processes']
  const keys = ['containers.log', 'command.info.name', 'containers.processes']
  const options = sections.map((name, i) => button(t(keys[i]), () => {
    context.select(vm, item, name)
    if (name === 'processes') task(vm, { kind: name, name: item.name })
  }))
  const actions = [
    ['containers.terminal', 'terminal'], ['containers.restart', 'restart'], ['power.off', 'stop'],
  ].map(([label, kind]) => button(t(label), () => task(vm, { kind, name: item.name }), 'button'))
  if (context.manage) tab.append(...options, following)
  else tab.append(element('span', 'guest-log-title', t(keys[0])), ...actions)

  node.update = current => {
    item = current
    const view = context.manage && item.name ? context.detail() : item.name ? 'log' : 'info'
    actions.forEach((b, i) => {
      const key = i === 0 ? 'terminal:' + item.name : item.name
      b.disabled = item.state !== 'running' || Boolean(busy(vm, key))
    })
    options.forEach((b, i) => {
      attr(b, 'aria-pressed', sections[i] === view)
      b.disabled = !item.name
    })
    visible(following, view === 'log')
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
      const last = events(vm).findLast(e => e.name === item.name && e.type === 'processes')
      text(content, last?.lines.join('\n') || words.LOADING)
    }
  }
  return node
}

function pendingRow() {
  const label = twoLines()
  const progress = element('span', 'guest-progress')
  const node = element('div', 'guest-row', label, progress)
  node.update = item => {
    mark(node, { logo: item.logo, on: false }, 20)
    label.update(item.name, item.image)
    text(progress, item.error ? '' : item.text || words.LOADING)
  }
  return node
}

function containers(vm, context) {
  const intro = element('span')
  const add = key => context.add(key, vm)
  const create = button(icon('plus', 15), add, 'button strong')
  create.append(t('containers.add'))
  const head = element('div', 'guest-intro', intro, create)
  const secrets = element('div')
  const pending = element('div')
  const empty = element('div')
  const list = element('div')
  const detail = element('div')
  const node = element('div', 'guest-containers', head, secrets, pending, empty, list, detail)
  node.update = (sandbox, data) => {
    const items = data.containers.rows
    const first = !items.length && !data.pending.length
    visible(head, !context.manage || first)
    info(intro, first ? t('containers.empty') : t('containers.intro', { name: sandbox.name }))
    passwords(vm, secrets)
    rows(pending, data.pending, row => row.name, pendingRow)
    if (first && !empty.firstChild) {
      empty.append(firstImages(vm, 'containers.empty', (key, image) => context.add(key, vm, image)))
    }
    visible(empty, first)
    const identify = item => [item.id, item.name].join('\n')
    rows(list, items, identify, () => containerRow(vm, context))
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
  const label = twoLines()
  const amount = element('span', 'guest-size')
  const reference = element('bdi', 'guest-reference')
  const users = element('span', 'guest-use')
  const start = byKey => context.add(byKey, vm, item.name)
  const add = button(t('containers.add'), start, 'button')
  const menu = menuButton(false, () => [
    { id: 'start', label: t('containers.add'), disabled: add.disabled, run: start },
    { id: 'pull', label: t('cimages.again'), disabled: add.disabled,
      run: () => task(vm, { kind: 'pull', name: item.name }) },
    remove(vm, 'removeImage', item, item.usedBy),
  ])
  const node = element('div', 'guest-row guest-image', label, reference, amount, users, add, menu)
  node.update = value => {
    item = value
    mark(node, { logo: item.logo, on: true }, 18)
    const untagged = !item.name || item.name.includes('<none>')
    label.update(untagged ? t('containers.untagged') : item.name,
      untagged ? item.id : context.manage ? usedBy(item.usedBy) : '')
    const tag = item.name.match(/^([^@]+):([^/:]+)$/)
    const split = Boolean(!context.manage && tag && !untagged)
    visible(label, !split)
    visible(reference, split)
    if (split && reference.title !== item.name) {
      reference.title = item.name
      reference.replaceChildren(element('b', '', tag[1]), ' ', tag[2])
    }
    info(amount, size(item.bytes))
    info(users, usedBy(item.usedBy))
    visible(users, !context.manage)
    visible(add, context.manage)
    add.disabled = untagged || Boolean(busy(vm, item.name))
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
  const list = element('div')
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
  const shape = sign(network ? 'M9 3h6v5H9zM3 16h6v5H3zM15 16h6v5h-6zM12 8v4m-6 4v-4h12v4'
    : 'M4 14h16l-3-10H7L4 14v6h16v-6M7 17h2')
  const node = element('div', 'guest-row', shape, label, right, menu)
  node.update = value => {
    item = value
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
  const row = element('div', 'guest-row guest-engine', label, disk, switcher, check, update)
  const node = element('div', '', row, result)
  node.update = (sandbox, data) => {
    item = data.engine.rows
    mark(row, sandbox, 18)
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
