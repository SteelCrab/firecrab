import { attr, button, element, failure, icon, input, mark, request, state, text, visible, words } from './app.js'

import { amountField } from './numbers.js'

let serial = 0

function choiceName(item) {
  const label = element('span')
  let at = 0
  for (const [from, to] of item.matches) {
    label.append(item.name.slice(at, from), element('b', '', item.name.slice(from, to)))
    at = to
  }
  label.append(item.name.slice(at), element('small', '', item.detail))
  return label
}

export function imageSearch(control, choose, preview) {
  return suggestions(control, choose, false, preview)
}

function suggestions(control, choose, folder, preview) {
  const list = element('div', 'plan-options')
  const node = element('div', 'plan-search', control, list)
  list.id = 'plan-options-' + ++serial
  list.hidden = true
  attr(list, 'role', 'listbox')
  attr(list, 'aria-label', folder ? words.folder : words.LINUX)
  attr(control, 'role', 'combobox')
  attr(control, 'aria-expanded', false)
  attr(control, 'aria-autocomplete', 'list')
  attr(control, 'aria-controls', list.id)
  control.dir = 'ltr'
  let chosen = 0, pending, enter, timer, items, marked

  function close() {
    clearTimeout(timer)
    pending = enter = null
    list.hidden = true
    attr(control, 'aria-expanded', false)
    control.removeAttribute('aria-activedescendant')
    if (marked) {
      marked = null
      preview?.(null)
    }
  }

  function select(index) {
    const n = list.children.length
    if (!n) return
    chosen = (index % n + n) % n
    for (const [i, row] of Array.from(list.children).entries()) attr(row, 'aria-selected', i === chosen)
    const row = list.children[chosen]
    if (marked !== items[chosen]) {
      marked = items[chosen]
      preview?.(marked)
    }
    attr(control, 'aria-activedescendant', row.id)
    if (row.offsetTop < list.scrollTop) list.scrollTop = row.offsetTop
    else if (row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight) {
      list.scrollTop = row.offsetTop + row.offsetHeight - list.clientHeight
    }
  }

  function option(item, index) {
    const row = button(folder ? icon('folder') : choiceName(item), () => {
      if (list.hidden || !list.contains(row)) return
      control.value = item.value
      close()
      choose(item)
      if (folder) read()
    })
    if (folder) row.append(item.value)
    else {
      mark(row, { logo: item.logo, on: true }, 20)
      row.append(element('small', '', words.text[item.installed ? 'cimages.have' : 'sandbox.download']))
    }
    row.tabIndex = -1
    row.id = list.id + '-' + index
    row.title = item.value
    attr(row, 'role', 'option')
    row.addEventListener('mousedown', event => event.preventDefault())
    row.addEventListener('pointermove', () => select(index))
    return row
  }

  function read() {
    close()
    const query = control.value
    const task = pending = {}
    chosen = 0
    timer = setTimeout(async () => {
      try {
        if (pending !== task || !node.isConnected) return
        const answer = folder ? await request('action', { action: 'folders', path: query || '~/' })
          : await request('suggest', { query })
        if (pending !== task || !node.isConnected || control.value !== query) return
        pending = null
        items = folder ? answer.names.map(value => ({ value })) : answer
        if (!items.length) return
        list.replaceChildren(...items.map(option))
        attr(control, 'aria-expanded', true)
        list.hidden = false
        select(chosen)
        if (enter === query) list.children[chosen].click()
      } catch (error) {
        if (task !== pending || !node.isConnected) return
        close()
        if (error.status === 503) failure(words.busy)
      }
    }, folder ? 100 : 35)
  }

  control.addEventListener('focus', read)
  control.addEventListener('input', read)
  control.addEventListener('blur', close)
  control.addEventListener('keydown', event => {
    if (event.isComposing || event.ctrlKey || event.metaKey) return
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key]
    if (step) {
      if (!list.hidden) select(chosen + step)
      else if (pending) chosen += step
      else read()
    } else if (event.key === 'Enter' && !list.hidden) list.children[chosen].click()
    else if (event.key === 'Enter' && pending) enter = control.value
    else if (event.key === 'Escape' && (pending || !list.hidden)) close()
    else return
    event.stopPropagation()
    event.preventDefault()
  })
  return node
}

