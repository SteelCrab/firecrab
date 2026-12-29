import { attr, button, element, mark, rows, state, svg, text, visible, words } from './app.js'

// Save positions once. Reading another sample never changes where a row can be clicked.
function order() {
  let column = -1, rank
  return {
    get column() { return column },
    click(items, values, key) {
      column = column === key ? -1 : key
      const amount = item => values?.[item.id]?.[key].amount ?? -1
      const sorted = [...items].sort((a, b) => amount(b) - amount(a))
      rank = new Map(sorted.map((item, i) => [item.id, i]))
    },
    rows(items) {
      if (column === -1) return items
      const index = item => rank.get(item.id) ?? rank.size
      return [...items].sort((a, b) => index(a) - index(b))
    },
  }
}

function trace(line) {
  let d = '', start = true
  line.forEach((point, i) => {
    if (point) d += (start ? 'M' : 'L') + i + ' ' + (26 - 24 * point.percent / 100)
    start = !point
  })
  return d
}

function graph() {
  const image = svg('svg', { viewBox: '0 0 59 28', preserveAspectRatio: 'none', 'aria-hidden': true })
  const path = svg('path', {})
  const marker = svg('line', { y1: 0, y2: 28 })
  const hint = element('span', 'usage-hint')
  const node = element('div', 'usage-line', image, hint)
  image.append(path, marker)
  let line = [], index = 59
  function select(i) {
    index = Math.max(0, Math.min(59, i))
    const sample = line[index]
    const active = !!sample && (node.matches(':hover') || node === document.activeElement)
    visible(hint, active)
    marker.style.display = active ? '' : 'none'
    if (active) {
      attr(marker, 'x1', index)
      attr(marker, 'x2', index)
      const time = new Date(sample.at).toISOString().slice(11, 19)
      text(hint, time + ' UTC · ' + Math.round(sample.percent) + '%')
      attr(node, 'aria-valuetext', hint.textContent)
    }
    attr(node, 'aria-valuenow', index)
  }
  node.onpointermove = event => {
    const box = node.getBoundingClientRect()
    select(Math.round(59 * (event.clientX - box.left) / box.width))
  }
  node.onfocus = () => select(line.findLastIndex(Boolean))
  node.onblur = node.onpointerleave = () => select(index)
  node.onkeydown = event => {
    const direction = event.key === 'ArrowLeft' ? -1 : event.key === 'ArrowRight' ? 1 : 0
    if (!direction) return
    event.preventDefault()
    let i = index + direction
    while (i >= 0 && i < 60 && !line[i]) i += direction
    if (line[i]) select(i)
  }
  attr(node, 'role', 'slider')
  attr(node, 'aria-readonly', true)
  attr(node, 'aria-label', words.text['field.cpu'])
  attr(node, 'aria-valuemin', 0)
  attr(node, 'aria-valuemax', 59)
  node.update = reading => {
    line = reading?.line ?? []
    const known = line.some(Boolean)
    node.tabIndex = known ? 0 : -1
    node.style.visibility = known ? '' : 'hidden'
    attr(path, 'd', trace(line))
    select(index)
  }
  return node
}

function bar() {
  const programs = element('i'), cache = element('i')
  const node = element('div', 'usage-bar', programs, cache)
  attr(node, 'aria-hidden', true)
  let known = false
  node.update = reading => {
    const next = reading?.ratio != null
    node.classList.toggle('moving', known && next)
    known = next
    node.style.visibility = known ? '' : 'hidden'
    programs.style.width = (reading?.ratio ?? 0) * 100 + '%'
    cache.style.width = (reading?.cache ?? 0) * 100 + '%'
  }
  return node
}

function value(reading, total) {
  if (!reading?.now) return ''
  const size = total && reading.size ? ' / ' + reading.size : ''
  return reading.now + size + (reading.full ? ' ' + words.text['usage.high'] : '')
}

export function usageDetail(cell, reading, cpu) {
  if (!cell.updateUsage) {
    const chart = cpu ? graph() : bar()
    const now = element('span')
    cell.append(chart, now)
    cell.updateUsage = data => {
      chart.update(data)
      text(now, data?.ratio == null ? '' : value(data))
    }
  }
  cell.updateUsage(reading)
}

function tile(label, i) {
  const now = element('bdi'), size = element('small')
  const chart = i ? bar() : graph()
  const node = element('div', 'usage-tile', element('span', '', label),
    element('div', 'usage-total', now, size), element('div', 'usage-graph', chart))
  if (i === 1) {
    node.append(element('div', 'usage-key', ...['usage.programs', 'usage.cache'].map(key =>
      element('span', '', element('i'), words.text[key]))))
  }
  node.update = data => {
    text(now, data?.now ?? '')
    const capacity = data?.size ? '/ ' + data.size : ''
    text(size, capacity + (data?.full ? ' ' + words.text['usage.high'] : ''))
    chart.update(data)
  }
  return node
}

function row(id, open) {
  const name = button('', () => open(id, 'overview'), 'usage-name')
  const logo = element('td')
  const title = element('th', '', name)
  title.scope = 'row'
  const node = element('tr', '', logo, title)
  const cells = [0, 1, 2].map(i => {
    const label = element('span')
    const line = bar()
    const cell = element('td', '', label, line)
    node.append(cell)
    return data => {
      text(label, value(data, i))
      cell.title = label.textContent
      line.update(data)
    }
  })
  node.onclick = event => { if (!name.contains(event.target)) name.click() }
  node.update = vm => {
    mark(logo, vm, 18)
    name.title = vm.name
    text(name, vm.name)
    node.classList.toggle('off', vm.off)
    cells.forEach((update, i) => update(state.usage?.vms[id]?.[i]))
  }
  return node
}

export function usagePage(open) {
  const t = words.text
  const count = element('span')
  const heading = element('header', '', element('h2', '', t['usage.all']), count)
  const labels = [t['field.cpu'], t['field.memory'], t['field.disk']]
  const tiles = labels.map(tile)
  const sort = order()
  const body = element('tbody')
  const heads = labels.map((label, i) => {
    const control = button(label, () => {
      sort.click(state.vms ?? [], state.usage?.vms, i)
      update()
    })
    control.title = t['usage.sort']
    const cell = element('th', '', control)
    cell.scope = 'col'
    return cell
  })
  const columns = element('tr', '', element('th'), element('th', '', t['field.name']), ...heads)
  const table = element('table', '', element('thead', '', columns), body)
  attr(table, 'aria-label', t['usage.all'])
  const node = element('section', 'usage', heading, element('div', 'usage-tiles', ...tiles), table)
  function update() {
    text(count, state.usage?.count ?? '')
    tiles.forEach((item, i) => item.update(state.usage?.host?.[i]))
    heads.forEach((head, i) => {
      if (sort.column === i) attr(head, 'aria-sort', 'descending')
      else head.removeAttribute('aria-sort')
      text(head.firstChild, labels[i] + (sort.column === i ? ' ↓' : ''))
    })
    rows(body, sort.rows(state.vms ?? []), vm => vm.id, id => row(id, open))
  }
  return { node, update }
}
