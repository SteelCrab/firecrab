import { act, attr, button, copy, element, enabled, iconButton, input, mark, menuButton, rows, svg, text, visible, words } from './app.js'
import { t, task } from './guest-actions.js'
import { personal } from './icons.js'

function plug() {
  const pic = svg('svg', { width: 20, height: 20, viewBox: '0 0 24 24', 'aria-hidden': true })
  pic.append(svg('path', { d: 'M9 3v5M15 3v5M5 8h14M7 8v4a5 5 0 0 0 10 0V8M12 17v4', 'stroke-width': 1.5 }))
  return pic
}

function portField(label, value) {
  const node = input(value ?? '')
  node.inputMode = 'numeric'
  node.dir = 'ltr'
  node.maxLength = 5
  node.title = label
  attr(node, 'aria-label', label)
  return node
}

function valid(field) {
  return /^[0-9]{1,5}$/.test(field.value) && +field.value > 0 && +field.value < 65536
}

const identify = rule => rule && rule.protocol + rule.hostPort
const endpoint = rule => '127.0.0.1:' + rule.hostPort

export function portSection() {
  let current, form, primary
  const plus = iconButton('plus', t('ports.add'), () => edit(null))
  const title = element('h3', '', t('containers.ports'))
  const header = element('div', 'grid-head', title, plus)
  const list = element('div')
  const section = element('section', 'sandbox-list port-list list-rows', header, list)
  function close() {
    form = null
    section.update(current)
    plus.focus()
  }
  function edit(rule) {
    const host = portField(t('ports.host'), rule?.hostPort)
    const guest = portField(t('containers.outside'), rule?.guestPort)
    let manual = !!rule
    const protocol = button(rule?.protocol === 'udp' ? 'UDP' : 'TCP', (_, node, clicks) => {
      if (clicks > 1) return
      text(protocol, protocol.textContent === 'TCP' ? 'UDP' : 'TCP')
      check()
    }, 'button')
    visible(protocol, current.udp)
    const value = () => ({ hostPort: +host.value, guestPort: +guest.value, protocol: protocol.textContent.toLowerCase() })
    const save = button(t(rule ? 'edit.save' : 'apps.add'), async (_, node, clicks) => {
      if (clicks > 1) return
      const original = form
      const answer = await act('publish', { vm: current.id, old: rule, new: value() }, save)
      if (answer !== undefined && form === original) close()
    }, 'button strong')
    function check() {
      const other = current.ports.some(row => identify(rule) !== identify(row.rule) && identify(value()) === identify(row.rule))
      const changed = !rule || identify(rule) !== identify(value()) || rule.guestPort !== +guest.value
      enabled(save, changed && !other && valid(host) && valid(guest) && current.edit.ready)
      attr(host, 'aria-invalid', other || !!host.value && !valid(host))
      attr(guest, 'aria-invalid', !!guest.value && !valid(guest))
    }
    host.oninput = () => { manual = true; check() }
    guest.oninput = () => { if (!manual) host.value = guest.value; check() }
    const fields = element('div', 'port-fields', host, element('span', '', '→'), guest, protocol)
    fields.dir = 'ltr'
    const cancel = iconButton('close', t('word.cancel'), close)
    save.classList.add('row-action')
    cancel.classList.add('row-end')
    const node = element('div', 'list-row with-picture', element('span', 'list-icon row-icon', plug()), fields, save, cancel)
    node.update = check
    node.onkeydown = event => {
      if (event.key === 'Escape') close()
      else if (event.key === 'Enter' && [host, guest].includes(event.target)) save.click()
      else return
      event.stopPropagation()
      event.preventDefault()
    }
    form = { node, rule }
    section.update(current)
    const first = rule ? host : guest
    first.focus()
    first.select()
  }
  function row() {
    let item
    const logo = element('span', 'list-icon row-icon')
    const number = element('bdi', 'rule-number row-name')
    number.dir = 'ltr'
    const program = element('span', 'port-program row-detail')
    const more = menuButton(false, () => {
      const { rule } = item
      const vm = current.id
      return [
        { id: 'change', label: t('word.change'), disabled: !current.edit.ready, run: () => edit(rule) },
        { id: 'copy', label: t('word.copy'), run: () => copy(endpoint(rule), more.firstChild) },
        { id: 'remove', label: t('word.delete'), disabled: !current.edit.ready, run: () => act('publish', { vm, old: rule, new: null }, more.firstChild) },
      ]
    })
    const ignore = iconButton('close', t('ports.ignore'), (_, control, clicks) => {
      if (clicks < 2) act('ignorePort', { vm: current.id, port: item.guest }, control)
    })
    const last = element('div', 'list-last row-end', more, ignore)
    const use = button('', (_, control, clicks) => {
      if (clicks > 1) return
      const vm = current.id
      if (item.retry) return act('publish', { vm, old: item.rule, new: item.retry }, control)
      if (item.rule) {
        if (item.http) window.open('http://' + endpoint(item.rule), '_blank', 'noopener')
        else copy(endpoint(item.rule), use)
      } else if (item.local) task(vm, { kind: 'address', name: item.local, port: item.guest, browser: true })
      else act('publish', { vm, old: null, new: { hostPort: item.free, guestPort: item.guest, protocol: 'tcp' } }, control)
    }, 'button')
    use.classList.add('row-action')
    const node = element('div', 'list-row with-picture with-detail', logo, number, program, use, last)
    node.update = next => {
      item = next
      const rule = item.rule
      if (item.container) {
        if (!logo.dataset.iconKey) logo.replaceChildren()
        personal(logo, ...item.container, 28, true)
      } else {
        if (logo.dataset.iconKey) {
          delete logo.dataset.iconKey
          delete logo.dataset.mark
          logo.replaceChildren()
        }
        if (item.logo) mark(logo, { logo: item.logo, on: true }, 28)
        else if (logo.dataset.mark || !logo.firstChild) { delete logo.dataset.mark; logo.replaceChildren(plug()) }
      }
      node.classList.toggle('suggested', !rule)
      node.classList.toggle('off', current.off)
      text(number, rule ? rule.hostPort + '  →  ' + rule.guestPort + (rule.protocol === 'udp' ? ' UDP' : '') : String(item.guest))
      text(program, item.error ?? item.program)
      program.title = item.error ?? item.program
      program.classList.toggle('failed', !!item.error)
      program.classList.toggle('row-state', !!item.error)
      program.classList.toggle('row-detail', !item.error)
      visible(more, !!rule)
      visible(ignore, !rule && !item.waiting)
      ignore.title = item.error && !item.found ? words.CLOSE : t('ports.ignore')
      attr(ignore, 'aria-label', ignore.title)
      enabled(ignore, current.edit.ready)
      const label = item.retry ? String(item.retry.hostPort)
        : rule ? t(item.http ? 'word.open' : 'word.copy') : t(item.local ? 'word.open' : 'folder.connect')
      attr(use, 'aria-label', item.waiting ? t('ports.checking') : label)
      use.classList.toggle('strong', primary === item)
      use.classList.toggle('checking', item.waiting)
      text(use, item.waiting ? '' : label)
      use.title = rule ? endpoint(rule) : item.local ? t('ports.tunnel') : t('ports.number', { port: item.free })
      enabled(use, current.edit.ready && current.running && !!(rule || item.retry || item.free || item.local))
    }
    return node
  }
  section.update = vm => {
    if (current?.id !== vm.id) form = null
    current = vm
    visible(section, !!vm.ports)
    if (!vm.ports) return
    title.title = vm.portsScope
    enabled(plus, vm.edit.ready)
    if (form?.rule && !vm.ports.some(item => identify(item.rule) === identify(form.rule))) form = null
    const entries = vm.ports.map(item => form?.rule && identify(item.rule) === identify(form.rule) ? form : item)
    if (form && !form.rule) entries.unshift(form)
    const editing = form || document.querySelector?.('.sandbox-card.editing, .net-edit')
    primary = editing ? null : entries.find(item => item.retry || (!item.rule && !item.waiting && !item.error))
    rows(list, entries, item => vm.id + ':' + (item === form ? 'edit' : identify(item.rule) ?? 'found' + item.guest),
      key => key.endsWith(':edit') ? form.node : row())
  }
  return section
}
