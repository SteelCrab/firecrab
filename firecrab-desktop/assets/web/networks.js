import { validName } from './sandbox.js'
import { changeButton } from './icons.js'
import { act, attr, button, copy, element, enabled, iconButton, input, rows, text, visible, words } from './app.js'
import { t } from './guest-actions.js'

function internet(change) {
  const node = button('', (_, control, clicks) => {
    if (clicks < 2) change()
  }, 'net-internet row-switch row-state')
  attr(node, 'role', 'switch')
  attr(node, 'aria-label', t('option.--egress.label'))
  node.update = (on, offline, ready) => {
    attr(node, 'aria-checked', on && !offline)
    node.title = t(offline ? 'net.offline' : 'option.--egress.label')
    enabled(node, ready && !offline)
  }
  return node
}

function allowed(address, network) {
  const ip = value => {
    const parts = value.split('.')
    if (parts.length !== 4 || !parts.every(n => /^(0|[1-9]\d{0,2})$/.test(n) && +n <= 255)) return NaN
    return parts.reduce((a, n) => 256 * a + +n, 0)
  }
  const [base, bits] = network.subnetCidr.split('/')
  const n = ip(address) - ip(base)
  return n > 1 && n < 2 ** (32 - bits) - 1
}

export function networkSection() {
  let current, form, confirm, timeout
  const plus = iconButton('plus', t('net.add'), () => edit(null))
  plus.classList.add('row-end')
  const title = element('h3', '', t('group.network.name'))
  const heading = element('span', 'net-column row-state', t('option.--egress.label'))
  const top = element('div', 'list-row grid-head', title, heading, plus)
  const list = element('div')
  const error = element('p', 'net-error')
  attr(error, 'role', 'alert')
  const notice = element('span')
  const dismiss = iconButton('close', words.CLOSE, (_, control, clicks) => {
    if (clicks < 2) act('dismissNetworkWarning', { vm: current.id }, control)
  })
  const warning = element('div', 'net-warning', notice, dismiss)
  attr(notice, 'role', 'status')
  const section = element('section', 'sandbox-list network-list list-rows', top, list, error, warning)
  function close() {
    const previous = form
    form = confirm = null
    clearTimeout(timeout)
    section.update(current)
    if (previous) {
      const row = Array.from(list.children).find(node => node.key === current.id + ':' + previous.old)
      const target = row?.editButton ?? plus
      target.focus()
    }
  }
  function edit(row) {
    confirm = null
    clearTimeout(timeout)
    const old = row?.id ?? null
    const choices = current.networks.choices.filter(n => n.id === old || !current.networks.rows.some(r => r.id === n.id))
    const pick = element('select')
    attr(pick, 'aria-label', t('field.network'))
    choices.forEach(n => pick.add(new Option(n.name, n.id)))
    pick.add(new Option(t('net.new'), ''))
    pick.value = old ?? choices[0]?.id ?? ''
    const name = input('')
    name.placeholder = t('field.name')
    attr(name, 'aria-label', t('net.new'))
    const ip = input(row?.address ?? '')
    ip.dir = name.dir = 'ltr'
    attr(ip, 'aria-label', t('sandbox.address'))
    ip.placeholder = t('pictures.auto')
    let on = row?.internet ?? current.networks.inherit
    const toggle = internet(() => { on = !on; check() })
    const save = button(t(old ? 'edit.save' : 'apps.add'), async (_, node, clicks) => {
      if (clicks > 1) return
      const original = form
      const value = { old, name: name.value.trim(), network: pick.value, address: ip.value.trim(), internet: on }
      const answer = await act('saveNetwork', { vm: current.id, form: value }, save)
      if (answer !== undefined && form === original) close()
    }, 'button strong')
    const cancel = iconButton('close', t('word.cancel'), close)
    const badge = changeButton(22)
    cancel.classList.add('row-end')
    badge.classList.add('row-icon')
    ip.classList.add('row-detail')
    save.classList.add('row-action')
    const node = element('div', 'list-row with-picture with-detail net-edit', badge, element('div', 'row-name', pick, name), ip, toggle, save, cancel)
    function check() {
      const selected = current.networks.choices.find(n => n.id === pick.value)
      const fresh = !pick.value
      badge.update('net:' + pick.value, 'line:globe')
      enabled(badge, !fresh)
      visible(name, fresh)
      visible(pick, !fresh)
      ip.disabled = fresh
      toggle.update(on, selected && !selected.internetEnabled, current.edit.ready)
      const invalid = fresh && !validName(name.value.trim())
      const taken = fresh && current.networks.choices.some(n => n.name === name.value.trim())
      const bad = !!ip.value.trim() && selected && !allowed(ip.value.trim(), selected)
      const message = !fresh && !selected ? t('net.missing') : bad ? t('net.address')
        : taken ? words.taken : invalid && name.value ? words.invalid : current.networks.error || ''
      attr(ip, 'aria-invalid', !!bad)
      attr(name, 'aria-invalid', !!name.value && (invalid || taken))
      enabled(save, current.edit.ready && !bad && !taken && !invalid && (fresh || !!selected))
      problem(message)
    }
    pick.onchange = () => {
      ip.value = pick.value === old ? row.address : ''
      check()
      if (!pick.value) name.focus()
    }
    ip.oninput = name.oninput = check
    node.update = check
    node.onkeydown = event => {
      if (event.key === 'Escape') close()
      else if (event.key === 'Enter' && [name, ip].includes(event.target)) save.click()
      else return
      event.stopPropagation()
      event.preventDefault()
    }
    form = { node, old }
    section.update(current)
    const focus = pick.value ? old ? ip : pick : name
    focus.focus()
    if (focus !== pick) focus.select()
  }
  function problem(message) {
    text(error, message)
    error.title = message
    visible(error, !!message)
    text(notice, current.networks.warning || '')
    notice.title = current.networks.warning || ''
    visible(warning, !message && !!current.networks.warning)
  }
  function row() {
    let item
    const name = element('b', 'row-name')
    const ip = button('', () => copy(item.address, ip), 'network-address row-detail')
    ip.dir = 'ltr'
    const toggle = internet(() => {
      const form = { old: item.id, network: item.id, name: '', address: item.address, internet: !item.internet }
      act('saveNetwork', { vm: current.id, form }, toggle)
    })
    const change = button('', (_, control, clicks) => {
      if (clicks > 1) return
      if (confirm !== item.id) return edit(item)
      act('removeNetwork', { vm: current.id, network: item.id }, change)
      close()
    }, 'button')
    const remove = iconButton('close', t('net.remove'), (_, control, clicks) => {
      if (clicks > 1) return
      if (confirm === item.id) return close()
      confirm = item.id
      clearTimeout(timeout)
      timeout = setTimeout(() => { confirm = null; section.update(current) }, 5000)
      section.update(current)
    })
    const badge = changeButton(22)
    badge.classList.add('row-icon')
    change.classList.add('row-action')
    remove.classList.add('row-end')
    const node = element('div', 'list-row with-picture with-detail', badge, name, ip, toggle, change, remove)
    node.editButton = change
    node.update = next => {
      item = next
      badge.update('net:' + item.id, 'line:globe')
      const view = current.networks
      const last = view.rows.length === 1
      const removing = confirm === item.id
      text(name, item.name)
      name.title = item.name
      text(ip, item.address || t('pictures.auto'))
      ip.title = item.current || t('sandbox.copy_address')
      ip.classList.toggle('pending', item.pending)
      attr(ip, 'aria-label', t('sandbox.copy_address') + ' ' + item.address)
      enabled(ip, !!item.address)
      for (const control of [toggle, change, remove]) visible(control, view.editable)
      toggle.update(item.internet, item.offline, current.edit.ready)
      change.classList.toggle('danger', removing)
      text(change, t(removing ? 'net.remove' : 'edit.open'))
      enabled(change, current.edit.ready)
      enabled(remove, current.edit.ready && !last)
      remove.title = t(last ? 'net.last' : removing ? 'word.cancel' : 'net.remove')
      attr(remove, 'aria-label', remove.title)
    }
    return node
  }
  section.update = vm => {
    const view = vm.networks
    if (current?.id !== vm.id || !view.editable) {
      form = confirm = null
      clearTimeout(timeout)
    }
    current = vm
    if (form?.old && !view.rows.some(r => r.id === form.old)) return close()
    if (form && !form.old && !view.add) form = null
    title.title = view.reason || ''
    visible(plus, view.add)
    visible(heading, view.editable)
    enabled(plus, vm.edit.ready)
    const entries = view.rows.map(item => form?.old === item.id ? form : item)
    if (form && !form.old) entries.push(form)
    if (!form) problem(view.error || '')
    rows(list, entries, item => vm.id + ':' + (item === form ? 'edit' : item.id),
      key => key.endsWith(':edit') ? form.node : row())
  }
  return section
}
