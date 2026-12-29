import { attr, button, copy, dialog, element, failure, iconButton, input, mark, request, rows,
  state, svg, text, visible, words } from './app.js'
import { named, t, task } from './guest-actions.js'

const secrets = new Map()

export function clearPasswords() {
  for (const [vm, cards] of secrets) {
    const data = state.inside?.vms[vm]
    for (const [name, card] of cards) {
      if (!state.vms?.some(v => v.id === vm)) {
        card.clear()
        continue
      }
      if (state.inside.serial < card.job) continue
      const event = state.inside.events.find(e => e.id === card.job)
      const row = data?.containers.rows?.find(c => c.name === name)
      if (event?.type === 'failed' || (row && card.id && row.id !== card.id)) card.clear()
      else if (row) card.id = row.id
      else if (data?.containers.rows && !data.pending.some(c => c.name === name) && event?.type !== 'busy') card.clear()
    }
  }
}

export function passwords(vm, target) {
  clearPasswords()
  const nodes = Array.from(secrets.get(vm)?.values() ?? [], card => card.node)
  if (target.childElementCount !== nodes.length || nodes.some((node, i) => target.children?.[i] !== node)) {
    target.replaceChildren(...nodes)
  }
}

function password(vm, secret, job) {
  const name = secret.container
  const cards = secrets.get(vm) ?? new Map()
  cards.get(name)?.clear()
  const value = element('code', '', secret.value)
  function clear() {
    cards.delete(name)
    if (!cards.size) secrets.delete(vm)
    node.remove()
    value.textContent = ''
  }
  const node = element('div', 'guest-secret', element('p', '',
    t('containers.one_time', { name })), iconButton('close', words.CLOSE, clear), value,
    button(words.COPY, (_, button) => copy(value.textContent, button), 'button'))
  cards.set(name, { node, job, clear })
  secrets.set(vm, cards)
}

function suggested(row) {
  const name = element('bdi')
  let start = 0
  for (const [i, end] of row.matches) {
    name.append(row.name.slice(start, i), element('b', '', row.name.slice(i, end)))
    start = end
  }
  name.append(row.name.slice(start))
  return element('span', 'guest-name', name, element('small', '', row.detail))
}

let serial = 0

function imageField(vm, title, { pick, changed }) {
  const field = input('')
  field.title = t(title)
  field.placeholder = t('containers.find')
  attr(field, 'role', 'combobox')
  attr(field, 'aria-autocomplete', 'list')
  attr(field, 'aria-label', field.title)
  const list = element('div', 'guest-options')
  list.id = 'guest-images-' + ++serial
  attr(list, 'role', 'listbox')
  attr(field, 'aria-controls', list.id)
  const lens = svg('svg', { width: 16, height: 16, viewBox: '0 0 24 24', 'aria-hidden': true })
  lens.append(svg('path', { d: 'M17 10a7 7 0 1 0-14 0 7 7 0 1 0 14 0M15 15l6 6', 'stroke-width': 1.7 }))
  const node = element('div', 'guest-search', field, list, lens)
  let suggestions = [], active, pending, timer

  function entries(open) {
    visible(list, open)
    attr(field, 'aria-expanded', open)
    if (!open) field.removeAttribute('aria-activedescendant')
  }
  function choose(index, answer) {
    active = index
    for (const [i, entry] of Array.from(list.children).entries()) {
      attr(entry, 'aria-selected', active === i)
    }
    attr(field, 'aria-activedescendant', list.children[active].id)
    const image = suggestions[active].value
    changed?.(image, image === field.value.trim() ? answer : undefined)
  }
  function accept(item) {
    close(item?.value ?? field.value.trim())
    if (pick) pick(field.value)
    else changed(field.value)
  }
  function suggest() {
    entries(false)
    if (suggestions.length) {
      suggestions = []
      list.replaceChildren()
    }
    changed?.()
    clearTimeout(timer)
    const image = field.value
    const mine = pending = {}
    timer = setTimeout(async () => {
      if (!field.isConnected || mine !== pending) return
      try {
        const answer = await request('draft', { vm: vm(), image })
        if (!field.isConnected || mine !== pending) return
        suggestions = answer.suggestions.slice(0, 8)
        suggestions.forEach((item, index) => {
          const entry = button(suggested(item), () => accept(item))
          entry.tabIndex = -1
          entry.id = list.id + '-' + index
          attr(entry, 'role', 'option')
          mark(entry, { logo: item.logo, on: true }, 21)
          entry.append(element('small', '', t(item.installed ? 'cimages.have' : 'sandbox.download')))
          entry.addEventListener('mousedown', event => event.preventDefault())
          list.append(entry)
        })
        if (suggestions.length && document.activeElement === field) {
          entries(true)
          choose(0, answer)
        } else changed?.(image.trim(), answer)
      } catch {
        if (field.isConnected && mine === pending) failure(words.changed)
      }
    }, 70)
  }
  field.addEventListener('input', suggest)
  field.addEventListener('keydown', event => {
    if (event.isComposing) return
    if (event.key === 'Enter') {
      if (changed && list.hidden && !event.repeat) return
      event.preventDefault()
      event.stopPropagation()
      if (!event.repeat && (field.value.trim() || !list.hidden)) accept(list.hidden ? null : suggestions[active])
    } else if (!list.hidden && event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      entries(false)
      changed?.(field.value.trim())
    } else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      event.preventDefault()
      if (list.hidden) return suggest()
      const count = suggestions.length
      choose((active + (event.key === 'ArrowDown' ? 1 : -1) + count) % count)
      list.children[active].scrollIntoView({ block: 'nearest' })
    }
  })
  // Closing the list on blur would move the dialog buttons between press and release.
  if (pick) field.addEventListener('focusout', () => entries(false))
  entries(false)
  function close(image) {
    field.value = image
    clearTimeout(timer)
    pending = null
    entries(false)
  }
  return { node, field, suggest, close }
}