function chips(ask, field, change) {
  const list = element('div', 'plan-chips')
  const items = ask.items.map(item => {
    const row = button(item.name, () => change(field.name, item.value), 'plan-chip')
    row.value = item.value
    if (item.logo) mark(row, state.vms?.find(vm => vm.id === item.value) ?? item, 15)
    if (item.detail && !item.logo) row.append(element('span', '', item.detail))
    row.title = item.value
    return row
  })
  list.append(...items)
  let custom, other
  if (ask.other) {
    custom = input('')
    custom.name = field.name
    custom.dir = 'ltr'
    custom.inputMode = 'numeric'
    attr(custom, 'aria-label', field.label)
    custom.addEventListener('input', () => change(field.name, custom.value))
    other = button(words.text['plan.other'], () => {
      other.hidden = true
      custom.hidden = false
      custom.focus()
      custom.select()
    }, 'plan-chip')
    list.append(other, custom)
    if (ask.unit) list.append(element('span', 'chip-unit', ask.unit))
  }
  return {
    node: list,
    set(value) {
      for (const item of items) attr(item, 'aria-pressed', item.value === value)
      if (!custom) return
      if (custom.value !== value) custom.value = value
      const entered = custom === document.activeElement || (value && !items.some(item => item.value === value))
      visible(custom, entered)
      visible(other, !entered)
    },
  }
}

function schedule(field, change) {
  let edited = false
  const period = element('select')
  const time = element('input')
  time.type = 'time'
  time.step = '1'
  time.dir = 'ltr'
  attr(period, 'aria-label', field.label)
  attr(time, 'aria-label', field.label)
  const date = element('input')
  date.type = 'date'
  attr(date, 'aria-label', words.text['option.--at.label'])
  const offset = input('Z')
  offset.dir = 'ltr'
  attr(offset, 'aria-label', words.text['plan.when.offset'])
  const picks = element('div', 'plan-chips days')
  const node = element('div', 'plan-when', period, date, time, offset, picks)
  for (const id of ['daily', 'weekdays', 'weekend', 'on', 'once']) {
    const opt = element('option', '', words.text['plan.when.' + id])
    opt.value = id
    period.append(opt)
  }
  const days = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'].map(day => {
    const key = 'plan.when.' + day.toLowerCase()
    const pick = button(words.text[key], () => {
      attr(pick, 'aria-pressed', pick.getAttribute('aria-pressed') !== 'true')
      edit()
    }, 'plan-chip')
    pick.value = day
    picks.append(pick)
    return pick
  })

  function set(_, when) {
    if (edited) return
    period.value = when?.key.split('.').pop() ?? 'daily'
    date.value = when?.date ?? ''
    offset.value = when?.offset ?? 'Z'
    time.value = when?.time ?? ''
    for (const day of days) {
      const key = 'plan.when.' + day.value.toLowerCase()
      attr(day, 'aria-pressed', when?.days?.includes(key) ?? day.value === 'Mon')
    }
    draw()
  }

  function draw() {
    const once = period.value === 'once'
    visible(date, once)
    visible(offset, once)
    visible(picks, period.value === 'on')
    time.step = once ? 'any' : '60'
  }
  function edit() {
    edited = true
    draw()
    if (!time.value) return change({ '--cron': '', '--at': '' })
    if (period.value === 'once') {
      if (!date.value || !/^(?:Z|[+-](?:[01]\d|2[0-3]):[0-5]\d)$/.test(offset.value)) {
        return change({ '--cron': '', '--at': '', '--time-zone': '' })
      }
      const clock = time.value + (time.value.length === 5 ? ':00' : '')
      return change({ '--cron': '', '--at': date.value + 'T' + clock + offset.value, '--time-zone': '' })
    }
    const [hour, min] = time.value.split(':')
    const selected = days.filter(b => b.ariaPressed === 'true').map(b => b.value).join(',')
    const repeat = { daily: '*', weekdays: 'Mon-Fri', weekend: 'Sat,Sun', on: selected }[period.value]
    const cron = repeat ? Number(min) + ' ' + Number(hour) + ' * * ' + repeat : ''
    change({ '--cron': cron, '--at': '' })
  }
  for (const control of [period, date, time, offset]) control.addEventListener('input', edit)
  return { node, set }
}

