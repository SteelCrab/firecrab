import { attr, button, copy, element, films, icon, iconButton, state, svg, text, visible, words } from './app.js'
import { personal } from './icons.js'
import { label } from './ai.js'
import { screenView } from './screen.js'
import { emptyTerminal } from './terminal.js'
import { sign } from './sidebar.js'

const paths = {
  Screen: 'M3 4h18v13H3zM12 17v4m-4 0h8',
  Pointer: 'M5 3l15 11h-7l-4 6z',
  File: 'M5 3h9l5 5v13H5zM14 3v6h5M8 13h8M8 17h6',
  Container: 'M3 7l9-5 9 5v10l-9 5-9-5zM3 7l9 5 9-5M12 12v10M7 13v4m10-4v4',
  Tool: 'M14 6a5 5 0 0 0-1 6l-9 7a2 2 0 1 0 3 3l7-9a5 5 0 0 0 7-6l-4 3-3-3 3-4a5 5 0 0 0-3 3z',
  Question: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM9 9a3 3 0 1 1 4 3c-1 .5-1 1-1 2m0 3v.1',
  Plan: 'M4 5h1m4 0h11M4 12h1m4 0h11M4 19h1m4 0h11',
  Stop: 'M6 6h12v12H6z',
}

export function stepIcon(name) {
  if (name === 'Terminal') return icon('prompt', 15)
  if (name === 'App') return sign('apps')
  if (name === 'Globe') return sign('network')
  if (['Image', 'Volume', 'Network', 'Search'].includes(name)) return sign(name.toLowerCase())
  const node = svg('svg', { width: 15, height: 15, viewBox: '0 0 24 24', 'aria-hidden': true })
  const d = Object.hasOwn(paths, name) ? paths[name] : paths.Tool
  node.append(svg('path', { d, 'stroke-width': 1.6 }))
  return node
}

function counts(item) {
  const result = element('span', 'work-counts')
  result.dir = 'ltr'
  if (item.plus) result.append(element('span', 'work-add', '+' + item.plus))
  if (item.minus) result.append(element('span', 'work-remove', '−' + item.minus))
  return result
}

export function fileView(file) {
  const path = element('bdi', 'work-path')
  path.dir = 'ltr'
  if (file.folder) path.append(file.folder, file.folder.endsWith('/') ? '' : '/')
  path.append(file.name)
  const head = element('div', 'work-file-head', stepIcon('File'), path, counts(file))
  const node = element('section', 'work-file', head)
  if (file.cut) node.append(element('p', 'work-cut', label('ai.cut')))
  if (!file.lines.length) return node
  const diff = element('div', 'work-diff')
  diff.dir = 'ltr'
  diff.tabIndex = 0
  attr(diff, 'role', 'region')
  attr(diff, 'aria-label', path.textContent)
  for (const line of file.lines) {
    const added = line.kind === 'Added'
    const removed = line.kind === 'Removed'
    const kind = added ? ' work-add' : removed ? ' work-remove' : line.kind === 'Hunk' ? ' work-hunk' : ''
    const number = element('span', 'work-number', String(line.new ?? line.old ?? ''))
    const symbol = element('span', 'work-sign', added ? '+' : removed ? '−' : '')
    const row = element('div', 'work-diff-line' + kind, number, symbol, element('span', '', line.text))
    diff.append(row)
  }
  node.append(diff)
  return node
}

function stateText(step) {
  if (step.state === 'Running' && step.container?.act === 'restart') return label('scene.update.restart')
  const key = {
    Running: 'state.running', Waiting: 'scene.all.waiting', Done: 'cell.succeeded',
    Failed: 'cell.failed', Refused: 'ai.work.refused', Unknown: 'ai.work.unknown',
  }[step.state]
  return label(key ?? 'ai.work.unknown')
}

function terminal(vm, step) {
  const node = element('pre', 'work-terminal')
  node.dir = 'ltr'
  if (step.folder != null) {
    node.append(element('bdi', 'work-prompt', vm.name),
      element('bdi', 'work-folder', (step.folder ? ':' + step.folder : '') + '$ '))
  }
  node.append(step.mono || step.label)
  return node
}

function containerCard(vm, step, item, current) {
  const title = element('div', 'work-target-name')
  if (item) personal(title, 'container:' + vm.id + '/' + item.name, item.defaultIcon, 18, item.state === 'running')
  else title.append(stepIcon(step.icon))
  title.append(element('bdi', '', step.container?.name || step.label))
  const node = element('section', 'work-target', title)
  if (item?.image) node.append(element('bdi', 'work-target-image', item.image))
  const status = element('div', 'work-target-status', element('i'), stateText(step))
  status.dataset.tone = step.tone
  node.append(status)
  if (current) node.classList.add('current')
  const holder = element('div', 'work-containers', node)
  if (step.container?.name) holder.append(element('p', '', step.label))
  if (step.mono) holder.append(element('code', '', step.mono))
  return holder
}

export function stepDetail(vm, step) {
  const content = element('div', 'work-content')
  content.tabIndex = 0
  attr(content, 'aria-label', step.label)
  const header = element('div', 'work-heading')
  const output = element('pre', 'work-terminal')
  output.dir = 'ltr'
  const node = element('div', 'chat-detail', header, content)
  let previous, target
  node.refresh = () => { if (previous?.container) node.update(previous) }
  node.update = next => {
    const item = next.container?.name && next.icon === 'Container'
      ? state.inside?.vms?.[vm.id]?.containers?.rows?.find(row => row.name === next.container.name || row.id === next.container.name) : null
    if (previous === next && target?.image === item?.image && target?.name === item?.name && target?.state === item?.state) return
    target = item
    const bottom = content.scrollHeight - content.clientHeight - content.scrollTop < 3
    const offset = content.scrollTop
    header.replaceChildren()
    if (next.copy != null || next.output) {
      const control = iconButton('copy', words.COPY, (_, button) => copy(next.copy ?? next.output, button))
      header.append(element('bdi', '', next.label), control)
    }
    if (next.files?.length) content.replaceChildren(...next.files.map(fileView))
    else if (next.container) content.replaceChildren(containerCard(vm, next, item, next.active))
    else content.replaceChildren(terminal(vm, next))
    if (next.cut) content.append(element('p', 'work-cut', label('ai.cut')))
    if (next.output || next.state === 'Waiting') {
      text(output, next.state === 'Waiting' ? label('ai.work.waiting') : next.output)
      content.append(output)
    }
    if (previous) content.scrollTop = bottom && previous.output !== next.output ? content.scrollHeight : offset
    else if (next.active) queueMicrotask(() => {
      if (content.isConnected) content.scrollTop = content.scrollHeight
    })
    previous = next
  }
  node.update(step)
  return node
}

export function workPage(context, pointer) {
  const screen = screenView(context, pointer)
  const bar = element('div', 'work-tabs', screen.menu)
  if (films?.scenes?.['ai/work']) {
    const guide = button(stepIcon('Question'), () => context.guide('ai/work'), 'icon')
    guide.title = label('scene.card.both')
    attr(guide, 'aria-label', guide.title)
    bar.append(guide)
  }
  const off = emptyTerminal()
  const node = element('section', 'agent-work', bar, screen.node, off)
  attr(node, 'aria-label', label('ai.work'))
  return {
    node, picture:screen.picture,
    update(vm, head) {
      visible(off, !vm.on)
      visible(bar, vm.on)
      if (!vm.on) off.update(vm)
      screen.show(vm.id, head, vm.on)
    },
    dispose() { screen.dispose(); node.remove() },
  }
}