export function download(vm) {
  let pending = false
  async function pull(name) {
    if (!name || pending) return
    pending = true
    const answer = await task(vm, { kind: 'pull', name })
    if (answer && search.field.value === name) search.field.value = ''
    pending = false
  }
  const search = imageField(() => vm, 'cimages.search', { pick: pull })
  return search.node
}

function optional(value) {
  const control = input(String(value ?? ''))
  control.inputMode = 'numeric'
  return control
}

function fields(group, values, refresh) {
  const number = field => /^\d+$/.test(field.value.trim()) ? Number(field.value) : NaN
  const name = input(values.name)
  const data = input(values.dataAt ?? '')
  const memory = optional(values.memory)
  group.replaceChildren(named('field.name', name))
  const ports = values.ports.map(port => {
    const inside = optional(port.inside)
    const outside = optional(port.outside)
    const row = element('div', 'guest-pair', named('containers.outside', outside),
      named('containers.inside', inside))
    group.append(row)
    return { inside, outside }
  })
  group.append(named('containers.data', data), named('containers.memory', memory))
  const variables = element('div')
  const add = button(t('containers.add_variable'), () => {
    const key = input('')
    const value = input('')
    value.type = 'password'
    value.autocomplete = 'new-password'
    const row = element('div', 'guest-pair', named('containers.variable', key),
      named('containers.value', value), iconButton('close', words.DELETE, () => {
        row.remove()
        refresh()
      }))
    variables.append(row)
    key.focus()
  }, 'button quiet')
  group.append(variables, add)
  return final => {
    const environment = Array.from(variables.children, row => {
      const [k, v] = row.querySelectorAll('input')
      return [k.value.trim(), final ? v.value : '']
    }).filter(([key]) => key)
    return {
      name: name.value.trim(),
      ports: ports.map(p => ({ inside: number(p.inside), outside: number(p.outside) })),
      dataAt: data.value || null, memory: memory.value ? number(memory) : null, environment,
    }
  }
}

let lastSandbox

export function picker(items, all) {
  const node = element('select')
  attr(node, 'aria-label', t('option.--sandbox.label'))
  node.update = vms => {
    const options = all ? [{ name: t('containers.all'), id: '' }, ...vms] : vms
    rows(node, options, vm => vm.id, id => {
      const option = element('option')
      option.value = id
      option.update = item => text(option, item.name)
      return option
    })
  }
  node.update(items)
  if (!all && items.some(v => v.id === lastSandbox)) node.value = lastSandbox
  return node
}

