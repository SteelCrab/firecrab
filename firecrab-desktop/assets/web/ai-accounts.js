import { showMeter } from './meter.js'
import { act, attr, button, copy, element, icon, iconButton, mark, menuButton, newSandbox, state, words } from './app.js'
import { action, label, providerMark } from './ai.js'
import { openTerminal } from './terminal.js'
import { offGroup } from './inside.js'

function arrow(open) {
  const mark = icon('right', 15)
  mark.style.transform = open ? 'rotate(-90deg)' : 'rotate(90deg)'
  return mark
}

function field(name, type) {
  const input = element('input')
  input.type = type
  input.placeholder = label(name)
  input.autocomplete = 'off'
  input.spellcheck = false
  attr(input, 'aria-label', input.placeholder)
  return input
}

function link(url, name) {
  const anchor = element('a', '', label(name))
  anchor.href = url
  anchor.rel = 'noreferrer noopener'
  anchor.target = '_blank'
  return anchor
}

function toggle(values, selected, set) {
  const choices = element('div', 'chat-efforts')
  values.forEach((value, i) => {
    const item = button(value, () => set(Boolean(i)))
    attr(item, 'aria-pressed', selected === Boolean(i))
    choices.append(item)
  })
  return choices
}

export function accounts(context) {
  const vmPicker = element('select')
  attr(vmPicker, 'aria-label', label('option.--sandbox.label'))
  const query = field('ai.find_provider', 'search')
  const lock = providerMark('lock')
  const note = element('span', 'provider-lock', lock)
  note.title = label('ai.sandbox_keys')
  attr(note, 'aria-label', note.title)
  const list = element('div', 'provider-list list-rows')
  const off = offGroup()
  const picker = element('label', 'scope-picker', vmPicker)
  const top = element('div', 'provider-top', note, query, picker)
  const node = element('div', 'ai-accounts', top, list, off)
  let vm, selected, all = false, asked, resume, last, china = false, api = false, disposed = false
  let error, secret, checked, nextCheck = 0
  const refills = []
  const hint = gauge => [gauge.label, gauge.reset].filter(Boolean).join(' · ')
  function clear() {
    if (secret) secret.value = ''
    secret = null
    error = null
    china = api = false
  }
  function select(provider) {
    clear()
    selected = provider
    draw()
  }
  vmPicker.onchange = () => { vm = vmPicker.value; select(null) }
  query.oninput = draw

  function busy(a) {
    return a.waiting || a.signingIn || a.login || a.progress?.some(s => s.state === 'Running')
  }

  function expanded(a) {
    const provider = a.provider
    const box = element('div', 'provider-detail')
    const add = (...items) => box.append(element('div', 'provider-step', ...items))
    const run = async (op, control, data = {}) => {
      if (op === 'cancel') clear()
      const target = vm
      const result = await action({ op, vm, provider, ...data }, control)
      if (disposed || vm !== target || selected !== provider) return
      if (result?.terminal) openTerminal(result.terminal, true)
      if (result?.provider) {
        all = true
        select(result.provider)
      }
      if (!result) { error = true; draw() }
    }
    const task = (name, op, data) => button(label(name), (_, el) => run(op, el, data), 'button')
    const progress = a.progress ?? []
    const failed = error || a.error || progress.some(s => s.state === 'Failed')
    const credentials = key => {
      const address = a.method === 'Address'
      const input = secret ??= field(address ? 'sandbox.address' : key ? 'ai.api_key' : 'scene.acct.enter', address ? 'url' : 'password')
      if (address) {
        input.placeholder = 'http://127.0.0.1:11434/v1'
        action({ op: 'localAddresses', vm }).then(result => {
          if (disposed || secret !== input || !box.contains(input) || !result?.addresses?.length) return
          add(...result.addresses.map(url => button(url, () => { input.value = url; input.focus() }, 'button')))
        })
      }
      const submit = button(label(address ? 'folder.connect' : key ? 'ai.add' : 'ai.confirm_code'), (_, control) => {
        const value = input.value.trim()
        input.value = ''
        if (value) {
          secret = null
          run('credentials', control, { value, china, api })
        }
      }, 'button')
      input.disabled = submit.disabled = Boolean(a.rejected)
      input.onkeydown = e => {
        if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); submit.click() }
      }
      const url = key && a.keys[Number(china)]
      add(input, submit, ...(url ? [link(url, 'ai.create_key')] : []))
    }
    if (failed) {
      add(element('span', 'provider-error', a.error || label('ai.login.failed')), button(words.TRY_AGAIN, (_, control) => {
        error = false
        run('refresh', control)
      }, 'button'))
    } else if (a.login) {
      const { url, code } = a.login
      if (code) add(element('code', '', code), button(label('word.copy'), (_, el) => copy(code, el), 'button'), link(url, 'ai.open_login'))
      else add(link(url, 'ai.open_login'))
      if (a.badCode) add(element('span', 'provider-error', a.badCode))
      if (a.method === 'Paste') credentials(false)
      add(element('i', 'provider-ring'), task('word.cancel', 'cancel'))
    } else if (busy(a)) {
      const transfer = progress.find(step => step.meter)?.meter
      if (transfer) {
        const line = element('div')
        showMeter(line, transfer.text, transfer)
        box.append(line)
      }
      add(element('i', 'provider-ring'), task('word.cancel', 'cancel'))
    } else if (a.rejected) {
      add(element('span', 'provider-error', label('ai.bad_key')), task('ai.logout', 'logout'))
      credentials(true)
    } else if (a.state === 'Ready') {
      if (a.modelsFailed) add(element('span', 'provider-error', a.modelsFailed), task('word.try_again', 'refreshModels'))
      const chips = element('div', 'provider-chips')
      for (const model of a.models.slice(0, 8)) chips.append(element('span', '', model.name))
      box.append(chips)
      if (a.details) add(element('small', '', a.details))
      add(task('ai.logout', 'logout'))
    } else if (a.state === 'Off') {
      add(button(words.TURN_ON, (_, control) => act('start', { vm }, control), 'button'))
    } else if (a.state === 'Failed') {
      add(button(words.TRY_AGAIN, (_, control) => run('refresh', control), 'button'))
    } else if (['Missing', 'Old', 'Unsupported'].includes(a.state)) {
      const install = a.state === 'Old' ? task('ai.update', 'update') : task('ai.install_login', 'addProvider')
      install.disabled = a.state === 'Unsupported'
      install.title = install.disabled ? label('ai.unsupported') : [a.install?.host, a.install?.size].join(' · ')
      add(install)
    } else if (a.state === 'Unchecked') {
      add(task('ai.login', 'login'), task('word.try_again', 'refresh'))
    } else if (a.state === 'NoLogin') {
      if (a.region) {
        const region = toggle([label('ai.global'), label('ai.china')], china, value => { china = value; draw() })
        const plan = toggle([label('ai.plan_key'), 'API'], api, value => { api = value; draw() })
        add(region, ...(a.plan ? [plan] : []))
      }
      if (!['Key', 'Address'].includes(a.method)) {
        add(a.region ? task('ai.login', 'credentials', { value: '', china, api }) : task('ai.login', 'login'))
      }
      if (['Key', 'DeviceOrKey', 'Address'].includes(a.method)) credentials(a.method !== 'Address')
    } else add(element('i', 'provider-ring'))
    return box
  }

  function draw() {
    if (disposed) return
    const vms = state.vms ?? []
    if (!vms.some(v => v.id === vm)) {
      clear()
      vm = (vms.find(v => v.on) ?? vms[0])?.id
    }
    const chosen = vms.find(v => v.id === vm)
    if (chosen) mark(picker, chosen, 16)
    if (chosen?.on && (checked !== vm || Date.now() >= nextCheck)) {
      checked = vm
      nextCheck = Date.now() + 600000
      action({ op: 'refreshAccounts', vm })
    }
    const rows = state.ai?.vms[vm]?.agents ?? []
    const filter = query.value.toLowerCase().trim()
    const stamp = JSON.stringify([vms.map(v => [v.id, v.name, v.on]), vm, selected, all, filter, china, api, error, rows],
      (key, value) => key === 'reset' || key === 'took' ? undefined : value)
    if (last === stamp) {
      for (const { row, index, limit } of refills) limit.title = hint(rows[row].gauges[index])
      return
    }
    refills.length = 0
    last = stamp
    const focused = secret && document.activeElement === secret
    const selection = focused && [secret.selectionStart, secret.selectionEnd, secret.selectionDirection]
    vmPicker.replaceChildren(...vms.map(v => new Option(v.name, v.id, false, vm === v.id)))
    off.update(vms.filter(v => v.off), Boolean(chosen?.off))
    top.hidden = !vm
    if (!vm) {
      list.replaceChildren(button(words.NEW, key => newSandbox(key), 'button'))
      return
    }
    if (!chosen.on) {
      clear()
      const last = rows.find(a => a.state === 'Off' && a.label)?.label
      list.replaceChildren(...(last ? [element('small', '', last)] : []))
      return
    }
    const items = [], groups = new Set()
    for (const a of rows) {
      const added = a.state === 'Ready'
      if (!filter && a.extra && !added && !all && a.provider !== selected) continue
      if (filter && ![a.name, a.email].join(' ').toLowerCase().includes(filter)) continue
      const open = a.provider === selected
      const toggle = () => select(open ? null : a.provider)
      const group = a.id ?? a.provider
      if (added && !groups.has(group)) {
        groups.add(group)
        const plus = iconButton('plus', label('ai.another'), async (_, control) => {
          const target = vm
          const result = await action({ op: 'another', vm, provider: a.provider }, control)
          if (!disposed && vm === target && result?.provider) {
            all = true
            select(result.provider)
          }
        })
        plus.classList.add('row-end')
        items.push(element('header', 'list-row with-picture provider-title',
          element('span', 'row-icon', providerMark(a.mark, 28)), element('bdi', 'row-title', a.name), plus))
      }
      const badge = element('span', 'row-icon')
      if (!added) badge.append(providerMark(a.mark, 28))
      const name = added ? a.email || (rows.some(b => b.id === a.id && b !== a) ? '#' + a.number : chosen.name) : a.name
      const line = button(badge, toggle, 'provider-line')
      const title = element('bdi', '', name)
      title.title = name
      line.append(title)
      attr(line, 'aria-expanded', open)
      const status = element('span', 'row-state provider-limits')
      let last
      if (added) {
        for (const gauge of a.gauges.filter(g => g.percent != null).slice(0, 2)) {
          const meter = element('progress')
          meter.max = 100
          meter.value = gauge.percent
          const limit = element('span', '', element('small', '', gauge.label), gauge.value, meter)
          limit.title = hint(gauge)
          refills.push({ row: rows.indexOf(a), index: a.gauges.indexOf(gauge), limit })
          status.append(limit)
        }
        if (a.modelsFailed && !open) status.replaceChildren(element('small', 'provider-error', a.modelsFailed))
        last = menuButton(false, () => [{ id: 'details', label: label('word.details'), run: toggle }])
        last.classList.add('row-end')
      } else {
        const pending = a.state === 'Loading' || busy(a)
        status.append(pending ? element('i', 'provider-ring') : element('small', '', a.state === 'Failed' ? a.label : a.how))
        last = iconButton('plus', label('ai.add'), toggle)
        last.classList.add('row-end')
        last.disabled = pending
        if (a.state === 'Unsupported') {
          line.disabled = last.disabled = true
          line.title = last.title = label('ai.unsupported')
        }
      }
      const bar = element('div', 'list-row with-picture', line, status, last)
      const section = element('section', 'provider-entry', bar)
      if (open) {
        const detail = expanded(a)
        if (secret && !detail.contains(secret)) clear()
        section.append(detail)
        if (resume && added) {
          resume = false
          queueMicrotask(() => { if (!disposed) context.ready(vm, a.provider) })
        }
      }
      items.push(section)
    }
    if (!filter) {
      const more = button(label('ai.more_providers'), () => { all = !all; draw() }, 'provider-more')
      more.append(arrow(all))
      attr(more, 'aria-expanded', all)
      items.push(more)
    }
    if (!items.length && filter) items.push(element('p', '', label('command.not_found')))
    list.replaceChildren(...items)
    if (focused && secret && list.contains(secret)) {
      secret.focus({ preventScroll: true })
      secret.setSelectionRange(...selection)
    }
  }
  function update(id, provider) {
    const key = JSON.stringify([id, provider])
    if (asked !== key) {
      asked = key
      vm = id ?? vm
      clear()
      selected = provider
      resume = Boolean(id && provider)
    }
    draw()
  }
  function dispose() { disposed = true; clear(); list.replaceChildren() }
  return { node, update, dispose }
}