function ordinary(field, ask, change) {
  const flag = field.kind === 'flag'
  const { kind, name, choices } = field
  const control = kind === 'list' && ask?.control !== 'list' ? element('textarea')
    : (kind === 'select' || ask?.control === 'list') && !field.error && kind !== 'suggest'
      ? element('select') : input('')
  const placeholder = field.loading ? words.LOADING : field.default ?? ''
  if (flag) control.type = 'checkbox'
  if (control.localName === 'select') {
    for (const [id, label] of [['', placeholder || (choices.length ? '' : words.NO_CHOICES)], ...choices]) {
      const option = element('option', '', label)
      option.value = id
      control.append(option)
    }
  } else {
    control.dir = 'ltr'
    control.placeholder = placeholder
    if (kind === 'number') control.className = 'short'
    if (kind === 'path') control.className = 'path'
  }
  control.name = name
  control.addEventListener('input', () => change(name, flag ? (control.checked ? 'true' : '') : control.value))
  let node = control, marked
  if (ask?.control === 'search') {
    // Keep the query editable. Leaving the field accepts the preview shown beside Run.
    control.addEventListener('blur', () => {
      if (marked) control.value = marked.value
    })
    node = imageSearch(control, item => change(name, item.value), item => {
      marked = control.value.trim() ? item : null
      change(name, marked?.value ?? control.value)
    })
  } else if (ask?.control === 'folder') {
    node = suggestions(control, item => change(name, item.value), true)
  } else if (kind === 'suggest' && choices.length) {
    const list = element('datalist')
    list.id = 'command-choices-' + ++serial
    for (const [value, label] of choices) {
      const item = element('option', '', label)
      item.value = value
      list.append(item)
    }
    attr(control, 'list', list.id)
    node = element('div', '', control, list)
  }
  return {
    node, control,
    set(value) {
      if (marked) return
      if (flag) control.checked = Boolean(value)
      else if (control.value !== value) {
        if (control.localName === 'select' && value && !choices.some(([id]) => id === value)) {
          const missing = element('option', '', value)
          missing.value = value
          control.append(missing)
        }
        control.value = value
      }
    },
  }
}

function numeric({ label, name, rule }, change) {
  let sent
  const amount = amountField(label, () => {
    const n = amount.update(rule)
    sent = amount.field.value === '' ? '' : String(n ?? 0)
    change(name, sent)
  })
  amount.update(rule)
  return {
    node: amount.row,
    control: amount.field,
    set(value) {
      if (value !== sent) amount.set(value ? Number(value) : null)
      sent = value
      amount.update(rule)
    },
    lock(on) { amount.update(rule, null, on) },
  }
}