export function addContainer(byKey, vms, changed, preset = '') {
  if (!vms.length) return
  const sandbox = picker(vms, false)
  const summary = element('span')
  const values = element('div')
  const problem = element('p', 'problem')
  attr(problem, 'role', 'alert')
  let image = preset
  let draft, read, pending, submitting = false, timer

  function invalid(problems = []) {
    text(problem, problems.join('\n'))
    visible(problem, problems.length)
    refresh()
  }
  async function preview(custom, defaults) {
    const mine = pending = {}
    if (custom) {
      const port = n => Number.isInteger(n) && n > 0 && n <= 65535
      const badPort = custom.ports.some(p => !port(p.inside) || !port(p.outside))
      const memory = custom.memory
      if (badPort || (memory != null && (!Number.isInteger(memory) || memory < 1 || memory > 4294967295))) {
        pending = null
        draft = null
        invalid([t(badPort ? 'containers.port_taken' : 'guest.invalid')])
        return
      }
    }
    refresh()
    try {
      const answer = defaults ?? await request('draft', { vm: sandbox.value, image, fields: custom })
      if (!values.isConnected || pending !== mine) return
      pending = null
      draft = answer
      if (!custom) read = fields(values, draft.fields, edit)
      text(summary, draft.summary)
      visible(info, image)
      invalid(image ? draft.problems : [])
    } catch {
      if (values.isConnected && pending === mine) {
        pending = null
        draft = null
        invalid([words.changed])
      }
    }
  }
  function edit() {
    pending = {}
    clearTimeout(timer)
    refresh()
    timer = setTimeout(() => preview(read(false)), 100)
  }
  function select(value = '', defaults) {
    if (value === image && (draft || pending)) return
    image = value
    reload(defaults)
  }
  function reload(defaults) {
    pending = null
    draft = null
    clearTimeout(timer)
    visible(values, false)
    attr(change, 'aria-expanded', false)
    visible(info, false)
    invalid()
    if (image) preview(undefined, defaults)
  }
  const search = imageField(() => sandbox.value, 'containers.find', { changed: select })
  values.addEventListener('input', edit)
  values.hidden = true
  const change = button(t('word.change'), () => {
    search.close(image)
    values.hidden = !values.hidden
    attr(change, 'aria-expanded', !values.hidden)
    if (!values.hidden) values.querySelector('input').focus()
  })
  attr(change, 'aria-expanded', false)
  const info = element('div', 'guest-summary', summary, change)
  info.hidden = problem.hidden = true
  const contents = [search.node, info, values, problem]
  if (vms.length > 1) contents.unshift(named('option.--sandbox.label', sandbox))
  sandbox.addEventListener('change', () => {
    image ||= search.field.value.trim()
    search.close(image)
    reload()
  })
  search.field.value = preset
  async function submit(node) {
    if (submitting || pending || !draft || draft.problems.length) return
    const vm = sandbox.value
    submitting = true
    refresh()
    const result = await task(vm, { kind: 'create', image, fields: read(true) })
    submitting = false
    if (result?.id != null) {
      if (result.secret) password(vm, result.secret, result.id)
      lastSandbox = vm
      node.close()
      changed(vm)
    } else if (values.isConnected) invalid(result?.problems ?? [words.changed])
  }
  const refresh = dialog(byKey, 'guest-draft', t('containers.add'), contents, t('containers.run'), submit, ok => {
    if (!state.vms?.some(v => v.id === sandbox.value && v.on)) return false
    ok.disabled = Boolean(submitting || pending || !draft || draft.problems.length || !image)
    change.disabled = !draft || Boolean(pending)
  })
  search.field.focus()
  if (preset) preview()
  else search.suggest()
}

export function firstImages(vm, title, select) {
  const node = element('div', 'guest-empty', element('p', '', t(title)))
  const cards = element('div', 'guest-examples')
  node.append(cards)
  request('draft', { vm, image: '' }).then(answer => {
    for (const item of answer.suggestions.slice(0, 4)) {
      const row = button(item.name, byKey => select(byKey, item.value))
      mark(row, { logo: item.logo, on: true }, 25)
      cards.append(row)
    }
  }).catch(() => {
    if (node.isConnected) failure(words.changed)
  })
  return node
}