function makeField(field, ask, change) {
  const row = element('div', 'field')
  const label = element('label', '', !field.error && ask?.unit ? ask.label : field.label)
  const issue = element('span', 'problem')
  const chip = ask && (ask.control === 'cards' || ask.control === 'chips' ||
    (ask.control === 'list' && field.kind !== 'suggest' && ask.items.length <= 6))
  const editor = field.rule ? numeric(field, change)
    : ask?.control === 'when' ? schedule(field, change)
    : chip && !field.error && ask.items.length ? chips(ask, field, change) : ordinary(field, ask, change)
  const id = 'plan-field-' + ++serial
  issue.id = id + '-issue'
  if (editor.control) {
    editor.control.id = id
    label.htmlFor = id
    if (!field.rule) attr(editor.control, 'aria-describedby', issue.id)
  } else {
    attr(editor.node, 'role', 'group')
    attr(editor.node, 'aria-label', field.label)
    attr(editor.node, 'aria-describedby', issue.id)
  }
  if (field.kind === 'flag') {
    label.className = 'check'
    label.prepend(editor.node)
    row.append(label)
  } else row.append(label, editor.node)
  if (!ask && field.help) {
    const help = element('small', '', field.help)
    help.id = id + '-help'
    attr(editor.control, 'aria-describedby', help.id + ' ' + issue.id)
    row.append(help)
  }
  if (field.error) row.append(element('small', 'problem', field.error))
  row.append(issue)
  return {
    row,
    show(next, when) {
      editor.set(next.value, when)
      const error = !next.loading && next.problem
      text(issue, error || '')
      if (!field.rule) attr(editor.control ?? editor.node, 'aria-invalid', Boolean(error))
    },
    focus() { row.querySelector('input:not([hidden]),button,select,textarea')?.focus() },
    lock(on) {
      if (editor.lock) return editor.lock(on)
      for (const item of row.querySelectorAll('input,button,select,textarea')) item.disabled = on || field.loading
    },
  }
}

export function questions(change) {
  const main = element('div', 'plan-main')
  const extra = element('div', 'plan-extra')
  const toggle = button(words.text['word.change'], () => expand(extra.hidden), 'plan-change')
  const rest = element('div', 'plan-rest', toggle)
  const node = element('div', 'values plan', main, rest, extra)
  const controls = new Map()
  let problem

  function expand(open) {
    extra.hidden = !open
    attr(toggle, 'aria-expanded', open)
    text(toggle, (toggle.label ?? '') + (open ? ' ▾' : node.matches(':dir(rtl)') ? ' ◂' : ' ▸'))
  }
  expand(false)

  function show(answer) {
    const asked = new Map(answer.asked.map(a => [a.name, a]))
    const fields = new Map(answer.fields.map(f => [f.name, f]))
    const other = answer.fields.filter(f => !asked.has(f.name))
    const order = [...answer.asked.map(a => fields.get(a.name)), ...other]
    const shown = new Set()
    problem = null
    let index = 0
    for (const field of order) {
      const ask = asked.get(field.name)
      const key = ask?.control === 'when' ? 'when' : field.name
      shown.add(key)
      const parent = ask ? main : extra
      const signature = JSON.stringify([ask?.control === 'when' ? 'when' : ask, field.kind, field.choices,
        field.loading, field.error, field.default])
      let editor = controls.get(key)
      const focus = editor?.row.contains(document.activeElement)
      if (editor?.signature !== signature) {
        editor?.row.remove()
        editor = makeField(field, ask, change)
        editor.signature = signature
        controls.set(key, editor)
      }
      const position = index++ - (ask ? 0 : answer.asked.length)
      if (parent.children[position] !== editor.row) parent.insertBefore(editor.row, parent.children[position] ?? null)
      if (focus && !editor.row.contains(document.activeElement)) editor.focus()
      editor.show(field, answer.when)
      if (!problem && field.problem) problem = editor
    }
    for (const [key, editor] of controls) {
      if (shown.has(key)) continue
      editor.row.remove()
      controls.delete(key)
    }
    toggle.label = answer.more
    toggle.title = answer.summary.map(([label, value]) => label + ' ' + value).join(' · ')
    expand(!extra.hidden)
    visible(rest, other.length)
    if (other.some(field => field.problem && !field.loading)) expand(true)
  }

  return {
    node, show,
    lock(on) { for (const editor of controls.values()) editor.lock(on) },
    focusProblem() {
      if (problem && extra.contains(problem.row)) expand(true)
      problem?.focus()
    },
  }
}
